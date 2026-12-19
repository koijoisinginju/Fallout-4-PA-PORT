//! Decoder for the package-local exterior guide role. This file contains a
//! wire grammar and an independent digest, never native pose samples.
use std::{collections::BTreeSet, sync::OnceLock};

static EXTERIOR: OnceLock<GuideTable> = OnceLock::new();

pub(crate) fn activate(bytes: Vec<u8>) -> Result<(), String> {
    if bytes.len() != 292_717 || fnv_util::sha256::hex(&bytes) != APPROVED_SHA256 {
        return Err("installed-game exterior guide role did not match the approved digest".into());
    }
    let table = GuideTable::decode(&bytes)?;
    if !table.is_approved_shape() {
        return Err("installed-game exterior guide role does not contain all 82 tracks".into());
    }
    EXTERIOR
        .set(table)
        .map_err(|_| "installed-game exterior guide role already activated".to_owned())
}
pub(crate) fn select(route: &str, primary: &str) -> Option<&'static Track> {
    EXTERIOR.get()?.select(route, primary)
}

pub(crate) const CAP: usize = 1 << 20;
pub(crate) const APPROVED_SHA256: &str =
    "48ae7b36096b412cd54022a5fe006ba5c9b4b19a64081c480558b44d9948d2d1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind { RightSleeve, RightElbow, LeftElbow }

#[derive(Debug)]
pub(crate) struct Track {
    pub route: String, pub primary: Option<String>, pub digest: String,
    pub role: String, pub duration: f32, pub kind: Kind, pub keys: Box<[[f32; 4]]>,
}

#[derive(Debug)]
pub(crate) struct GuideTable(Box<[Track]>);

impl GuideTable {
    /// Call only after verifying this bounded role's complete digest against
    /// the selected pinned package and the accepted comparator.
    pub(crate) fn decode(wire: &[u8]) -> Result<Self, &'static str> {
        if wire.is_empty() || wire.len() > CAP || !wire.is_ascii() || wire.contains(&b'\r') {
            return Err("invalid exterior guide wire bytes");
        }
        let text = std::str::from_utf8(wire).map_err(|_| "exterior guide UTF-8")?;
        let mut lines = text.strip_suffix('\n').ok_or("truncated exterior guide")?.split('\n');
        if lines.next() != Some("F4PAPORT-WORN-EXTERIOR/1") {
            return Err("unrecognized exterior guide schema");
        }
        let mut tracks = Vec::new();
        let mut identities = BTreeSet::new();
        while let Some(line) = lines.next() {
            if tracks.len() == 128 { return Err("too many exterior tracks"); }
            let v: Vec<_> = line.split('\t').collect();
            let ["T", route, hash, primary, role, duration, kind, count] = v.as_slice()
                else { return Err("invalid exterior guide track row"); };
            if route.len()!=6 || !route.starts_with('R')
                || !route.as_bytes()[1..].iter().all(u8::is_ascii_digit)
                || !digest(hash) || (!primary.is_empty() && !digest(primary))
                || !matches!(*role, "equip"|"unequip"|"attack"|"reload")
                || !identities.insert(((*route).to_owned(),(*primary).to_owned()))
            { return Err("invalid or duplicate exterior guide identity"); }
            let duration = duration.parse::<f32>().map_err(|_| "invalid exterior duration")?;
            if !(0. ..=8.).contains(&duration) || duration==0. {
                return Err("exterior duration outside approved limits");
            }
            let kind = match *kind {
                "RightSleeve" => Kind::RightSleeve, "RightElbow" => Kind::RightElbow,
                "LeftElbow" => Kind::LeftElbow, _ => return Err("unknown exterior guide kind"),
            };
            let count = count.parse::<usize>().map_err(|_| "invalid exterior key count")?;
            if !(2..=481).contains(&count) { return Err("exterior key count outside limits"); }
            let mut keys = Vec::with_capacity(count);
            for i in 0..count {
                let raw = lines.next().ok_or("missing exterior guide key")?;
                let parts: Vec<_> = raw.split('\t').collect();
                let ["K", x, y, z, w] = parts.as_slice() else { return Err("invalid exterior key row"); };
                let mut k = [0.0f32; 4];
                for (a, b) in k.iter_mut().zip([x, y, z, w]) {
                    *a = b.parse().map_err(|_| "exterior guide component is not a number")?;
                    if !a.is_finite() { return Err("nonfinite exterior guide component"); }
                }
                let normalized = k[0]*k[0]+k[1]*k[1]+k[2]*k[2];
                if (normalized-1.).abs()>0.00011 || !(0. ..=1.).contains(&k[3])
                    || ((i==0 || i+1==count) && k[3]!=0.)
                { return Err("invalid exterior axis, influence or neutral endpoint"); }
                keys.push(k);
            }
            tracks.push(Track { route: (*route).to_owned(), digest: (*hash).to_owned(),
                primary: (!primary.is_empty()).then(||(*primary).to_owned()),
                role: (*role).to_owned(), duration, kind, keys: keys.into_boxed_slice() });
        }
        if tracks.is_empty() || tracks.iter().any(|v| {
            v.primary.is_some() && !tracks.iter().any(|x| {
                x.route==v.route && x.primary.is_none() && x.digest==v.digest
                    && x.role==v.role && x.duration.to_bits()==v.duration.to_bits()
            })
        }) { return Err("missing shared exterior guide identity"); }
        Ok(Self(tracks.into_boxed_slice()))
    }

    pub(crate) fn select(&self, route: &str, primary: &str) -> Option<&Track> {
        let mut shared = None;
        for track in self.0.iter().filter(|v| v.route==route) {
            match track.primary.as_deref() {
                Some(hash) if hash==primary => return Some(track),
                None => shared = Some(track), _ => {}
            }
        }
        shared
    }

    pub(crate) fn is_approved_shape(&self) -> bool {
        self.0.len()==82 && self.0.iter().map(|x|x.keys.len()).sum::<usize>()==6538
    }
}

fn digest(s: &str) -> bool {
    s.len()==64 && s.bytes().all(|v|v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    const HEADER: &str = "F4PAPORT-WORN-EXTERIOR/1\n";
    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SHAPE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const KEYS: &str = "K\t1\t0\t0\t0\nK\t0\t1\t0\t0.5\nK\t1\t0\t0\t0\n";
    fn row(shape: &str) -> String {
        format!("T\tR00001\t{HASH}\t{shape}\tattack\t0.05\tRightElbow\t3\n{KEYS}")
    }
    #[test]
    fn checked_identity_does_not_assume_track_order() {
        let d = GuideTable::decode(format!("{HEADER}{}{}",row(SHAPE),row("")).as_bytes()).unwrap();
        assert_eq!(d.select("R00001",SHAPE).unwrap().primary.as_deref(),Some(SHAPE));
        assert!(d.select("R00001","different").unwrap().primary.is_none());
        assert!(d.select("R00002",SHAPE).is_none());
        assert!(!d.is_approved_shape());
    }
    #[test]
    fn malformed_missing_duplicate_and_foreign_data_fail_closed() {
        let good = format!("{HEADER}{}",row(""));
        for invalid in [String::new(),good.replace("0.5","NaN"),good.replace("0.5","9"),
            good.replace("K\t1\t0\t0\t0\n","K\t1\t0\t0\t1\n"),
            format!("{good}{}",row("")),format!("{HEADER}{}",row(SHAPE)),
            good.trim_end().to_owned(),good.replace("\n","\r\n"),
            good.replace(HASH,"unexpected"),good.replace("RightElbow","fallback"),
            format!("{good}unrecognized\n"),
        ] { assert!(GuideTable::decode(invalid.as_bytes()).is_err(),"{invalid:?}"); }
    }
    #[test]
    #[ignore = "optional private comparator stream; no native fixtures in source or CI"]
    fn approved_private_comparator_from_stdin() {
        let mut bytes=Vec::new();
        std::io::stdin().take((CAP+1) as u64).read_to_end(&mut bytes).unwrap();
        let parsed=GuideTable::decode(&bytes).unwrap();
        assert!(parsed.is_approved_shape());
        assert!(parsed.select("R01542","").is_some());
        let one=parsed.select("R00370","").unwrap();
        assert_eq!(one.kind,Kind::RightElbow);
    }
}
