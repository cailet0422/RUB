//! Use only explicit, verified release artifacts. Never modify the original
//! executable, its directory, or a real RUB profile.
use super::*;

struct Binary {
    path: PathBuf,
    version: String,
    hash: String,
}

fn hash(path: &Path) -> String {
    let mut hasher = Sha256::new();
    std::io::copy(&mut File::open(path).unwrap(), &mut hasher).unwrap();
    format!("{:x}", hasher.finalize())
}

impl Binary {
    fn from_env(key: &str) -> Self {
        let variable = |suffix: &str| {
            let name = format!("RUB_TEST_{key}_{suffix}");
            std::env::var(&name).unwrap_or_else(|_| panic!("Missing {name}"))
        };
        let path = PathBuf::from(variable("EXE")).canonicalize().unwrap();
        let hash = hash(&path);
        assert_eq!(hash, variable("SHA256"), "Unexpected {key} binary");
        Self {
            path,
            version: variable("VERSION"),
            hash,
        }
    }

    fn stage(&self, parent: &Path) -> Stage {
        let file = File::open(&self.path).unwrap();
        let size = file.metadata().unwrap().len();
        receive(
            parent,
            file,
            &self.hash,
            Some(size),
            &AtomicBool::new(false),
            &|_| {},
        )
        .unwrap()
    }
}

#[test]
#[ignore = "requires verified stable and beta platform artifacts and both runtimes"]
fn verified_release_binaries_roundtrip() {
    let stable = Binary::from_env("STABLE");
    let beta = Binary::from_env("BETA");
    assert!(beta.version.contains("-beta."));
    assert!(!stable.version.contains('-'));
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp
        .path()
        .join(if cfg!(windows) { "rub.exe" } else { "rub" });
    fs::copy(&stable.path, &exe).unwrap();
    let mut previous = &stable;
    for next in [&beta, &stable] {
        let stage = next.stage(tmp.path());
        let cancel = AtomicBool::new(false);
        // Even an untampered binary from the wrong version cannot pass.
        assert!(stage.probe(&previous.version, &cancel).is_err());
        assert_eq!(hash(&exe), previous.hash);
        stage.probe(&next.version, &cancel).unwrap();

        let swapped = stage.replace(&exe, |installed, backup_dir| {
            assert_eq!(hash(&backup_dir.join(BACKUP)), previous.hash);
            let status = Command::new(installed)
                .args(["--rub-update-probe", &next.version])
                .env_remove("RUB_BUNDLE_EXE")
                .current_dir(tmp.path())
                .status()?;
            if status.code() != Some(PROBE_OK) {
                return Err(std::io::Error::other("Post-swap runtime failed"));
            }
            Ok(())
        });
        swapped.unwrap();
        assert_eq!(hash(&exe), next.hash);
        assert_eq!(tmp.path().read_dir().unwrap().count(), 1);
        eprintln!("Verified RUB {} -> {}", previous.version, next.version);
        previous = next;
    }
    assert_eq!(hash(&exe), stable.hash);
}
