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

#[cfg(test)]
mod tests {
    use super::*;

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
