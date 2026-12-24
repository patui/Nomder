//! Transient in-window navigation. Never serialize this as a document or a session tab.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Section {
    #[default]
    Appearance,
    Editing,
    Images,
    FileAssociations,
    System,
    About,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Focus {
    Workspace,
    Source,
    Find,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReturnTarget {
    pub doc: Option<u64>,
    pub focus: Focus,
    pub editor_offset: Option<[f32; 2]>,
}

#[derive(Debug, Default)]
pub(crate) struct Navigation {
    pub section: Section,
    origin: Option<ReturnTarget>,
    pub confirm_clear: bool,
    queued_scroll: Option<(u64, [f32; 2])>,
}
impl Navigation {
    pub fn open(&mut self, origin: ReturnTarget) -> bool {
        if self.is_open() {
            return false;
        }
        self.origin = Some(origin);
        self.section = Section::Appearance;
        self.confirm_clear = false;
        self.queued_scroll = None;
        true
    }
    pub fn is_open(&self) -> bool {
        self.origin.is_some()
    }
    pub fn select(&mut self, section: Section) {
        self.section = section;
        self.confirm_clear = false;
    }
    pub fn leave(&mut self, current: Option<u64>) -> Option<Focus> {
        self.confirm_clear = false;
        let origin = self.origin.take()?;
        if origin.doc != current {
            return None;
        }
        self.queued_scroll = current
            .zip(origin.editor_offset)
            .filter(|(_, p)| p[0] > 0.5 || p[1] > 0.5);
        Some(origin.focus)
    }
    pub fn editor_mounted(&mut self, id: u64, max_y: f32) -> Option<[f32; 2]> {
        let (saved, offset) = self.queued_scroll?;
        if saved != id {
            self.queued_scroll = None;
            return None;
        }
        if offset[1] > 0.5 && max_y <= 0.5 {
            return None;
        }
        self.queued_scroll.take().map(|(_, offset)| offset)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum KeyAction {
    Open,
    Back,
    DismissChild,
    Document,
    Settings,
}
pub(crate) fn key_action(
    open: bool,
    nested: bool,
    blocked: bool,
    shortcut: bool,
    back: bool,
) -> KeyAction {
    if blocked {
        return KeyAction::Document;
    }
    if open {
        if back {
            if nested {
                KeyAction::DismissChild
            } else {
                KeyAction::Back
            }
        } else {
            KeyAction::Settings
        }
    } else if shortcut && !nested {
        KeyAction::Open
    } else {
        KeyAction::Document
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(id: u64) -> ReturnTarget {
        ReturnTarget {
            doc: Some(id),
            focus: Focus::Source,
            editor_offset: Some([0., 420.]),
        }
    }
    #[test]
    fn shortcut_and_menu_cannot_make_a_second_page() {
        let mut nav = Navigation::default();
        assert_eq!(
            key_action(false, false, false, true, false),
            KeyAction::Open
        );
        assert!(nav.open(source(5)));
        nav.select(Section::Images);
        assert!(!nav.open(source(10)));
        assert_eq!(nav.section, Section::Images);
        assert_eq!(nav.leave(Some(5)), Some(Focus::Source));
    }
    #[test]
    fn topmost_panel_first_and_no_document_fallthrough() {
        assert_eq!(
            key_action(true, true, false, false, true),
            KeyAction::DismissChild
        );
        assert_eq!(key_action(true, false, false, false, true), KeyAction::Back);
        assert_eq!(
            key_action(true, false, false, false, false),
            KeyAction::Settings
        );
        assert_eq!(
            key_action(false, true, false, true, false),
            KeyAction::Document
        );
        assert_eq!(
            key_action(false, false, true, true, false),
            KeyAction::Document
        );
    }
    #[test]
    fn offset_waits_for_layout_and_is_consumed_once() {
        let mut nav = Navigation::default();
        nav.open(source(5));
        nav.leave(Some(5));
        assert_eq!(nav.editor_mounted(5, 0.), None);
        assert_eq!(nav.editor_mounted(5, 800.), Some([0., 420.]));
        assert_eq!(nav.editor_mounted(5, 800.), None);
    }
    #[test]
    fn document_replacement_never_restores_a_different_documents_focus_or_scroll() {
        let mut nav = Navigation::default();
        nav.open(source(5));
        assert_eq!(nav.leave(Some(9)), None);
        assert_eq!(nav.editor_mounted(9, 800.), None);
        nav.open(source(5));
        nav.leave(Some(5));
        assert_eq!(nav.editor_mounted(8, 800.), None);
        assert_eq!(nav.editor_mounted(5, 800.), None);
    }
    #[test]
    fn empty_workspace_can_open_and_close_without_a_tab() {
        let mut nav = Navigation::default();
        assert!(nav.open(ReturnTarget {
            doc: None,
            focus: Focus::Workspace,
            editor_offset: None
        }));
        nav.select(Section::System);
        nav.confirm_clear = true;
        nav.select(Section::Editing);
        assert!(!nav.confirm_clear);
        assert_eq!(nav.leave(None), Some(Focus::Workspace));
        assert!(!nav.is_open());
        assert_eq!(nav.leave(None), None);
    }
}
