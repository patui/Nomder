//! Proven token and focus state for the native Source/Split slash list.
//! Typing is never replaced by this state machine; only selecting an action
//! applies a normal source transaction over the verified literal slash.
use super::{State, Target};
use nomder_core::formatting::{self, Action, Patch, insert};
use rune::{Key, KeyEvent, Tx};

#[derive(Clone, Copy)]
enum Command {
    Rule,
    Reference(insert::Kind),
    Format(Action),
}

pub(crate) struct Entry {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
    command: Command,
}

pub(crate) const ENTRIES: &[Entry] = &[
    Entry { key: "rule", name: "Horizontal rule", command: Command::Rule },
    Entry { key: "link", name: "Link…", command: Command::Reference(insert::Kind::Link) },
    Entry { key: "image", name: "Image…", command: Command::Reference(insert::Kind::Image) },
    Entry { key: "h1", name: "Heading 1", command: Command::Format(Action::Heading(1)) },
    Entry { key: "h2", name: "Heading 2", command: Command::Format(Action::Heading(2)) },
];

#[derive(Default)]
pub(crate) struct Slash {
    arm: Option<Arm>,
    menu: Option<Menu>,
    next: u64,
}

#[derive(Clone, Copy)]
struct Arm {
    target: Target,
    slot: Slot,
    length: usize,
    source_identity: u64,
    model: u64,
}

pub(crate) struct Menu {
    pub(crate) serial: u64,
    pub(crate) active: Option<usize>,
    slot: Slot,
    target: Target,
    source_identity: u64,
    model: u64,
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub(super) byte: usize,
}

impl Slot {
    fn after(self) -> usize { self.byte + 1 }

    pub(super) fn still_literal(self, source: &str) -> bool {
        starts_line(source, self.byte)
            && source.as_bytes().get(self.byte) == Some(&b'/')
            && ends_line(source, self.after())
    }

    pub(super) fn source_without_slash(self, source: &str) -> Option<String> {
        (source.len() <= insert::MAX_COMMAND_SOURCE_BYTES + 1 && self.still_literal(source))
            .then(|| [&source[..self.byte], &source[self.after()..]].concat())
    }

    pub(super) fn replacing_slash(self, mut patch: Patch) -> Option<Patch> {
        // The planner ran against the same document with precisely '/' removed.
        // Nothing else may be selected/replaced by a first-stage slash action.
        if patch.range != (self.byte..self.byte) {
            return None;
        }
        patch.range.end = self.after();
        Some(patch)
    }
}

fn starts_line(source: &str, point: usize) -> bool {
    point <= source.len()
        && (point == 0 || source.as_bytes().get(point - 1) == Some(&b'\n'))
}

fn ends_line(source: &str, point: usize) -> bool {
    source.get(point..).is_some_and(|right| {
        right.is_empty() || right.starts_with('\n') || right.starts_with("\r\n")
    })
}

fn blank_at(source: &str, point: usize) -> bool {
    starts_line(source, point) && ends_line(source, point)
}

impl State {
    pub(crate) fn dismiss_slash(&mut self) {
        self.formatting.slash.arm = None;
        self.formatting.slash.menu = None;
    }

    /// A user scroll should not leave an unseen keyboard command armed.
    /// No additional view commit when the popup was already closed.
    pub(crate) fn dismiss_slash_on_scroll(&mut self, id: u64) -> bool {
        if self.formatting.slash.menu.is_none() || self.active_id() != Some(id) {
            return false;
        }
        self.dismiss_slash();
        true
    }

    pub(crate) fn dismiss_stale_slash(&mut self) {
        if self.slash_menu().is_none() {
            self.formatting.slash.menu = None;
        }
    }

    pub(crate) fn slash_menu(&self) -> Option<&Menu> {
        let menu = self.formatting.slash.menu.as_ref()?;
        let target = self.format_target()?;
        let d = self.active_doc()?;
        let e = d.editor();
        (target.same_source(menu.target)
            && d.preview_identity() == menu.source_identity
            && e.model_id() == menu.model
            && !d.disk_changed && !e.is_secure() && !e.is_rich()
            && menu.slot.still_literal(&e.text)).then_some(menu)
    }

    pub(crate) fn set_slash_active(&mut self, serial: u64, index: usize) {
        if index < ENTRIES.len() && self.slash_menu().is_some_and(|m| m.serial == serial) {
            if let Some(menu) = &mut self.formatting.slash.menu {
                menu.active = Some(index);
            }
        }
    }

    pub(crate) fn close_slash(&mut self, serial: u64) {
        if self.formatting.slash.menu.as_ref().is_some_and(|m| m.serial == serial) {
            self.dismiss_slash();
        }
    }

    pub(crate) fn slash_key(&mut self, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let unmodified = !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.logo;
        if let Some((serial, selected)) = self.slash_menu().map(|m| (m.serial, m.active)) {
            if unmodified && !ev.mods.shift {
                match ev.key {
                    Key::Escape => {
                        self.close_slash(serial);
                        return true;
                    }
                    Key::Down | Key::Up => {
                        let index = match (selected, ev.key == Key::Down) {
                            (None, true) => 0,
                            (None, false) => ENTRIES.len() - 1,
                            (Some(current), true) => (current + 1) % ENTRIES.len(),
                            (Some(current), false) => (current + ENTRIES.len() - 1) % ENTRIES.len(),
                        };
                        self.set_slash_active(serial, index);
                        return true;
                    }
                    Key::Enter => {
                        // An explicit keyboard selection is required. Bare Enter
                        // at a literal slash still inserts a normal line break.
                        if let Some(index) = selected {
                            self.pick_slash(serial, ENTRIES[index].key, tx);
                            return true;
                        }
                    }
                    _ => {}
                }
            }
        }
        self.dismiss_slash();
        if unmodified && matches!(&ev.key, Key::Text(text) if text == "/") {
            self.arm_slash(id);
        }
        // Delegate to the actual native editor, including its normal Undo record.
        false
    }

    fn arm_slash(&mut self, id: u64) {
        if self.menu || self.recent_menu || self.tab_context.is_some() || self.formatting.menu.is_some() {
            return;
        }
        let Some(target) = self.format_target() else { return };
        let Some(d) = self.active_doc() else { return };
        let editor = d.editor();
        let [anchor, byte] = target.caret;
        if id != target.id || anchor != byte || d.disk_changed || editor.is_secure()
            || editor.is_rich() || !blank_at(&editor.text, byte)
        {
            return;
        }
        // Reuse the F1b blank-line/top-level proof; this parser runs only
        // for a real slash key on an empty physical line, never ordinary typing.
        if insert::rule(&editor.text, [byte; 2]).is_err() {
            return;
        }
        self.formatting.slash.arm = Some(Arm {
            target, slot: Slot { byte }, length: editor.text.len(),
            source_identity: d.preview_identity(), model: editor.model_id(),
        });
    }

    pub(crate) fn note_slash_source_change(&mut self, id: u64, tx: &mut Tx) {
        let arm = self.formatting.slash.arm.take();
        self.note_source_change(id, tx);
        let Some(arm) = arm else { return };
        let Some(target) = self.format_target() else { return };
        let Some(d) = self.active_doc() else { return };
        let editor = d.editor();
        let expected = Target {
            model_revision: arm.target.model_revision.saturating_add(1),
            caret: [arm.slot.after(); 2],
            ..arm.target
        };
        if id != target.id || !target.same_source(expected)
            || d.preview_identity() != arm.source_identity || editor.model_id() != arm.model
            || editor.text.len() != arm.length + 1 || d.disk_changed
            || !arm.slot.still_literal(&editor.text)
            || editor.last_edit().is_some_and(|e| e.new_rev == target.model_revision
                && (e.at as usize != arm.slot.byte || e.removed != 0 || e.inserted != 1))
        {
            return;
        }
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        let slash = &mut self.formatting.slash;
        slash.next = slash.next.wrapping_add(1);
        slash.menu = Some(Menu {
            serial: slash.next, active: None, slot: arm.slot, target,
            source_identity: arm.source_identity, model: arm.model,
        });
    }

    pub(crate) fn pick_slash(&mut self, serial: u64, key: &str, tx: &mut Tx) {
        let Some((slot, command)) = self.slash_menu().filter(|m| m.serial == serial)
            .and_then(|m| ENTRIES.iter().find(|entry| entry.key == key)
                .map(|entry| (m.slot, entry.command)))
        else { return };
        // Use a fresh render revision; the menu still proved the source revision.
        let Some(target) = self.format_target() else { return };
        self.close_slash(serial);
        if let Command::Reference(kind) = command {
            self.begin_insert_from_slash(target, kind, slot, tx);
            return;
        }
        let d = self.active_doc().expect("verified source");
        let Some(plain) = slot.source_without_slash(&d.editor().text) else { return };
        let patch = match command {
            Command::Rule => insert::rule(&plain, [slot.byte; 2]).ok(),
            Command::Format(action) => formatting::plan(&plain, [slot.byte; 2], action).ok().flatten(),
            Command::Reference(_) => None,
        };
        if let Some(patch) = patch.and_then(|p| slot.replacing_slash(p)) {
            self.apply_format_patch(target, patch, tx);
        } else {
            self.formatting.notice = Some((target.id, "This command cannot safely change this line."));
            tx.focus("input", false);
        }
    }
}

#[cfg(test)]
mod tests;
