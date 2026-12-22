//! Native, searchable system font pickers. Discover fonts only when a picker is opened.
use super::typography::{self, Target};
use crate::workspace::State;
use nomder_core::appearance::family_name;
use rune::{El, Key, KeyEvent, Tx};
use rune_kit::{Combobox, ComboboxOption, ComboboxState, Kit};
use std::{borrow::Cow, sync::OnceLock};

// Outside the allowed family-name alphabet, so a real font can never collide with Default.
const DEFAULT: &str = ":default";

#[derive(Default)]
pub(crate) struct FontPicker {
    editor: ComboboxState,
    preview: ComboboxState,
}

impl FontPicker {
    fn state(&self, target: Target) -> &ComboboxState {
        match target {
            Target::Editor => &self.editor,
            Target::Preview => &self.preview,
        }
    }

    fn state_mut(&mut self, target: Target) -> &mut ComboboxState {
        match target {
            Target::Editor => &mut self.editor,
            Target::Preview => &mut self.preview,
        }
    }

    pub(crate) fn dismiss(&mut self) -> bool {
        let was_open = self.editor.is_open() || self.preview.is_open();
        self.editor.close();
        self.preview.close();
        was_open
    }
}

fn key(target: Target) -> &'static str {
    match target {
        Target::Editor => "settings-editor-family",
        Target::Preview => "settings-preview-family",
    }
}

pub(super) fn dismiss_on_escape(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key != Key::Escape {
        return false;
    }
    if let Some(target) = [Target::Editor, Target::Preview]
        .into_iter()
        .find(|&target| s.font_picker.state(target).is_open())
    {
        s.font_picker.dismiss();
        tx.focus(format!("{}-value-trigger", key(target)), true);
        true
    } else {
        false
    }
}

fn default_label(target: Target) -> &'static str {
    match target {
        Target::Editor => "Default monospace",
        Target::Preview => "Default preview font",
    }
}

fn choices<'a>(
    target: Target,
    installed: impl IntoIterator<Item = &'a str>,
) -> Vec<ComboboxOption> {
    let mut options = vec![ComboboxOption::new(DEFAULT, default_label(target))];
    // Rune already sorts and deduplicates the inventory. Only offer names the same
    // preference codec applied by typography::set_family can read back unchanged.
    options.extend(installed.into_iter().filter_map(|name| {
        let name = family_name(name).ok()?;
        (!name.is_empty()).then(|| ComboboxOption::new(name, name))
    }));
    options
}

fn installed(target: Target) -> &'static [ComboboxOption] {
    static EDITOR: OnceLock<Vec<ComboboxOption>> = OnceLock::new();
    static PREVIEW: OnceLock<Vec<ComboboxOption>> = OnceLock::new();
    let slot = match target {
        Target::Editor => &EDITOR,
        Target::Preview => &PREVIEW,
    };
    slot.get_or_init(|| {
        choices(
            target,
            rune::text::installed_families().iter().map(|f| f.name()),
        )
    })
}

// A previously hand-entered family may differ only in case from the platform spelling.
fn installed_id<'a>(options: &'a [ComboboxOption], saved: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|item| item.id.eq_ignore_ascii_case(saved))
        .map(|item| item.id.as_str())
}

fn with_current<'a>(options: &'a [ComboboxOption], saved: &str) -> Cow<'a, [ComboboxOption]> {
    if saved.is_empty() || installed_id(options, saved).is_some() {
        Cow::Borrowed(options)
    } else {
        // Keep the preference intact if a font was uninstalled or came from another machine.
        let mut rows = options.to_vec();
        rows.insert(
            1,
            ComboboxOption::new(saved, saved)
                .detail("Saved font · not installed")
                .disabled(true),
        );
        Cow::Owned(rows)
    }
}

pub(super) fn field(s: &State, k: &Kit, target: Target, overlays: &mut Vec<El>) -> El {
    let p = s.appearance.current();
    let (saved, label) = match target {
        Target::Editor => (p.editor_family.as_str(), "Editor font family"),
        Target::Preview => (p.preview_family.as_str(), "Preview font family"),
    };
    let (preferred, display) = if saved.is_empty() {
        (DEFAULT, default_label(target))
    } else {
        (saved, saved)
    };
    let combo = s.font_picker.state(target);
    // Rune snapshots a builder's options for event handlers. Never clone the font catalog
    // or touch the OS registry for the two closed fields during ordinary Settings frames.
    let rows = if combo.is_open() {
        with_current(installed(target), saved)
    } else {
        Cow::Borrowed(&[][..])
    };
    let current = installed_id(&rows, preferred).unwrap_or(preferred);
    Combobox::new(key(target), combo, &rows, move |s: &mut State| {
        s.font_picker.state_mut(target)
    })
    .label(label)
    .current(Some(current))
    .current_label(Some(display))
    .search_label(if target == Target::Editor {
        "Search editor fonts"
    } else {
        "Search preview fonts"
    })
    .search_placeholder("Search fonts…")
    .empty_message("No matching fonts")
    .fill()
    .match_trigger_width()
    .max_height(224.)
    .on_choose(move |s, id, _| {
        typography::set_family(s, target, if id == DEFAULT { "" } else { id });
    })
    .build(k, overlays)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_valid_families_remain_distinct() {
        let rows = choices(
            Target::Editor,
            ["", DEFAULT, "Default monospace", "宋体", "A\nB"],
        );
        let ids: Vec<_> = rows.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, [DEFAULT, "Default monospace", "宋体"]);
        assert_eq!(
            choices(Target::Preview, []).first().unwrap().label,
            "Default preview font"
        );
    }

    #[test]
    fn missing_saved_family_is_visible_but_not_selectable() {
        let options = choices(Target::Editor, ["Test Sans"]);
        let known = with_current(&options, "TEST sans");
        assert_eq!(installed_id(&known, "TEST sans"), Some("Test Sans"));
        assert!(matches!(known, Cow::Borrowed(_)));
        let shown = with_current(&options, "No longer installed");
        assert!(!shown[0].disabled);
        assert!(shown[1].disabled);
        assert_eq!(shown[1].id, "No longer installed");
        assert_eq!(shown[2].id, "Test Sans");
        assert_eq!(options.len(), 2);
    }
}
