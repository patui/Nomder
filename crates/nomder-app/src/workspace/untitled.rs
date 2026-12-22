//! Human-facing draft names and their internal, restart-stable identities.
use super::{Document, State};
use nomder_core::session::{Target, Untitled};
use std::time::{SystemTime, UNIX_EPOCH};

const MARKER: &str = "\nnomder-untitled-v1:";

pub(super) fn name(tab: Untitled) -> String {
    format!("Untitled-{}.md", tab.number)
}

pub(super) fn hint(tab: Untitled) -> String {
    format!("{}{MARKER}{:032x}", name(tab), tab.id)
}

pub(super) fn from_hint(hint: &str) -> Option<Untitled> {
    let (name, id) = hint.split_once(MARKER)?;
    let tab = Untitled {
        id: u128::from_str_radix(id, 16).ok()?,
        number: name
            .strip_prefix("Untitled-")?
            .strip_suffix(".md")?
            .parse()
            .ok()?,
    };
    tab.valid().then_some(tab)
}

impl State {
    pub(super) fn reserve_untitled_numbers(&mut self) {
        let largest = self
            .session
            .snapshot()
            .tabs()
            .iter()
            .filter_map(|tab| match tab.target {
                Target::Named(_) => None,
                Target::Untitled(key) => Some(key.number),
            })
            .max()
            .unwrap_or(0);
        self.next_untitled = self.next_untitled.max(largest + 1);
    }

    pub(super) fn next_untitled_number(&mut self) -> u64 {
        loop {
            let number = self.next_untitled;
            self.next_untitled += 1;
            // A real file named Untitled-N.md may already be open. Don't duplicate its title.
            let title = format!("Untitled-{number}.md");
            if !self.docs.iter().any(|doc| {
                doc.untitled.is_some_and(|key| key.number == number)
                    || doc
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|p| p.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case(&title))
            }) {
                return number;
            }
        }
    }

    pub(super) fn new_untitled_key(&mut self) -> Untitled {
        let number = self.next_untitled_number();
        // This local identity is not a credential. Time, process, and document ID
        // distinguish two drafts that happen to have the same visible number.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let id = (nanos << 56) ^ (u128::from(std::process::id()) << 24) ^ u128::from(self.next_id);
        Untitled { id, number }
    }

    pub(super) fn add_untitled(&mut self, restored: Option<Untitled>) {
        let mut tab = restored.unwrap_or_else(|| self.new_untitled_key());
        if self
            .docs
            .iter()
            .any(|d| d.untitled.is_some_and(|key| key.number == tab.number))
        {
            tab.number = self.next_untitled_number();
        }
        self.next_untitled = self.next_untitled.max(tab.number + 1);
        let mut doc = Document::new(self.next_id, None, String::new(), None, 0);
        doc.untitled = Some(tab);
        let id = doc.id;
        self.docs.push(doc);
        self.select_existing(Some(id));
        self.next_id += 1;
    }
}
