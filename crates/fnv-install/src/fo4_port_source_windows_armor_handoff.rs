//! Custody adapter for a Windows /3 child after authenticated, one-shot transport.
//! A path or digest is not a lease. The existing exclusive kernel file object
//! must remain owned throughout staging and subsequent /3 Catalog use.
use super::{
    Candidate, LOCK, MountGuard, admit_selected_under_lock_for_schema, digest, directory,
    failure, presenter_for, selection,
};
use std::{
    ffi::OsString,
    fs::File,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, RawHandle},
    },
    path::{Path, PathBuf},
};

#[repr(C)]
#[derive(Default)]
struct FileInformation {
    attributes: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    volume: u32,
    size_hi: u32,
    size_lo: u32,
    links: u32,
    index_hi: u32,
    index_lo: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileType(file: RawHandle) -> u32;
    fn GetFileInformationByHandle(file: RawHandle, info: *mut FileInformation) -> i32;
    fn GetFinalPathNameByHandleW(file: RawHandle, path: *mut u16, size: u32, flags: u32) -> u32;
}

/// Compute the canonical ordinary local home first; the fixed lock leaf is
/// checked through the received handle below, never opened by the child.
pub fn armor_handoff_lock_path(home: &Path) -> Result<PathBuf, String> {
    Ok(directory(home)?.join(LOCK))
}

fn check_handle(file: &File, expected: &Path) -> Result<(), String> {
    const FILE_TYPE_DISK: u32 = 1;
    const FORBIDDEN: u32 = 0x10 | 0x400; // DIRECTORY | REPARSE_POINT
    let raw = file.as_raw_handle();
    let mut info = FileInformation::default();
    // SAFETY: the borrowed File owns a live handle and this output is the
    // DWORD/FILETIME layout of BY_HANDLE_FILE_INFORMATION for the duration.
    let ordinary_disk = unsafe {
        GetFileType(raw) == FILE_TYPE_DISK && GetFileInformationByHandle(raw, &mut info) != 0
    };
    if !ordinary_disk
        || info.attributes & FORBIDDEN != 0
        || info.size_hi != 0
        || info.size_lo != 0
        || info.links != 1
    {
        return Err(failure("handoff lease is not a single-link, ordinary empty disk file"));
    }
    // VOLUME_NAME_DOS | FILE_NAME_NORMALIZED (0) matches directory()'s
    // canonical local verbatim-DOS prefix. Reject truncated/foreign names.
    let mut path = vec![0u16; 32768];
    // SAFETY: bounded writable buffer and the same borrowed disk handle.
    let n = unsafe { GetFinalPathNameByHandleW(raw, path.as_mut_ptr(), path.len() as u32, 0) } as usize;
    if n == 0 || n >= path.len() || Path::new(&OsString::from_wide(&path[..n])) != expected {
        return Err(failure("handoff lease handle does not name the exact source-home lock"));
    }
    Ok(())
}

fn digest_from_hex(hex: &str) -> Result<[u8; 32], String> {
    if !digest(hex, 64) {
        return Err(failure("invalid handoff manifest digest"));
    }
    let nybble = |ch: u8| if ch.is_ascii_digit() { ch - b'0' } else { ch - b'a' + 10 };
    let mut out = [0; 32];
    for (pair, byte) in hex.as_bytes().chunks_exact(2).zip(out.iter_mut()) {
        *byte = (nybble(pair[0]) << 4) | nybble(pair[1]);
    }
    Ok(out)
}

fn digest_to_hex(bytes: [u8; 32]) -> Result<String, String> {
    if bytes == [0; 32] {
        return Err(failure("empty handoff manifest digest"));
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
    Ok(out)
}

/// Borrowed custody from the live current /3 mount. Deliberately not a
/// separately opened File; the transport borrows this exact kernel handle.
pub struct ArmorHandoffOffer<'a> {
    lease: &'a File,
    manifest_digest: [u8; 32],
}
impl ArmorHandoffOffer<'_> {
    pub fn lease(&self) -> &File { self.lease }
    pub fn manifest_digest(&self) -> [u8; 32] { self.manifest_digest }
}

impl MountGuard {
    pub fn armor_handoff_offer(&self) -> Result<ArmorHandoffOffer<'_>, String> {
        if !self.has_armor_inventory() {
            return Err(failure("only the existing authenticated /3 mount may offer a handoff lease"));
        }
        self.check_mount()?;
        check_handle(&self._lock, &armor_handoff_lock_path(&self.home)?)?;
        let manifest_digest = digest_from_hex(&selection(&self.raw)?.manifest)?;
        Ok(ArmorHandoffOffer { lease: &self._lock, manifest_digest })
    }
}

/// Consume exactly one lock duplicated by the authenticated old game. This
/// is not a general File-based admission: every existing manifest/selector,
/// presenter, provenance, pin, runtime and live mount check still runs, and
/// the caller's digest can only narrow admission to the same /3 selection.
///
/// # Safety
/// The caller must have received `lease` exactly once from the authenticated
/// live same-executable parent via the private Windows child transport, as
/// a duplicate of that parent's live `ArmorHandoffOffer::lease()`. The
/// expected digest must come from that grant's mount binding (also joined to
/// the exact save by the handoff protocol). A correctly named ordinary File
/// can still have been opened nonexclusively: the checks below cannot infer
/// Windows share mode from metadata. No outside PID, fresh open, raw numeric
/// handle, ambient environment value, or error fallback may supply a lease.
/// Holding the result does not authorize staging publication, input, or save
/// writers before the independent handoff commit and parent retirement.
pub unsafe fn admit_transferred_armor_lease(
    home: &Path,
    fnv: &Path,
    manifest_digest: [u8; 32],
    lease: File,
) -> Result<(Candidate, PathBuf, MountGuard), String> {
    let home = directory(home)?;
    let presenter = presenter_for(&home)?;
    let expected = digest_to_hex(manifest_digest)?;
    check_handle(&lease, &armor_handoff_lock_path(&home)?)?;
    let (candidate, stage, guard) = admit_selected_under_lock_for_schema(
        home,
        fnv,
        presenter,
        super::super::super::sha256_file,
        |data| {
            use sha2::{Digest, Sha256};
            format!("{:x}", Sha256::digest(data))
        },
        lease,
        Some(expected.as_str()),
        true,
    )?;
    if !guard.has_armor_inventory() || candidate.manifest_digest != expected {
        return Err(failure("restaged mount differs from the authenticated /3 handoff"));
    }
    guard.check_mount()?;
    Ok((candidate, stage, guard))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_digest_requires_exact_lowercase_nonzero_selection() {
        let hex = "1a".repeat(32);
        let bytes = digest_from_hex(&hex).unwrap();
        assert_eq!(bytes, [0x1a; 32]);
        assert_eq!(digest_to_hex(bytes).unwrap(), hex);
        assert!(digest_from_hex(&"1A".repeat(32)).is_err());
        assert!(digest_from_hex("1a").is_err());
        assert!(digest_from_hex(&"00".repeat(32)).is_err());
        assert!(digest_to_hex([0; 32]).is_err());
    }

    #[test]
    fn windows_file_information_layout() {
        assert_eq!(std::mem::size_of::<FileInformation>(), 52);
        assert_eq!(std::mem::align_of::<FileInformation>(), 4);
    }
}
