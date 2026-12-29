//! Pattern scrubbing for diagnostic bundle text (#204).
//!
//! A second line of defence behind the record allowlist in `diag_bundle`: every exported entry
//! is split into words and any word that looks like a URL, e-mail address, file path, the
//! signed-in account name or a credential is replaced with a fixed marker.

/// Words introducing a credential in the next word, as in `Authorization: Bearer <token>`.
const SCHEMES: &[&str] = &["bearer", "basic", "token"];
/// Known credential prefixes (lower case).
const PREFIXES: &[&str] = &[
    "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xoxa-", "xapp-",
    "sk-", "sk_live_", "sk_test_", "pk_live_", "rk_live_", "akia", "asia", "eyj", "aiza", "ya29.",
];
/// `key=value` keys whose value is a credential (lower case suffix match).
const SECRET_KEYS: &[&str] = &[
    "token", "password", "passwd", "pwd", "secret", "api_key", "apikey", "key", "auth",
    "authorization", "sig", "signature", "session", "cookie", "credential",
];

fn delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';' | '{' | '}' | '[' | ']' | '(' | ')' | '<' | '>' | '|')
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Redactor {
    /// Lower-case account names that must never appear (user name, home folder name).
    names: Vec<String>,
}

impl Redactor {
    /// Scrubber for the current account: `USER`, `USERNAME`, `LOGNAME` and the home folder name.
    pub(crate) fn for_current_user() -> Self {
        let mut names: Vec<String> = ["USER", "USERNAME", "LOGNAME"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .collect();
        for home in ["HOME", "USERPROFILE"] {
            if let Some(name) = std::env::var_os(home)
                .and_then(|h| std::path::PathBuf::from(h).file_name().map(|n| n.to_string_lossy().into_owned()))
            {
                names.push(name);
            }
        }
        Self::with_names(&names)
    }

    pub(crate) fn with_names<S: AsRef<str>>(names: &[S]) -> Self {
        let mut names: Vec<String> = names
            .iter()
            .map(|n| n.as_ref().trim().to_lowercase())
            .filter(|n| n.chars().count() >= 3)
            .collect();
        names.sort();
        names.dedup();
        Self { names }
    }

    /// Marker for one word, or `None` when the word is safe.
    pub(crate) fn classify(&self, word: &str) -> Option<&'static str> {
        let lower = word.to_lowercase();
        if lower.contains("://") || lower.starts_with("www.") || lower.starts_with("mailto:") || lower.starts_with("file:") {
            return Some("[url]");
        }
        if let Some((local, domain)) = word.split_once('@')
            && !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
        {
            return Some("[email]");
        }
        let b = word.as_bytes();
        let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
        if drive
            || word.starts_with("~/")
            || word.starts_with("~\\")
            || word.contains('\\')
            || (word.starts_with('/') && word.len() > 1 && word[1..].contains('/'))
        {
            return Some("[path]");
        }
        if self.names.iter().any(|n| lower.contains(n.as_str())) {
            return Some("[user]");
        }
        if PREFIXES.iter().any(|p| lower.starts_with(p)) && word.len() >= 12 {
            return Some("[secret]");
        }
        if let Some((key, value)) = lower.split_once(['=', ':'])
            && !value.is_empty()
            && SECRET_KEYS.iter().any(|k| key.ends_with(k))
        {
            return Some("[secret]");
        }
        if token_like(word) {
            return Some("[secret]");
        }
        None
    }

    /// Scrub free text. Returns the scrubbed text and the number of replaced words.
    pub(crate) fn scrub(&self, text: &str) -> (String, u64) {
        let mut out = String::with_capacity(text.len());
        let mut count = 0;
        let mut start: Option<usize> = None;
        let mut credential_next = false;
        let flush = |out: &mut String, word: &str, count: &mut u64, credential_next: &mut bool| {
            let marker = if *credential_next && word.len() >= 8 {
                Some("[secret]")
            } else {
                self.classify(word)
            };
            *credential_next = SCHEMES.contains(&word.to_lowercase().trim_end_matches(':'));
            match marker {
                Some(m) => {
                    out.push_str(m);
                    *count += 1;
                }
                None => out.push_str(word),
            }
        };
        for (i, c) in text.char_indices() {
            if delimiter(c) {
                if let Some(s) = start.take() {
                    flush(&mut out, &text[s..i], &mut count, &mut credential_next);
                }
                out.push(c);
            } else if start.is_none() {
                start = Some(i);
            }
        }
        if let Some(s) = start {
            flush(&mut out, &text[s..], &mut count, &mut credential_next);
        }
        (out, count)
    }
}

/// Long runs of base64/hex-like characters that mix character classes, as API keys do.
fn token_like(word: &str) -> bool {
    if !word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=' | '.')) {
        return false;
    }
    let digits = word.bytes().any(|b| b.is_ascii_digit());
    let upper = word.bytes().any(|b| b.is_ascii_uppercase());
    let lower = word.bytes().any(|b| b.is_ascii_lowercase());
    (word.len() >= 32 && digits && (upper || lower)) || (word.len() >= 20 && digits && upper && lower)
}
