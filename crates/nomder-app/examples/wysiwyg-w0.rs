#![forbid(unsafe_code)]
//! Experimental W0 native source/display probe. This is not a shipping editor mode.

#[path = "../src/cjk_font.rs"]
mod cjk_font;

use nomder_core::wysiwyg_projection::conceal_ranges;
use rune::{AppSpec, Cx, El, TextEdit, col, text};
use rune_kit::{CodeEditor, Kit};

struct State {
    edit: TextEdit,
    projected: bool,
    exact: bool,
}

impl State {
    fn new() -> Self {
        let source = std::env::var("NOMDER_W0_SOURCE")
            .unwrap_or_else(|_| "# Heading\n\n**中文** and *italic*".to_owned());
        let mut state = Self { edit: TextEdit::new(&source), projected: true, exact: false };
        state.refresh();
        state
    }

    fn refresh(&mut self) {
        // Freeze projection while the native engine owns a composition.
        if self.edit.preedit().is_some() {
            return;
        }
        if self.projected && let Some(ranges) = conceal_ranges(&self.edit.text) {
            self.edit.set_concealed(ranges);
            self.exact = true;
        } else {
            self.edit.clear_concealed();
            self.exact = false;
        }
    }
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let kit = Kit::neutral(false);
    let edit = &s.edit;
    col().fill(kit.c.layer_01).padding(18.0).gap(10.0).w_full().h_full()
        .child(text("W0 native projection experiment").key("w0-title"))
        .child(text(if s.exact { "Projection" } else { "Raw fallback" }).key("w0-status"))
        .child(text("Toggle raw/projection").key("w0-toggle").focusable(true)
            .on_press(|s: &mut State| {
                if s.edit.preedit().is_none() {
                    s.projected = !s.projected;
                    s.refresh();
                }
            }))
        .child(CodeEditor::new(edit).key("w0-editor").label("W0 source model")
            .plain().wrap(true).line_numbers(false).rows(9)
            .on_edit(|s: &mut State| &mut s.edit)
            .on_change(|s: &mut State, _| s.refresh())
            .build(&kit))
        // Diagnostic nodes are observation-only: they never dispatch edits or place carets.
        .child(text(edit.text.clone()).key("w0-raw"))
        .child(text(edit.display().0).key("w0-display"))
        .child(text(format!("{}:{}:{}", edit.anchor, edit.focus, edit.content_revision()))
            .key("w0-caret"))
}

fn main() {
    rune::run(AppSpec {
        setup: Some(|_, _| cjk_font::preload()),
        poll: Some(|_, _, tx| cjk_font::register(tx)),
        ..AppSpec::new("Nomder W0 projection probe", (840.0, 600.0), State::new, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_markers_have_two_explicit_source_edges() {
        let raw = "**中文** and `code`";
        let mut edit = TextEdit::new(raw);
        let revision = edit.content_revision();
        edit.set_concealed(conceal_ranges(raw).unwrap());
        let display = edit.display_plain();
        let map = edit.display_map();
        assert_eq!(display, "中文 and code");
        // At the boundary after 文 the logical caret could be inside the
        // strong span (source byte 8) or after the closing delimiter (10).
        assert_eq!((map.display_to_model_start(6), map.display_to_model(6)), (8, 10));
        // Inside a visible Unicode span the mapping is unambiguous.
        assert_eq!((map.display_to_model_start(3), map.display_to_model(3)), (5, 5));
        for (offset, _) in display.char_indices().chain(std::iter::once((display.len(), '\0'))) {
            let left = map.display_to_model_start(offset);
            let right = map.display_to_model(offset);
            assert!(left <= right && raw.is_char_boundary(left) && raw.is_char_boundary(right));
            assert_eq!(map.model_to_display(left), offset);
            assert_eq!(map.model_to_display(right), offset);
        }
        edit.clear_concealed();
        assert_eq!(edit.text, raw);
        assert_eq!(edit.content_revision(), revision);
        assert!(!edit.has_history(), "mode switching must not create an undo step");
    }
}
