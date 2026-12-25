//! Writes that would replace files the user was not asked about are refused. A command names the
//! files it is about to write; the ones that exist must be in `confirmed`, the file names the user
//! agreed to replace (or the command answers `filesExist` and the UI asks: src/scene/overwrite.ts).

use std::fs::File;
use std::io::ErrorKind;
use std::path::PathBuf;

use crate::pa::{Reason, file_name};

fn conflict(files: &[&PathBuf]) -> Reason {
    let names: Vec<String> = files.iter().map(|p| file_name(p)).collect();
    // `files` is what the message shows, `names` what the UI sends back.
    Reason::new("filesExist")
        .with("files", names.join(", "))
        .with("names", names)
}

/// Refuses when any of `targets` exists and is not confirmed. Call before the work starts.
pub fn check(targets: &[PathBuf], confirmed: &[String]) -> Result<(), Reason> {
    let blocked: Vec<&PathBuf> = targets
        .iter()
        .filter(|p| p.symlink_metadata().is_ok() && !confirmed.contains(&file_name(p)))
        .collect();
    if blocked.is_empty() {
        Ok(())
    } else {
        Err(conflict(&blocked))
    }
}

/// Files reserved for writing. Dropping it removes the ones nothing was written to.
#[derive(Debug)]
pub struct Claim(Vec<PathBuf>);

impl Drop for Claim {
    fn drop(&mut self) {
        for path in &self.0 {
            if std::fs::metadata(path).is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Reserves `targets` right before they are written: each unconfirmed one is created here, so a
/// file that appeared since `check` is refused, never replaced. All or nothing.
pub fn claim(targets: &[PathBuf], confirmed: &[String]) -> Result<Claim, Reason> {
    check(targets, confirmed)?;
    let mut claim = Claim(Vec::new());
    for path in targets
        .iter()
        .filter(|p| !confirmed.contains(&file_name(p)))
    {
        match File::create_new(path) {
            Ok(_) => claim.0.push(path.clone()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(conflict(&[path])),
            // Any other failure is the write's to report.
            Err(_) => {}
        }
    }
    Ok(claim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_confirmed_files_are_replaced() {
        let dir = std::env::temp_dir().join(format!("simrep-overwrite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [a, b, c] = ["a.pa0", "b.pa1", "c.pa2"].map(|n| dir.join(n));
        std::fs::write(&b, "mine").unwrap();
        let targets = [a.clone(), b.clone(), c.clone()];
        let refused = check(&targets, &[]).unwrap_err();
        assert_eq!(refused.code, "filesExist");
        assert_eq!(refused.params["names"], serde_json::json!(["b.pa1"]));
        // One of several: nothing is left behind.
        assert!(claim(&targets, &["a.pa0".into()]).is_err());
        assert!(!a.exists() && !c.exists());
        assert_eq!(std::fs::read(&b).unwrap(), b"mine");
        let held = claim(&targets, &["b.pa1".into()]).unwrap();
        // Reserved: another writer that creates its file cannot take the name.
        assert!(File::create_new(&a).is_err());
        std::fs::write(&a, "new").unwrap();
        drop(held);
        assert_eq!(std::fs::read(&a).unwrap(), b"new");
        assert_eq!(std::fs::read(&b).unwrap(), b"mine");
        assert!(!c.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
