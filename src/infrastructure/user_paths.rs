//! Shared Windows user-data root for configuration, sessions and downloads.
use std::{ffi::OsString, path::PathBuf};

#[cfg(feature = "editor-bench")]
static EDITOR_BENCH_PROFILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(feature = "editor-bench")]
pub(crate) fn start_editor_bench_profile() -> std::io::Result<()> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("loog-editor-bench-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&root)?;
    EDITOR_BENCH_PROFILE
        .set(root)
        .map_err(|_| std::io::Error::other("editor benchmark profile already set"))
}

#[cfg(feature = "editor-bench")]
pub(crate) fn editor_bench_profile() -> Option<&'static std::path::Path> {
    EDITOR_BENCH_PROFILE.get().map(PathBuf::as_path)
}

pub(crate) fn windows_root(get: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    get("APPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.join("Loog"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_uses_roaming_for_all_user_data_without_a_local_fallback() {
        let roaming = std::env::temp_dir().join("loog-roaming");
        let local = std::env::temp_dir().join("loog-local");
        assert_eq!(
            windows_root(|key| match key {
                "APPDATA" => Some(roaming.clone().into_os_string()),
                "LOCALAPPDATA" => Some(local.clone().into_os_string()),
                _ => None,
            }),
            Some(roaming.join("Loog"))
        );
        assert_eq!(
            windows_root(|key| (key == "LOCALAPPDATA").then(|| local.clone().into_os_string())),
            None
        );
        assert_eq!(windows_root(|_| Some("relative".into())), None);
        assert_eq!(windows_root(|_| Some("".into())), None);
    }
}
