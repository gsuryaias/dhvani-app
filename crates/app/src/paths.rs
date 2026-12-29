//! Where the app's files are (plan/03-architecture.md, "Files on disk"). A test build can be pointed elsewhere.

use std::path::{Path, PathBuf};

use anyhow::Context;
use directories::BaseDirs;

pub struct Paths {
    /// Settings and the lock that keeps a second copy out.
    pub support: PathBuf,
    pub logs: PathBuf,
    pub models: PathBuf,
    pub home: Option<String>,
    /// THIRD-PARTY.md, where it came with the app.
    pub notices: Option<PathBuf>,
}

impl Paths {
    pub fn system() -> anyhow::Result<Paths> {
        let base = BaseDirs::new().context("there is no home folder")?;
        let home = base.home_dir();
        let (support, logs, models) = if cfg!(windows) {
            let local = base.data_local_dir().join("Dhvani");
            (
                base.config_dir().join("Dhvani"),
                local.join("logs"),
                local.join("models"),
            )
        } else {
            let support = base.data_dir().join("Dhvani");
            (
                support.clone(),
                home.join("Library/Logs/Dhvani"),
                support.join("models"),
            )
        };
        Ok(Paths {
            support,
            logs,
            models,
            home: home.to_str().map(str::to_owned),
            notices: std::env::current_exe()
                .ok()
                .and_then(|exe| notices_for(&exe))
                .filter(|path| path.is_file()),
        })
    }

    pub fn settings_file(&self) -> PathBuf {
        self.support.join("config.toml")
    }
}

/// Where the list of credits is: among the bundle's resources on a Mac, beside the program elsewhere.
fn notices_for(exe: &Path) -> Option<PathBuf> {
    let folder = exe.parent()?;
    let folder = if folder.ends_with("Contents/MacOS") {
        folder.parent()?.join("Resources")
    } else {
        folder.to_owned()
    };
    Some(folder.join("THIRD-PARTY.md"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_credits_are_looked_for_in_the_bundle_or_beside_the_program() {
        assert_eq!(
            notices_for(Path::new("/A/Dhvani.app/Contents/MacOS/Dhvani")),
            Some(PathBuf::from(
                "/A/Dhvani.app/Contents/Resources/THIRD-PARTY.md"
            ))
        );
        assert_eq!(
            notices_for(Path::new("/opt/dhvani/dhvani-app")),
            Some(PathBuf::from("/opt/dhvani/THIRD-PARTY.md"))
        );
    }
}
