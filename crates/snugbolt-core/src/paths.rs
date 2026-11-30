//! Where user data lives. Installed app: OS app-data dir.
//! Portable app: a `portable.flag` file next to the exe makes everything live in `./data`.

use std::path::{Path, PathBuf};

pub const PORTABLE_FLAG: &str = "portable.flag";

pub fn resolve_data_dir(exe_dir: &Path, os_default: &Path) -> PathBuf {
    if exe_dir.join(PORTABLE_FLAG).exists() {
        exe_dir.join("data")
    } else {
        os_default.to_path_buf()
    }
}

pub fn is_portable(exe_dir: &Path) -> bool {
    exe_dir.join(PORTABLE_FLAG).exists()
}

/// Why a file could not be found inside the project folders.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    /// Would be inside a project folder, but is not there now (deleted, moved, renamed).
    Gone,
    /// Points outside every project folder (or uses `..`): never touched.
    Outside,
}

/// Find an existing file inside one of the (already canonical) project folders. Absolute and relative paths work;
/// `..` tricks and symlinks that lead out of the folder are refused.
pub fn resolve_under(roots: &[PathBuf], path: &str) -> Result<PathBuf, Missing> {
    let raw = PathBuf::from(path);
    if raw.components().any(|c| matches!(c, std::path::Component::ParentDir)) { return Err(Missing::Outside); }
    let mut inside = false;
    for r in roots {
        let cand = if raw.is_absolute() { raw.clone() } else { r.join(&raw) };
        if cand.starts_with(r) { inside = true; }
        if let Ok(c) = dunce::canonicalize(&cand) { // dunce: no \\?\ prefix on Windows, so it compares with the folders
            if c.starts_with(r) { return Ok(c); }
        }
    }
    Err(if inside { Missing::Gone } else { Missing::Outside })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_resolve_only_inside_the_project_folders() {
        let d = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        let roots = vec![root.clone()];
        assert_eq!(resolve_under(&roots, "src/a.rs").unwrap(), root.join("src/a.rs"));
        assert_eq!(resolve_under(&roots, root.join("src/a.rs").to_str().unwrap()).unwrap(), root.join("src/a.rs"));
        assert_eq!(resolve_under(&roots, "src/deleted.rs"), Err(Missing::Gone), "a deleted file gets a clear reason");
        assert_eq!(resolve_under(&roots, "../outside.txt"), Err(Missing::Outside), "path traversal is refused");
        assert_eq!(resolve_under(&roots, "src/../../etc/passwd"), Err(Missing::Outside));
        assert_eq!(resolve_under(&roots, "/etc/passwd"), Err(Missing::Outside));
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            std::fs::write(other.path().join("secret"), "s").unwrap();
            std::os::unix::fs::symlink(other.path().join("secret"), root.join("link")).unwrap();
            assert_eq!(resolve_under(&roots, "link"), Err(Missing::Gone), "a symlink out of the folder is not followed");
        }
    }


    #[test]
    fn installed_uses_os_default() {
        let exe = tempfile::tempdir().unwrap();
        let os = PathBuf::from("/appdata/snugbolt");
        assert_eq!(resolve_data_dir(exe.path(), &os), os);
        assert!(!is_portable(exe.path()));
    }

    #[test]
    fn portable_flag_switches_to_local_data() {
        let exe = tempfile::tempdir().unwrap();
        std::fs::write(exe.path().join(PORTABLE_FLAG), "").unwrap();
        assert_eq!(resolve_data_dir(exe.path(), Path::new("/x")), exe.path().join("data"));
        assert!(is_portable(exe.path()));
    }
}
