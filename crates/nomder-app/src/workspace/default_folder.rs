//! First-launch default workspace folder: `<Documents>/Nomder`.
//!
//! A genuine first-ever launch (no saved `folder-workspace-v1` and no one-time
//! marker yet) creates `<Documents>/Nomder` and mounts it as the Files root, so
//! New file, New folder and Import… work without picking a folder first. The
//! marker `default-folder-v1` in the per-user state directory records that this
//! happened, so removing the folder later is respected on every restart.
use std::path::{Path, PathBuf};

pub(crate) const MARKER: &str = "default-folder-v1";
pub(crate) const FOLDER_NAME: &str = "Nomder";
const MARKER_CONTENT: &[u8] = b"Nomder default folder initialized v1\n";

fn absolute_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// Documents directory used for the default folder, or `None` when the default
/// folder must not be created for this launch.
///
/// `NOMDER_DOCUMENTS_DIR` overrides the location (tests). Isolated or portable
/// profiles (`NOMDER_STATE_DIR`) skip the default folder unless that override is
/// set, so tests never touch the real user Documents directory.
pub(crate) fn documents_dir() -> Option<PathBuf> {
    if let Some(dir) = absolute_env("NOMDER_DOCUMENTS_DIR") {
        return Some(dir);
    }
    if std::env::var_os("NOMDER_STATE_DIR").is_some() {
        return None;
    }
    system_documents_dir()
}

#[cfg(windows)]
fn system_documents_dir() -> Option<PathBuf> {
    absolute_env("USERPROFILE").map(|home| home.join("Documents"))
}

#[cfg(target_os = "macos")]
fn system_documents_dir() -> Option<PathBuf> {
    absolute_env("HOME").map(|home| home.join("Documents"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_documents_dir() -> Option<PathBuf> {
    if let Some(dir) = absolute_env("XDG_DOCUMENTS_DIR") {
        return Some(dir);
    }
    let home = absolute_env("HOME")?;
    let config = absolute_env("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    if let Ok(text) = std::fs::read_to_string(config.join("user-dirs.dirs")) {
        if let Some(dir) = parse_user_dirs_documents(&text, &home) {
            return Some(dir);
        }
    }
    Some(home.join("Documents"))
}

/// Reads `XDG_DOCUMENTS_DIR="$HOME/..."` (or an absolute path) from user-dirs.dirs.
#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn parse_user_dirs_documents(text: &str, home: &Path) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim();
        let Some(value) = line.strip_prefix("XDG_DOCUMENTS_DIR=") else { continue };
        let value = value.trim().trim_matches('"');
        let path = if let Some(rest) = value.strip_prefix("$HOME/") {
            home.join(rest)
        } else if value == "$HOME" {
            home.to_owned()
        } else {
            PathBuf::from(value)
        };
        // A configured Documents directory equal to $HOME means "disabled".
        return (path.is_absolute() && path != home).then_some(path);
    }
    None
}

pub(crate) fn default_folder(documents: &Path) -> PathBuf {
    documents.join(FOLDER_NAME)
}

/// Creates the default folder if needed. Fails if the path exists but is not a directory.
pub(crate) fn ensure_folder(path: &Path) -> Result<(), String> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(format!("{} exists and is not a folder", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn marker_present(state: &Path) -> bool {
    std::fs::symlink_metadata(state.join(MARKER)).is_ok()
}

pub(crate) fn write_marker(state: &Path) -> Result<(), String> {
    std::fs::create_dir_all(state).map_err(|e| e.to_string())?;
    std::fs::write(state.join(MARKER), MARKER_CONTENT).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_dirs_documents_is_parsed_relative_to_home() {
        // Host-absolute synthetic base: `/home/u` has no drive prefix, so it is
        // not absolute on Windows and the parser would reject every case.
        let base = std::env::temp_dir().join("nomder-xdg-fixture");
        assert!(base.is_absolute(), "{}", base.display());
        let home = base.join("home").join("u");
        let direct = base.join("data").join("docs");
        let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n";
        assert_eq!(parse_user_dirs_documents(text, &home), Some(home.join("Dokumente")));
        let direct_entry = format!("XDG_DOCUMENTS_DIR=\"{}\"\n", direct.display());
        assert_eq!(parse_user_dirs_documents(&direct_entry, &home), Some(direct.clone()));
        assert_eq!(parse_user_dirs_documents("XDG_DOCUMENTS_DIR=\"$HOME\"\n", &home), None);
        assert_eq!(parse_user_dirs_documents("XDG_DOCUMENTS_DIR=\"relative\"\n", &home), None);
        assert_eq!(parse_user_dirs_documents("XDG_MUSIC_DIR=\"$HOME/Music\"\n", &home), None);
    }

    #[test]
    fn ensure_folder_creates_missing_and_refuses_files() {
        let dir = std::env::temp_dir().join(format!("nomder-default-folder-ensure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = default_folder(&dir);
        ensure_folder(&folder).unwrap();
        assert!(folder.is_dir());
        ensure_folder(&folder).unwrap();
        let file = dir.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(ensure_folder(&file).is_err());
        assert!(!marker_present(&dir));
        write_marker(&dir).unwrap();
        assert!(marker_present(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    use crate::workspace::folder_tree::FolderTree;
    use nomder_core::folder_workspace::{Root, Snapshot, Store};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Profile { dir: PathBuf }
    impl Profile {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("nomder-default-workspace-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("state")).unwrap();
            std::fs::create_dir_all(dir.join("Documents")).unwrap();
            Self { dir: dir.canonicalize().unwrap() }
        }
        fn state(&self) -> PathBuf { self.dir.join("state") }
        fn documents(&self) -> PathBuf { self.dir.join("Documents") }
        fn file(&self) -> PathBuf { self.state().join("folder-workspace-v1") }
        /// Simulates one application launch: restore the saved workspace, then run first-launch initialization.
        fn launch(&self, documents: Option<PathBuf>) -> FolderTree {
            let mut tree = FolderTree::default();
            tree.restore_workspace(Store::load(self.file()));
            tree.initialize_default_folder(documents, false);
            tree
        }
        fn roots(&self) -> Vec<PathBuf> {
            Store::load(self.file()).value().roots.iter().map(|r| r.path.clone()).collect()
        }
    }
    impl Drop for Profile { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

    fn mounted(tree: &FolderTree) -> Vec<PathBuf> {
        tree.tree.children(None).filter_map(|id| tree.tree.get(id)).map(|n| n.path.clone()).collect()
    }

    #[test]
    fn first_launch_creates_and_mounts_default_folder_and_enables_new_and_import() {
        let p = Profile::new();
        let fresh = FolderTree::default();
        assert!(!fresh.can_create(), "baseline: no folder means New/Import are unavailable");
        let tree = p.launch(Some(p.documents()));
        let expected = p.documents().join("Nomder");
        assert!(expected.is_dir(), "default folder created");
        assert_eq!(mounted(&tree), vec![expected.clone()]);
        assert!(tree.can_create(), "New file / New folder / Import… available immediately");
        assert_eq!(p.roots(), vec![expected], "mounted default root persisted");
        assert!(marker_present(&p.state()));
    }

    #[test]
    fn removing_default_folder_is_respected_after_restart() {
        let p = Profile::new();
        let mut tree = p.launch(Some(p.documents()));
        let root = tree.tree.children(None).next().unwrap().to_owned();
        assert!(tree.remove_root(&root));
        tree.persist_workspace(false, false);
        assert!(p.documents().join("Nomder").is_dir(), "removal never deletes files on disk");
        let restarted = p.launch(Some(p.documents()));
        assert!(mounted(&restarted).is_empty(), "removed default folder is not re-added");
        assert!(p.roots().is_empty());
        assert!(!restarted.can_create());
    }

    #[test]
    fn existing_saved_workspace_is_untouched() {
        let p = Profile::new();
        let project = p.dir.join("Project");
        std::fs::create_dir(&project).unwrap();
        let mut store = Store::load(p.file());
        store.save(Snapshot { roots: vec![Root { path: project.clone(), expanded: vec![] }], ..Snapshot::default() }).unwrap();
        let tree = p.launch(Some(p.documents()));
        assert_eq!(mounted(&tree), vec![project.clone()]);
        assert_eq!(p.roots(), vec![project]);
        assert!(!p.documents().join("Nomder").exists(), "no default folder for existing profiles");
        assert!(marker_present(&p.state()));
    }

    #[test]
    fn existing_profile_that_removed_all_folders_stays_empty() {
        let p = Profile::new();
        let mut store = Store::load(p.file());
        // Save a non-default snapshot so the file is written with zero roots.
        store.save(Snapshot { editing_visible: false, ..Snapshot::default() }).unwrap();
        assert!(p.file().exists());
        let tree = p.launch(Some(p.documents()));
        assert!(mounted(&tree).is_empty());
        assert!(!p.documents().join("Nomder").exists());
    }

    #[test]
    fn disabled_documents_dir_keeps_first_launch_unchanged_and_retryable() {
        let p = Profile::new();
        let tree = p.launch(None);
        assert!(mounted(&tree).is_empty());
        assert!(!marker_present(&p.state()));
        let later = p.launch(Some(p.documents()));
        assert_eq!(mounted(&later), vec![p.documents().join("Nomder")]);
    }

    #[test]
    fn unusable_default_path_keeps_empty_state_without_marking() {
        let p = Profile::new();
        std::fs::write(p.documents().join("Nomder"), b"not a folder").unwrap();
        let tree = p.launch(Some(p.documents()));
        assert!(mounted(&tree).is_empty());
        assert!(tree.notice.is_some());
        assert!(!marker_present(&p.state()));
    }
}
