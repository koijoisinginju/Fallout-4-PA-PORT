//! Windows /3 transport only. No callers in the current engine.
//! In particular this does not select a profile, stage a save, or enable gameplay.
use std::{ffi::OsStr, fs::File, io::{self, Write},
    os::windows::{ffi::{OsStrExt, OsStringExt}, io::{AsRawHandle, FromRawHandle, OwnedHandle}},
    path::Path, process::{Child, Command}, ptr::{null, null_mut}, thread, time::{Duration, Instant}};
use windows_sys::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING,
        GENERIC_READ, GENERIC_WRITE, HANDLE, LocalFree, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT, GetLastError},
    Security::{GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG},
        Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1}},
    Storage::FileSystem::{CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_TYPE_DISK,
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, GetFileType, GetFinalPathNameByHandleW, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT},
    System::{Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
        PIPE_NOWAIT, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, SetNamedPipeHandleState},
        Threading::{GetCurrentProcess, GetProcessId, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            QueryFullProcessImageNameW, WaitForSingleObject}},
};

pub(super) const CHILD_TOKEN: &str = "NVF_F4PAPORT_HANDOFF_PIPE_TOKEN";
const LIMIT: Duration = Duration::from_secs(90);
const END_LIMIT: Duration = Duration::from_secs(15);
const TICK: Duration = Duration::from_millis(20);
const MAGIC: &[u8; 8] = b"F4PAIPC1";
const LEN: usize = 129;
const GRANT: u8 = 1;
const READY: u8 = 2;
const COMMIT: u8 = 3;
const ACCEPTED: u8 = 4;
type Digest = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Binding { pub mount: Digest, pub save: Digest }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Msg { kind: u8, token: Digest, parent: u32, child: u32, lock: u64, process: u64, binding: Binding }

fn bad(why: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why) }
fn expired() -> io::Error { io::Error::new(io::ErrorKind::TimedOut, "F4PAPORT handoff timed out without permission") }

impl Msg {
    fn bytes(self) -> [u8; LEN] {
        let mut b = [0; LEN];
        b[..8].copy_from_slice(MAGIC); b[8] = self.kind;
        b[9..41].copy_from_slice(&self.token); b[41..45].copy_from_slice(&self.parent.to_le_bytes());
        b[45..49].copy_from_slice(&self.child.to_le_bytes()); b[49..57].copy_from_slice(&self.lock.to_le_bytes());
        b[57..65].copy_from_slice(&self.process.to_le_bytes());
        b[65..97].copy_from_slice(&self.binding.mount); b[97..129].copy_from_slice(&self.binding.save);
        b
    }

    fn decode(b: &[u8]) -> io::Result<Self> {
        if b.len() != LEN || &b[..8] != MAGIC || !matches!(b[8], GRANT | READY | COMMIT | ACCEPTED) {
            return Err(bad("invalid F4PAPORT handoff packet"));
        }
        let m = Self {
            kind: b[8], token:b[9..41].try_into().unwrap(),
            parent:u32::from_le_bytes(b[41..45].try_into().unwrap()),
            child:u32::from_le_bytes(b[45..49].try_into().unwrap()),
            lock:u64::from_le_bytes(b[49..57].try_into().unwrap()), process:u64::from_le_bytes(b[57..65].try_into().unwrap()),
            binding:Binding { mount:b[65..97].try_into().unwrap(), save:b[97..129].try_into().unwrap() }
        };
        if m.token == [0;32] || m.parent == 0 || m.child == 0 || m.parent == m.child
            || m.binding.mount == [0;32] || m.binding.save == [0;32]
            || (m.kind == GRANT && (raw(m.lock).is_err() || raw(m.process).is_err() || m.lock == m.process))
            || (m.kind != GRANT && (m.lock != 0 || m.process != 0)) {
            return Err(bad("invalid F4PAPORT handle grant"));
        }
        Ok(m)
    }

    fn reply(self, kind: u8) -> Self { Self { kind, lock:0, process:0, ..self } }
}

fn raw(value: u64) -> io::Result<HANDLE> {
    let n = usize::try_from(value).map_err(|_| bad("foreign-width handoff handle"))?;
    // Reject NULL, INVALID_HANDLE_VALUE, and negative pseudo handles.
    if n == 0 || n > isize::MAX as usize { return Err(bad("not an owned handle")); }
    Ok(n as HANDLE)
}
fn hex(token: Digest) -> String { token.iter().map(|b| format!("{b:02x}")).collect() }
fn parse_token(text: &str) -> io::Result<Digest> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(bad("invalid handoff token"));
    }
    let mut token = [0;32];
    for (i,v) in token.iter_mut().enumerate() {
        *v = u8::from_str_radix(&text[i*2..i*2+2], 16).map_err(|_| bad("invalid handoff token"))?;
    }
    if token == [0;32] { return Err(bad("empty handoff token")); }
    Ok(token)
}
fn wide(name: &OsStr) -> Vec<u16> { name.encode_wide().chain(Some(0)).collect() }
struct LocalAllocation(*mut core::ffi::c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: obtained via one of the Windows LocalAlloc-returning converters.
        if !self.0.is_null() { unsafe { LocalFree(self.0); } }
    }
}

fn current_user_descriptor() -> io::Result<LocalAllocation> {
    let mut token=null_mut();
    // SAFETY: pseudo handle for ourselves, writable TOKEN_QUERY handle result.
    if unsafe {OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&mut token)}==0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcessToken supplied a fresh, uniquely owned real handle.
    let token=unsafe {OwnedHandle::from_raw_handle(token)};
    let mut n=0;
    // SAFETY: zero-size probe; no buffer pointed at.
    unsafe {GetTokenInformation(token.as_raw_handle(),TokenUser,null_mut(),0,&mut n);}
    if n < std::mem::size_of::<TOKEN_USER>() as u32 || n>4096 {return Err(bad("unbounded account SID"));}
    let mut b=vec![0usize;(n as usize).div_ceil(std::mem::size_of::<usize>())];
    // SAFETY: word-aligned writable buffer at least n bytes.
    if unsafe {GetTokenInformation(token.as_raw_handle(),TokenUser,b.as_mut_ptr().cast(),n,&mut n)}==0 {
        return Err(io::Error::last_os_error());
    }
    let mut sid=null_mut();
    // SAFETY: TOKEN_USER and its SID reside in the live returned buffer; converter allocates string.
    if unsafe {ConvertSidToStringSidW((*b.as_ptr().cast::<TOKEN_USER>()).User.Sid,&mut sid)}==0 || sid.is_null() {
        return Err(io::Error::last_os_error());
    }
    let _sid_guard=LocalAllocation(sid.cast());
    let mut len=0;
    // SAFETY: the API returns a NUL-terminated Windows SID string.
    while len<184 && unsafe {*sid.add(len)}!=0 {len+=1;}
    if len==184 {return Err(bad("invalid account SID string"));}
    let sid=String::from_utf16(unsafe {std::slice::from_raw_parts(sid,len)}).map_err(|_|bad("invalid account SID Unicode"))?;
    if !sid.starts_with("S-") || !sid[2..].bytes().all(|c|c.is_ascii_digit() || c==b'-') {
        return Err(bad("invalid account SID syntax"));
    }
    // Protected explicit DACL: no inherited Everyone/Authenticated Users ACE.
    let sddl=wide(OsStr::new(&format!("D:P(A;;GA;;;{sid})")));
    let mut sd=null_mut();
    // SAFETY: UTF-16 NUL-terminated SDDL; converter allocates returned security descriptor.
    if unsafe {ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(),SDDL_REVISION_1,&mut sd,null_mut())}==0
        || sd.is_null() {return Err(io::Error::last_os_error());}
    Ok(LocalAllocation(sd))
}

fn pipe_name(token: Digest) -> Vec<u16> {
    wide(OsStr::new(&format!(r"\\.\pipe\nvforever-f4paport-{}", hex(token))))
}
fn file(h: HANDLE) -> io::Result<File> {
    if h.is_null() || h == INVALID_HANDLE_VALUE { return Err(io::Error::last_os_error()); }
    // SAFETY: caller passes a newly opened, uniquely owned disk/pipe handle.
    Ok(unsafe { File::from_raw_handle(h) })
}
fn check_directory_flags(handle: HANDLE, exact_lock_path: &Path) -> io::Result<()> {
    let mut m = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: unknown handles are queried through Windows; not adopted until
    // exact type/name/metadata are verified. The output structures are live.
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK ||
        unsafe { GetFileInformationByHandle(handle, &mut m) } == 0 ||
        m.nFileSizeHigh != 0 || m.nFileSizeLow != 0 || m.dwFileAttributes & (0x400 | 0x10) != 0 {
        return Err(bad("not the ordinary empty mount lease"));
    }
    if canonical_handle_path(handle)? != exact_lock_path { return Err(bad("wrong mount lease path")); }
    Ok(())
}
fn canonical_handle_path(handle:HANDLE) -> io::Result<std::path::PathBuf> {
    let mut b = vec![0u16; 32768];
    // SAFETY: output buffer is live and has the exact advertised capacity.
    let n=unsafe { GetFinalPathNameByHandleW(handle,b.as_mut_ptr(),b.len() as u32,0) } as usize;
    if n==0 || n>=b.len() { return Err(bad("unresolved handoff file handle")); }
    Ok(std::ffi::OsString::from_wide(&b[..n]).into())
}
pub(super) fn canonical_file_handle_path(f:&File) -> io::Result<std::path::PathBuf> {
    let mut m=BY_HANDLE_FILE_INFORMATION::default();
    let h=f.as_raw_handle();
    // SAFETY: f owns a live file handle; metadata output is valid.
    if unsafe { GetFileType(h) }!=FILE_TYPE_DISK ||
        unsafe { GetFileInformationByHandle(h,&mut m) }==0 ||
        m.dwFileAttributes & (0x400|0x10)!=0 || m.nNumberOfLinks!=1 {
        return Err(bad("untrusted profile save handle"));
    }
    canonical_handle_path(h)
}
fn peer(pipe: &File, server: bool) -> io::Result<u32> {
    let mut id = 0;
    // SAFETY: the pipe handle and writable PID pointer are valid.
    let ok = unsafe {
        if server { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut id) }
        else { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut id) }
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else if id == 0 { Err(bad("unnamed handoff peer")) } else { Ok(id) }
}
fn receive(pipe: &mut File, server_peer: bool, expected_pid: u32) -> io::Result<Option<Msg>> {
    let mut b = [0; LEN + 1];
    let mut n = 0;
    // Rust File::read turns Windows ERROR_NO_DATA into EOF before this protocol
    // can distinguish an empty connected PIPE_NOWAIT from a broken pipe.
    // SAFETY: this synchronous pipe call borrows b and n until it returns.
    let ok = unsafe { ReadFile(pipe.as_raw_handle(), b.as_mut_ptr(), b.len() as u32, &mut n, null_mut()) };
    if ok != 0 {
        if n == 0 { return Err(bad("F4PAPORT handoff pipe EOF")); }
        return Msg::decode(&b[..n as usize]).map(Some);
    }
    // SAFETY: retrieve the error from the immediately preceding failed ReadFile.
    let code = unsafe { GetLastError() };
    if code != ERROR_NO_DATA {
        // Includes real EOF/disconnection (109/233) and malformed oversize messages.
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    if peer(pipe, server_peer)? != expected_pid { return Err(bad("unexpected empty-pipe peer PID")); }
    // No grant or acknowledgement: the caller still enforces the exact peer
    // and its bounded stage deadline, and must read a complete authentic packet.
    Ok(None)
}
fn send(pipe: &mut File, msg: Msg) -> io::Result<()> {
    // One WriteFile writes exactly one message. No retry after partial/failure.
    if pipe.write(&msg.bytes())? != LEN { return Err(bad("partial handoff packet write")); }
    Ok(())
}
fn duplicate(source: HANDLE, target: &Child, access: u32, same: bool) -> io::Result<u64> {
    let mut remote = null_mut();
    // SAFETY: target is the actual live Child created by Command, not looked up by PID.
    // remote is returned as a value in the target process and is never closed here.
    let ok = unsafe { DuplicateHandle(GetCurrentProcess(), source, target.as_raw_handle(), &mut remote,
        access, 0, if same { DUPLICATE_SAME_ACCESS } else { 0 }) };
    if ok == 0 { return Err(io::Error::last_os_error()); }
    Ok(remote as usize as u64)
}
fn alive(child: &mut Child) -> io::Result<()> {
    if child.try_wait()?.is_none() { Ok(()) } else { Err(bad("the handoff child exited before permission")) }
}
fn process_matches(handle: HANDLE, id: u32, expected_exe: &Path) -> io::Result<()> {
    let mut b = vec![0;32768]; let mut n = b.len() as u32;
    // SAFETY: output buffer is live; unknown handles are queried, not adopted.
    if unsafe { GetProcessId(handle) } != id ||
        unsafe { QueryFullProcessImageNameW(handle, 0, b.as_mut_ptr(), &mut n) } == 0 {
        return Err(bad("wrong handoff parent process"));
    }
    let image = std::ffi::OsString::from_wide(&b[..n as usize]);
    if Path::new(&image).canonicalize()? != expected_exe { return Err(bad("wrong handoff parent executable")); }
    // During intake and while validating the child data the starting parent must remain alive.
    if unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT {
        return Err(bad("handoff parent is already gone or unreadable"));
    }
    Ok(())
}

pub(super) struct Parent {
    child: Child, server: File, lock: File, template: Msg,
    deadline: Instant, granted: bool, ready: bool, commit_sent: bool, committed: bool,
}

impl Parent {
    /// Only call on a verified /3 save handoff with the held MountGuard lease.
    /// Ordinary/legacy launches must not set CHILD_TOKEN or use this API.
    pub(super) fn spawn(cmd: &mut Command, lock: &File, binding: Binding) -> io::Result<Self> {
        let local_exe = std::env::current_exe()?.canonicalize()?;
        if Path::new(cmd.get_program()).canonicalize()? != local_exe { return Err(bad("not an exact self-spawn")); }
        let lock = lock.try_clone()?;
        let mut token = [0;32];
        // SAFETY: BCrypt fills this fixed stack array; no algorithm handle with system-preferred RNG.
        if unsafe { BCryptGenRandom(null_mut(), token.as_mut_ptr(), token.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } != 0
            || token == [0;32] || binding.mount == [0;32] || binding.save == [0;32] {
            return Err(bad("cannot create F4PAPORT handoff channel"));
        }
        let name = pipe_name(token);
        let sd=current_user_descriptor()?;
        let sa=SECURITY_ATTRIBUTES {nLength:std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor:sd.0,bInheritHandle:0};
        // SAFETY: wide name and protected per-user descriptor live through creation.
        let server = file(unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, 1024, 1024, 0, &sa) })?;
        let child = cmd.env(CHILD_TOKEN, hex(token)).spawn()?;
        let template = Msg { kind:GRANT, token, parent:std::process::id(), child:child.id(), lock:0, process:0, binding };
        Ok(Self { child, server, lock, template, deadline:Instant::now()+LIMIT, granted:false, ready:false, commit_sent:false, committed:false })
    }

    pub(super) fn expired(&self) -> bool { Instant::now() >= self.deadline }

    /// Cancel pre-commit handoff and require exact child termination before
    /// old gameplay is uncovered; bounds each native wait, not the kernel.
    pub(super) fn cancel_and_confirm(&mut self) -> io::Result<bool> {
        if self.committed {return Err(bad("accepted handoff cannot be cancelled"));}
        match self.child.try_wait()? {
            Some(_) => return Ok(true),
            None => self.child.kill()?,
        }
        // SAFETY: this Child handle remains held even if its PID is reused.
        match unsafe {WaitForSingleObject(self.child.as_raw_handle(), 500)} {
            WAIT_OBJECT_0 => Ok(self.child.try_wait()?.is_some()),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(super) fn cancelled_child_ended(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }

    /// A failed or expired attempt is cancelled and checked before the old run is uncovered.
    /// Polls only bounded message transport, not child startup/world loading.
    pub(super) fn poll_prepared(&mut self) -> io::Result<bool> {
        if Instant::now() >= self.deadline { return Err(expired()); }
        alive(&mut self.child)?;
        if !self.granted {
            // SAFETY: server is in classic nonblocking mode; no OVERLAPPED pointer.
            let ok = unsafe { ConnectNamedPipe(self.server.as_raw_handle(), null_mut()) };
            if ok != 0 {
                // First PIPE_NOWAIT listen can report success before any client is present.
                return Ok(false);
            }
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_PIPE_LISTENING as i32) { return Ok(false); }
            if e.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) { return Err(e); }
            if peer(&self.server, false)? != self.child.id() { return Err(bad("unexpected handoff client PID")); }
            let remote_lock = duplicate(self.lock.as_raw_handle(), &self.child, 0, true)?;
            // SAFETY: just obtains this process pseudo handle for duplication to the actual Child.
            let remote_process = duplicate(unsafe { GetCurrentProcess() }, &self.child,
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false)?;
            send(&mut self.server, Msg { lock:remote_lock, process:remote_process, ..self.template })?;
            self.granted = true;
        }
        if !self.ready {
            if let Some(m) = receive(&mut self.server, false, self.template.child)? {
                if m != self.template.reply(READY) { return Err(bad("unmatched staged restore receipt")); }
                self.ready = true;
            }
        }
        Ok(self.ready)
    }

    /// Caller must have rechecked its save writer/active mount on this tick.
    /// This grants permission conditionally, but the parent cannot retire yet.
    pub(super) fn request_commit(&mut self) -> io::Result<()> {
        if self.commit_sent || !self.poll_prepared()? || peer(&self.server, false)? != self.child.id() {
            return Err(bad("no exact child software-preflight receipt"));
        }
        send(&mut self.server, self.template.reply(COMMIT))?;
        self.commit_sent = true;
        Ok(())
    }

    /// True only after confirmation the exact child consumed Commit. This
    /// avoids relying on an unread pipe buffer after parent process exit.
    pub(super) fn poll_commit_received(&mut self) -> io::Result<bool> {
        if Instant::now() >= self.deadline { return Err(expired()); }
        if !self.commit_sent { return Err(bad("no commit was sent")); }
        alive(&mut self.child)?;
        if self.committed { return Ok(true); }
        let Some(m) = receive(&mut self.server, false, self.template.child)? else { return Ok(false); };
        if m != self.template.reply(ACCEPTED) || peer(&self.server, false)? != self.child.id() {
            return Err(bad("wrong commit acknowledgement"));
        }
        self.committed = true;
        Ok(true)
    }
}
impl Drop for Parent {
    fn drop(&mut self) {
        if !self.committed {
            if !matches!(self.child.try_wait(), Ok(Some(_))) { let _ = self.child.kill(); }
        }
    }
}

pub(super) struct GrantedChild {
    pipe: File, process: OwnedHandle, lease: Option<File>, grant: Msg, deadline: Instant,
}
impl GrantedChild {
    /// A token alone is not authority. The caller must have a /3 startup handoff
    /// for the expected parent, have reached no writer/renderer, and fail closed
    /// (not fall back to ordinary startup) if any part of this intake fails.
    pub(super) fn connect(token: &str, expected_parent: u32, exact_lock_path: &Path) -> io::Result<Self> {
        let token = parse_token(token)?;
        let deadline = Instant::now() + LIMIT;
        let name = pipe_name(token);
        // SAFETY: existing local endpoint only, no inheritance or impersonation token.
        let mut pipe = file(unsafe { CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(),
            OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut()) })?;
        let mode = PIPE_READMODE_MESSAGE | PIPE_NOWAIT;
        // SAFETY: file and mode live for this synchronous API call.
        if unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &mode, null(), null()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if peer(&pipe, true)? != expected_parent { return Err(bad("foreign handoff pipe server")); }
        let grant = loop {
            if Instant::now() >= deadline { return Err(expired()); }
            if let Some(m) = receive(&mut pipe, true, expected_parent)? { break m; }
            thread::sleep(TICK);
        };
        if grant.kind != GRANT || grant.token != token || grant.parent != expected_parent
            || grant.child != std::process::id() || peer(&pipe, true)? != expected_parent {
            return Err(bad("handoff grant belongs to another process"));
        }
        let parent = raw(grant.process)?;
        let lock = raw(grant.lock)?;
        let exe = std::env::current_exe()?.canonicalize()?;
        process_matches(parent, expected_parent, &exe)?;
        check_directory_flags(lock, exact_lock_path)?;
        // SAFETY: authenticated pipe-owner PID matches our self executable and
        // live process HANDLE. This protocol grants two separately duplicated,
        // non-inherited handles and consumes them exactly once.
        let process = unsafe { OwnedHandle::from_raw_handle(parent) };
        let lease = unsafe { File::from_raw_handle(lock) };
        Ok(Self { pipe, process, lease:Some(lease), grant, deadline })
    }

    pub(super) fn binding(&self) -> Binding { self.grant.binding }

    /// Transfer the already-open lease once into the real checked mount path;
    /// must not open, change or delete the profile's lock file.
    pub(super) fn take_lease(&mut self) -> io::Result<File> {
        self.lease.take().ok_or_else(|| bad("mount lease was already consumed"))
    }

    /// The caller can enter this only after checked /3 mount plus successful
    /// staged software world restore and verified immutable save bytes.
    /// No game publication and no second save writer until this returns success.
    pub(super) fn acknowledge_and_wait(mut self, validated: Binding) -> io::Result<()> {
        if Instant::now() >= self.deadline { return Err(expired()); }
        if self.lease.is_some() || self.grant.binding != validated { return Err(bad("staged restore differs from grant")); }
        // Validate the parent is still alive before announcing software success.
        if unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            return Err(bad("no live parent to commit handoff"));
        }
        send(&mut self.pipe, self.grant.reply(READY))?;
        loop {
            if Instant::now() >= self.deadline { return Err(expired()); }
            if let Some(m) = receive(&mut self.pipe, true, self.grant.parent)? {
                if m != self.grant.reply(COMMIT) { return Err(bad("invalid parent permission")); }
                break;
            }
            // SAFETY: this is the exact live parent handle from the GRANT.
            if unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
                return Err(bad("parent ended before handoff permission"));
            }
            thread::sleep(TICK);
        }
        send(&mut self.pipe, self.grant.reply(ACCEPTED))?;
        // SAFETY: process is the stable owned handle duplicated by the real parent.
        let wait = unsafe { WaitForSingleObject(self.process.as_raw_handle(), END_LIMIT.as_millis() as u32) };
        if wait == WAIT_OBJECT_0 { Ok(()) } else if wait == WAIT_TIMEOUT { Err(expired()) }
        else { Err(io::Error::last_os_error()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packet() -> Msg { Msg { kind:GRANT, token:[1;32], parent:1, child:2, lock:4, process:8,
        binding:Binding { mount:[2;32], save:[3;32] } } }
    #[test]
    fn live_pipe_waits_for_delayed_grant_but_rejects_disconnect() -> io::Result<()> {
        // Real Win32 pipe; no game, save, mount, or subprocess.
        let mut token = [0; 32];
        // SAFETY: the system-preferred RNG fills this stack buffer synchronously.
        assert_eq!(unsafe { BCryptGenRandom(null_mut(), token.as_mut_ptr(), token.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG) }, 0);
        let name = pipe_name(token);
        let sd = current_user_descriptor()?;
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
        // SAFETY: all parameters are live through their synchronous calls.
        let mut server = file(unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, 1024, 1024, 0, &sa) })?;
        let mut client = file(unsafe { CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(),
            OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut()) })?;
        let mode = PIPE_READMODE_MESSAGE | PIPE_NOWAIT;
        assert_ne!(unsafe { SetNamedPipeHandleState(client.as_raw_handle(), &mode, null(), null()) }, 0);
        if unsafe { ConnectNamedPipe(server.as_raw_handle(), null_mut()) } == 0 {
            assert_eq!(unsafe { GetLastError() }, ERROR_PIPE_CONNECTED);
        }
        let pid = std::process::id();
        assert_eq!(receive(&mut client, true, pid)?, None);
        assert!(receive(&mut client, true, 0).is_err()); // pending never grants a foreign peer
        assert_eq!(receive(&mut server, false, pid)?, None);
        let grant = packet();
        send(&mut server, grant)?;
        assert_eq!(receive(&mut client, true, pid)?, Some(grant));
        drop(server);
        let err = receive(&mut client, true, pid).expect_err("closed peer must not remain pending");
        assert!(matches!(err.raw_os_error(), Some(109 | 233)) ||
            err.to_string() == "F4PAPORT handoff pipe EOF", "{err}");
        Ok(())
    }
    #[test]
    fn malformed_grant_and_leaked_reply_handles_are_rejected() {
        let good = packet();
        assert_eq!(Msg::decode(&good.bytes()).unwrap(), good);
        assert!(Msg::decode(&good.bytes()[..LEN-1]).is_err());
        assert!(Msg::decode(&[0;LEN]).is_err());
        for m in [Msg { child:1,..good }, Msg { token:[0;32],..good },
            Msg { lock:0,..good }, Msg { process:good.lock,..good },
            Msg { lock:u64::MAX,..good }, Msg { kind:READY,..good }] {
            assert!(Msg::decode(&m.bytes()).is_err());
        }
        let reply = good.reply(READY);
        assert_eq!(Msg::decode(&reply.bytes()).unwrap(), reply);
        assert_ne!(reply, good.reply(COMMIT));
        assert_ne!(good.reply(ACCEPTED), good.reply(COMMIT));
        assert!(parse_token("01234").is_err()); assert!(parse_token(&"0".repeat(64)).is_err());
        assert_eq!(parse_token(&hex(good.token)).unwrap(), good.token);
    }
}
