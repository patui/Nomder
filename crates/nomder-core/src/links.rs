//! Internal preview link targets: `#heading` anchors and relative Markdown/text
//! document links. Classification never yields an operating-system launch; only
//! HTTP(S) links keep that path in the front end.
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
};

/// Extensions Nomder opens as documents (same set as the file openers).
pub const DOCUMENT_EXTENSIONS: [&str; 4] = ["md", "markdown", "mdown", "txt"];

/// What a clicked preview link asks Nomder to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// `http://` or `https://`: handed to the browser on click, as before.
    External(String),
    /// `#fragment` inside the current document.
    Anchor(String),
    /// A relative path to another local document, with an optional fragment.
    Document {
        path: String,
        fragment: Option<String>,
    },
    /// Anything else (`file:`, `mailto:`, `javascript:`, absolute paths, …).
    Unsupported,
}

fn has_scheme(value: &str) -> bool {
    let Some(colon) = value.find(':') else {
        return false;
    };
    let scheme = &value[..colon];
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        // `C:/...` style drive paths are not schemes, but are absolute anyway.
        && !(scheme.len() == 1 && value[colon + 1..].starts_with(['/', '\\']))
}

pub fn is_http(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Classify a raw Markdown link destination.
pub fn classify(url: &str) -> LinkTarget {
    let url = url.trim();
    if url.is_empty() {
        return LinkTarget::Unsupported;
    }
    if is_http(url) {
        return LinkTarget::External(url.to_owned());
    }
    if let Some(fragment) = url.strip_prefix('#') {
        let fragment = percent_decode(fragment);
        return if fragment.is_empty() {
            LinkTarget::Unsupported
        } else {
            LinkTarget::Anchor(fragment)
        };
    }
    if url.starts_with("//") || has_scheme(url) {
        return LinkTarget::Unsupported;
    }
    let (path, fragment) = match url.split_once('#') {
        Some((path, fragment)) => (
            path,
            Some(percent_decode(fragment)).filter(|f| !f.is_empty()),
        ),
        None => (url, None),
    };
    let path = path.split('?').next().unwrap_or(path);
    let path = percent_decode(path);
    if path.is_empty()
        || path.contains('\0')
        || path.starts_with(['/', '\\'])
        || path.as_bytes().get(1) == Some(&b':')
        || Path::new(&path).is_absolute()
        || !is_document_path(Path::new(&path))
    {
        return LinkTarget::Unsupported;
    }
    LinkTarget::Document { path, fragment }
}

pub fn is_document_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        DOCUMENT_EXTENSIONS
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

/// Decode `%XX` escapes as UTF-8; malformed escapes stay literal.
pub fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_owned())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Resolve a relative document link against the folder of the current document.
/// The target must exist and be a regular file with a supported extension.
/// Parent segments (`..`) are allowed, unlike local images.
pub fn resolve_document(base_dir: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = Path::new(relative);
    if rel.is_absolute()
        || relative.starts_with(['/', '\\'])
        || rel
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return Err(format!(
            "Cannot open {relative}: only relative document links are supported"
        ));
    }
    let candidate = base_dir.join(rel);
    let path = candidate
        .canonicalize()
        .map_err(|_| format!("Linked file not found: {relative}"))?;
    if !is_document_path(&path) {
        return Err(format!(
            "Cannot open {relative}: not a Markdown or text file"
        ));
    }
    if !std::fs::metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(format!("Linked file not found: {relative}"));
    }
    Ok(path)
}

/// GitHub heading slug: lowercase, drop punctuation (keeping letters, marks,
/// digits, `-` and `_`), and turn each whitespace character into `-`.
pub fn slug(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.trim().chars().flat_map(char::to_lowercase) {
        if c.is_whitespace() {
            out.push('-');
        } else if c == '-' || c == '_' || c.is_alphanumeric() || is_mark(c) {
            out.push(c);
        }
    }
    out
}

// Combining marks are kept by GitHub's slugger (they are not punctuation).
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2
        | 0x05C4..=0x05C5 | 0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670
        | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED
        | 0x0711 | 0x0730..=0x074A | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957
        | 0x0962..=0x0963 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF
        | 0xFE20..=0xFE2F)
}

/// Slugs for headings in document order, with GitHub's duplicate suffixes.
pub fn heading_slugs<'a>(titles: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut used: HashMap<String, ()> = HashMap::new();
    let mut out = Vec::new();
    for title in titles {
        let base = slug(title);
        let mut candidate = base.clone();
        while used.contains_key(&candidate) {
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            candidate = format!("{base}-{n}");
        }
        seen.entry(candidate.clone()).or_insert(0);
        used.insert(candidate.clone(), ());
        out.push(candidate);
    }
    out
}

/// Index of the heading a fragment names. Matches GitHub slugs first, then a
/// literal case-insensitive heading title, then `user-content-` prefixes.
pub fn find_heading<'a>(
    titles: impl IntoIterator<Item = &'a str> + Clone,
    fragment: &str,
) -> Option<usize> {
    let fragment = fragment.trim();
    let fragment = fragment.strip_prefix("user-content-").unwrap_or(fragment);
    if fragment.is_empty() {
        return None;
    }
    let titles: Vec<&str> = titles.into_iter().collect();
    let slugs = heading_slugs(titles.iter().copied());
    let wanted = slug(fragment);
    if let Some(i) = slugs
        .iter()
        .position(|s| *s == fragment || (!wanted.is_empty() && *s == wanted))
    {
        return Some(i);
    }
    titles
        .iter()
        .position(|t| t.trim().eq_ignore_ascii_case(fragment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_http_anchor_document_and_blocked_links() {
        assert_eq!(
            classify("https://example.org/a"),
            LinkTarget::External("https://example.org/a".into())
        );
        assert_eq!(
            classify("http://example.org"),
            LinkTarget::External("http://example.org".into())
        );
        assert_eq!(
            classify("#Hello-World"),
            LinkTarget::Anchor("Hello-World".into())
        );
        assert_eq!(
            classify("#%E6%A0%87%E9%A2%98"),
            LinkTarget::Anchor("标题".into())
        );
        assert_eq!(
            classify("docs/guide.md"),
            LinkTarget::Document {
                path: "docs/guide.md".into(),
                fragment: None
            }
        );
        assert_eq!(
            classify("../README.md#section"),
            LinkTarget::Document {
                path: "../README.md".into(),
                fragment: Some("section".into())
            }
        );
        assert_eq!(
            classify("my%20notes.TXT"),
            LinkTarget::Document {
                path: "my notes.TXT".into(),
                fragment: None
            }
        );
        assert_eq!(
            classify("a.markdown?raw=1#x"),
            LinkTarget::Document {
                path: "a.markdown".into(),
                fragment: Some("x".into())
            }
        );
        for blocked in [
            "file:///etc/passwd",
            "file:notes.md",
            "mailto:a@b.c",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "ftp://h/a.md",
            "//host/a.md",
            "/abs/path.md",
            "C:\\docs\\a.md",
            "image.png",
            "notes.pdf",
            "folder/",
            "",
            "#",
            "./script.sh",
        ] {
            assert_eq!(classify(blocked), LinkTarget::Unsupported, "{blocked}");
        }
    }

    #[test]
    fn slugs_follow_github_rules_including_cjk_and_punctuation() {
        assert_eq!(slug("Hello, World!"), "hello-world");
        assert_eq!(slug("  Spaced   out "), "spaced---out");
        assert_eq!(slug("标题 一"), "标题-一");
        assert_eq!(
            slug("snake_case and kebab-case"),
            "snake_case-and-kebab-case"
        );
        assert_eq!(slug("C++ / Rust: 1.0"), "c--rust-10");
        assert_eq!(slug("Über café"), "über-café");
        assert_eq!(slug("emoji 🚀 here"), "emoji--here");
    }

    #[test]
    fn duplicate_headings_get_numeric_suffixes_like_github() {
        let s = heading_slugs(["Intro", "Intro", "Intro", "Intro-1", "intro"]);
        assert_eq!(s, ["intro", "intro-1", "intro-2", "intro-1-1", "intro-3"]);
        let titles = ["Intro", "Details", "Intro"];
        assert_eq!(find_heading(titles, "intro"), Some(0));
        assert_eq!(find_heading(titles, "intro-1"), Some(2));
        assert_eq!(find_heading(titles, "intro-2"), None);
        assert_eq!(find_heading(titles, "user-content-details"), Some(1));
        assert_eq!(find_heading(titles, "Details"), Some(1));
        assert_eq!(find_heading(titles, ""), None);
    }

    #[test]
    fn resolves_relative_documents_and_rejects_missing_or_invalid_targets() {
        let root = std::env::temp_dir().join(format!("nomder-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("README.md"), "# r").unwrap();
        std::fs::write(root.join("docs/guide.md"), "# g").unwrap();
        std::fs::write(root.join("docs/data.csv"), "a").unwrap();
        std::fs::create_dir_all(root.join("docs/dir.md")).unwrap();
        let docs = root.join("docs").canonicalize().unwrap();
        assert_eq!(
            resolve_document(&docs, "guide.md").unwrap(),
            docs.join("guide.md")
        );
        assert_eq!(
            resolve_document(&docs, "../README.md").unwrap(),
            root.canonicalize().unwrap().join("README.md")
        );
        assert!(
            resolve_document(&docs, "missing.md")
                .unwrap_err()
                .contains("not found")
        );
        assert!(
            resolve_document(&docs, "data.csv")
                .unwrap_err()
                .contains("not a Markdown")
        );
        assert!(
            resolve_document(&docs, "dir.md")
                .unwrap_err()
                .contains("not found")
        );
        assert!(resolve_document(&docs, "/etc/hosts.md").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
