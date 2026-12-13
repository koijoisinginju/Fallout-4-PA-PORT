//! Private, explicitly opted-in source preflight. This path has no package installer.
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const COMPLETE: &[u8] = b"f4paport.source-preflight/1 NO_MOUNT NO_INSTALL\n";
const OUTPUT: &str = "qa-source-cohort";
const CANCEL: &str = "cancel";
const RECEIPTS: &[&str] = &[
    "F4PAPORT-incomplete.json",
    "CLEAN-SOURCE-RERUN-QA.json",
    "SOURCE-CORE-ROLE-PROOF.QA.json",
    "SOURCE-REVIEWED-SKIN-ROLE-PROOF.QA.json",
    "SOURCE-FROZEN-CARRIER-BANK-ROLES.QA.json",
    "SOURCE-NATIVE-MATERIAL-ROLES.QA.json",
    "SOURCE-STARTUP-PAIRED-AND-WEIGHTED-HEAD.QA.json",
    "qa-source-cohort-verify/source-animation-preflight.qa.json",
];

pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub(super) fn new(temp: &Path) -> io::Result<Self> {
        let temp = temp.canonicalize()?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let root = temp.join(format!(
            "qa-source-f4paport-{}-{stamp}.pending",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let out = Self(root);
        fs::create_dir(out.0.join(OUTPUT))?;
        Ok(out)
    }

    pub(super) fn log(&self) -> PathBuf {
        self.0.join("prepare-source-preflight.log")
    }

    pub(super) fn cancel(&self) -> PathBuf {
        self.0.join(CANCEL)
    }

    pub(super) fn command(
        &self,
        python: &Path,
        script: &Path,
        fnv: &Path,
        fo4: &Path,
        fnvtool: &Path,
        blender: &Path,
        addon: &Path,
    ) -> Command {
        let mut cmd = Command::new(python);
        cmd.current_dir(&self.0)
            .arg("-I")
            .arg("-B")
            .arg(script)
            .arg("--source-preflight")
            .arg("--fnv")
            .arg(fnv)
            .arg("--fo4")
            .arg(fo4)
            .arg("--fnvtool")
            .arg(fnvtool)
            .arg("--blender")
            .arg(blender)
            .arg("--addon")
            .arg(addon)
            .arg("--output")
            .arg(self.0.join(OUTPUT))
            .arg("--cancel")
            .arg(self.cancel());
        cmd
    }

    pub(super) fn root(&self)->&Path {&self.0}

    pub(super) fn validate(&self) -> io::Result<()> {
        let out = self.0.join(OUTPUT);
        // The bundled Python runner owns strict provenance validation of these receipts.
        // An exit code alone, stale output, optional marker, or a link is never completion.
        let open = |p: &Path, max: u64| {
            let m = fs::symlink_metadata(p)?;
            if !m.is_file() || m.len() == 0 || m.len() > max || p.canonicalize()? != p {
                return Err(io::Error::other("Invalid source preflight receipt"));
            }
            File::open(p)
        };
        if self.cancel().exists() {
            return Err(io::Error::other("Source preflight was cancelled"));
        }
        for relative in RECEIPTS {
            open(&out.join(relative), 2 << 20)?;
        }
        let mut marker = Vec::new();
        open(&out.join("F4PAPORT-source-preflight.complete"), 100)?
            .take(101)
            .read_to_end(&mut marker)?;
        if marker != COMPLETE {
            return Err(io::Error::other(
                "Invalid source preflight completion marker",
            ));
        }
        Ok(())
    }

    pub(super) fn finish(&mut self) -> io::Result<PathBuf> {
        self.validate()?;
        let result = self.0.with_extension("validated-qa");
        if fs::symlink_metadata(&result).is_ok() {return Err(io::Error::other("Private validated job destination exists"));}
        fs::rename(&self.0, &result)?;
        self.0.clear(); // confirmed output is never cleaned by Drop
        Ok(result.join(OUTPUT))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() && self.0.canonicalize().is_ok_and(|p| p == self.0) {
            // Only touched if still the fresh non-redirected directory we just created.
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn receipt(root: &Path) {
        for name in RECEIPTS {
            let p = root.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"{\"fixture\":true}").unwrap();
        }
    }

    #[test]
    fn exact_job_invocation_excludes_install_and_private_scene() {
        let stage = Scratch::new(&std::env::temp_dir()).unwrap();
        let p = |s| PathBuf::from(s);
        let cmd = stage.command(
            &p("python.exe"),
            &p("source_only/prepare_source_only.py"),
            &p("C:/FNV Data"),
            &p("C:/FO4 Data"),
            &p("fnvtool.exe"),
            &p("blender.exe"),
            &p("nifly"),
        );
        assert_eq!(cmd.get_program(), "python.exe");
        assert_eq!(cmd.get_current_dir().unwrap(), stage.0);
        let args = cmd.get_args().collect::<Vec<_>>();
        assert_eq!(args.len(), 18);
        for (index, expected) in [
            (0, "-I"),
            (1, "-B"),
            (3, "--source-preflight"),
            (4, "--fnv"),
            (6, "--fo4"),
            (8, "--fnvtool"),
            (10, "--blender"),
            (12, "--addon"),
            (14, "--output"),
            (16, "--cancel"),
        ] {
            assert_eq!(args[index], expected);
        }
        assert_eq!(args[5], "C:/FNV Data");
        assert_eq!(args[7], "C:/FO4 Data");
        assert_eq!(Path::new(args[15]), stage.0.join(OUTPUT));
        assert_eq!(Path::new(args[17]), stage.cancel());
    }

    #[test]
    fn malformed_missing_or_cancelled_result_never_promotes() {
        let mut stage = Scratch::new(&std::env::temp_dir()).unwrap();
        let root = stage.0.clone();
        let out = root.join(OUTPUT);
        let marker = out.join("F4PAPORT-source-preflight.complete");
        fs::write(&marker, COMPLETE).unwrap();
        assert!(stage.finish().is_err()); // no receipts
        receipt(&out);
        fs::write(&marker, b"mountable, definitely").unwrap();
        assert!(stage.finish().is_err());
        fs::remove_file(&marker).unwrap();
        assert!(stage.finish().is_err());
        fs::write(&marker, COMPLETE).unwrap();
        fs::write(stage.cancel(), b"").unwrap();
        assert!(stage.finish().is_err());
        assert!(!root.with_extension("validated-qa").exists());
        drop(stage);
        assert!(!root.exists());
    }

    #[test]
    fn valid_diagnostic_output_is_renamed_only_into_the_temp_parent() {
        let mut stage = Scratch::new(&std::env::temp_dir()).unwrap();
        let root = stage.0.clone();
        receipt(&root.join(OUTPUT));
        fs::write(
            root.join(OUTPUT).join("F4PAPORT-source-preflight.complete"),
            COMPLETE,
        )
        .unwrap();
        let out = stage.finish().unwrap();
        assert_eq!(out, root.with_extension("validated-qa").join(OUTPUT));
        assert!(!root.exists());
        drop(stage);
        assert!(out.join("F4PAPORT-incomplete.json").exists());
        fs::remove_dir_all(out.parent().unwrap()).unwrap(); // fixtures only, exact minted path
    }
}
