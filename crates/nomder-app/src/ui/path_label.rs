// Windows canonicalization uses extended-length paths. Keep them for file I/O,
// but show a familiar drive or UNC path in the tooltip.
pub(super) fn display_path(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        return windows_path_label(&path);
    }
    path.into_owned()
}

fn windows_path_label(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    if let Some(drive) = path.strip_prefix(r"\\?\")
        && matches!(drive.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic())
    {
        return drive.into();
    }
    path.into()
}

#[cfg(test)]
mod tests {
    use super::windows_path_label;

    #[test]
    fn tab_path_hides_only_familiar_windows_prefixes() {
        assert_eq!(
            windows_path_label(r"\\?\C:\中文 文件\Demo.md"),
            r"C:\中文 文件\Demo.md"
        );
        assert_eq!(
            windows_path_label(r"\\?\UNC\host\shared\Demo.md"),
            r"\\host\shared\Demo.md"
        );
        assert_eq!(
            windows_path_label(r"\\?\Volume{ID}\Demo.md"),
            r"\\?\Volume{ID}\Demo.md"
        );
    }
}
