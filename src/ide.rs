//! "IDE ↗": open the project in Palm IDE, Palm's own editor.
//!
//! Palm IDE is a fork of VS Code made into Palm's editor the way Cursor is:
//! built from VSCodium (the MIT-licensed build of the VS Code sources) with
//! Palm's name, icons and logo throughout, and Palm's agent built into the
//! right-hand side bar. `ide/build.sh` makes it.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Where Palm IDE may be, in the order tried: inside Palm.app itself (the
/// installer ships it there, in Contents/Applications), then where
/// `ide/build.sh` installs it or where it may have been moved.
fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    // …/Palm.app/Contents/MacOS/palm → …/Palm.app/Contents/Applications/Palm IDE.app
    if let Ok(exe) = std::env::current_exe() {
        if let Some(contents) = exe.ancestors().nth(2) {
            if contents.file_name().is_some_and(|n| n == "Contents") {
                out.push(contents.join("Applications/Palm IDE.app"));
            }
        }
    }
    out.push(PathBuf::from("/Applications/Palm IDE.app"));
    if let Some(home) = dirs::home_dir() {
        out.push(home.join("Applications/Palm IDE.app"));
    }
    out
}

/// The Palm IDE app, if it has been built or installed.
pub fn app() -> Option<PathBuf> {
    candidates().into_iter().find(|p| p.join("Contents/Info.plist").exists())
}

/// Open `root` in Palm IDE.
pub fn open(root: &Path) -> Result<String, String> {
    let app = app().ok_or("Palm IDE isn't installed. Reinstall Palm, or build it with ide/build.sh --download in Palm's source folder.")?;
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(&app)
        .arg(root)
        .status()
        .map_err(|e| format!("Couldn't run open: {e}"))?;
    if status.success() {
        Ok("Palm IDE".into())
    } else {
        Err(format!("Palm IDE didn't open {}.", root.display()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn palm_ide_is_looked_for_in_palm_then_applications() {
        let c = super::candidates();
        // Every place is an Applications folder: Palm.app's own, the
        // system's or the user's. (Tests don't run inside Palm.app, so the
        // bundled one isn't in the list here.)
        assert!(c.contains(&std::path::PathBuf::from("/Applications/Palm IDE.app")));
        assert!(c.iter().all(|p| p.parent().is_some_and(|d| d.ends_with("Applications"))));
    }
}
