//! Native Live Edit viewport. This is the only editable view of projected bytes;
//! its handlers cannot save them as Markdown.
use crate::workspace::{State, live_edit::InputTarget};
use nomder_core::live_edit::{RawKind, Run, Style};
use rune::{
    Autocapitalize, Color, DecorationLine, El, Span, TextDecoration, TextStyle, TextSubstitutions,
    col, row, text, text_input, tok::Family,
};
use rune_kit::Kit;
use std::{cell::RefCell, collections::BTreeMap};

// The built-in Rune highlighter intentionally resolves unknown code tags to
// its universal AUTO lexer. Live code instead honors an explicit lexer name
// or an explicitly authored auto tag, never guesses an unknown language.
// Cache the upstream canonical resolution by normalized tag, with a bounded
// metadata-only cache. No user source text or independent editor is retained.
std::thread_local! {
    static CODE_LEXERS: RefCell<BTreeMap<String, Option<&'static str>>> =
        const { RefCell::new(BTreeMap::new()) };
}
fn code_lexer(tag: &str) -> Option<&'static str> {
    let tag = tag.trim_ascii().to_ascii_lowercase();
    CODE_LEXERS.with(|cache| {
        if let Some(found) = cache.borrow().get(&tag).copied() {
            return found;
        }
        // Public language resolver on an EMPTY lexical session. The actual
        // visible body still uses the existing bounded Highlighter below.
        let canonical = rune_kit::syntax::SyntaxSession::new(Some(&tag), "").lang_name();
        let resolved = match canonical {
            "plain" => None,
            "auto" if tag != "auto" => None,
            _ => Some(canonical),
        };
        let mut cache = cache.borrow_mut();
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(tag, resolved);
        resolved
    })
}

#[cfg(test)]
mod code_language_tests {
    use super::code_lexer;
    #[test]
    fn explicit_known_alias_and_auto_while_unknown_and_plain_have_no_lexer() {
        for tag in ["rust", "rs", "RUST", " RS "] {
            assert_eq!(code_lexer(tag), Some("rust"));
        }
        assert_eq!(code_lexer("Python"), Some("python"));
        assert_eq!(code_lexer("AUTO"), Some("auto"));
        for tag in [
            "",
            "Plain text",
            "text",
            "txt",
            "plain",
            "nomder-unknown-language",
        ] {
            assert_eq!(code_lexer(tag), None, "{tag}");
        }
    }
}

fn source_label(kind: RawKind) -> &'static str {
    match kind {
        RawKind::Code => "Code block",
        RawKind::Link => "Link",
        RawKind::Image => "Image",
        RawKind::List => "List",
        RawKind::Table => "Table",
        RawKind::Quote => "Quote",
        RawKind::Html => "HTML",
        RawKind::Math => "Math",
        RawKind::Mermaid => "Mermaid",
        RawKind::Rule => "Horizontal rule",
        RawKind::Gap => "Markdown source",
        RawKind::Syntax => "Markdown syntax",
    }
}

pub(super) fn inline_paint(k:&Kit,size:f32,runs:&[Run])->(Vec<Span>,Vec<TextDecoration>){
    let mut spans = Vec::new();
    let mut decorations = Vec::new();
    for run in runs {
        let span = Span::new(run.range.start, run.range.end);
        match run.style {
            Style::Heading(n) => spans.push(
                span.size(
                    size * match n {
                        1 => 1.9,
                        2 => 1.58,
                        3 => 1.32,
                        _ => 1.14,
                    },
                )
                .weight(650.),
            ),
            Style::Strong => spans.push(span.bold()),
            Style::Emphasis => spans.push(span.italic()),
            Style::Code => spans.push(span.mono().bg(k.c.layer_01, 1.)),
            Style::Link => {
                spans.push(span.color(k.role_color(rune_kit::TextRole::Link)));
                decorations.push(TextDecoration::new(
                    run.range.clone(),
                    DecorationLine::Underline,
                ));
            }
            Style::Strike => decorations.push(TextDecoration::new(
                run.range.clone(),
                DecorationLine::Strikethrough,
            )),
        }
    }
    (spans,decorations)
}

pub(super) fn pane(
    s: &State,
    k: &Kit,
    paper: Color,
    #[allow(unused_variables)] overlays: &mut Vec<El>,
) -> El {
    let d = s.active_doc().expect("active document");
    let id = d.id;
    let Some(l) = d.live.as_ref() else {
        let waiting = text("Preparing Live Edit…");
        return if paper.a < 1. { super::theme::material::surface(s, col().w_full().h_full().fill(paper).child(waiting)) } else { waiting };
    };
    let target = InputTarget::bind(d).expect("mounted Live Edit");
    let prefs = s.appearance.current();
    let size = 15. * f32::from(prefs.preview_percent) / 100.;
    let base = TextStyle::new(size, 400.)
        .family(super::typography::font(&prefs.preview_family, Family::Sans));
    let t = s.theme_tokens();
    let span_key = crate::workspace::incremental_md::LiveSpanKey {
        doc_id: id,
        source_model: d.editor().model_id(),
        source_revision: d.editor().content_revision(),
        dark: s.is_dark(),
        theme_sig: [t.canvas, t.accent],
        font_size_bits: size.to_bits(),
        runs_len: l.view.runs.len(),
        code_blocks_len: l.view.code_blocks.len(),
        raw_blocks_len: l.view.raw_blocks.len(),
    };
    let (spans, decorations) = crate::workspace::incremental_md::cached_live_spans(s, span_key, || {
        let (mut spans, decorations) = inline_paint(k, size, &l.view.runs);
        // Reuse the existing Rune lexer as presentation only. The body certificate
        // and native layout own every position; token colors never grant edits or
        // alter text/shaping. Upstream caches a bounded 128 KiB colored prefix.
        let lexer = rune_kit::syntax::Highlighter::builtin();
        let theme = rune_kit::syntax::SyntaxTheme::from_kit(k);
        for code in &l.view.code_blocks {
            let Some(body) = l.view.visible.get(code.visible.clone()) else {
                continue;
            };
            if body.is_empty() {
                continue;
            }
            spans.push(Span::new(code.visible.start, code.visible.end).mono());
            if let Some(language) = code_lexer(&code.language)
                && let Some(colors) = lexer.shared_color_spans(Some(language), body, &theme, 0)
                && colors.windows(2).all(|w| w[0].end <= w[1].start)
                && colors.iter().all(|c| {
                    c.start < c.end
                        && body.is_char_boundary(c.start as usize)
                        && body.is_char_boundary(c.end as usize)
                })
            {
                spans.extend(colors.iter().map(|c| {
                    Span::new(
                        code.visible.start + c.start as usize,
                        code.visible.start + c.end as usize,
                    )
                    .mono()
                    .color(c.color)
                }));
            }
        }
        // Raw fallback is an explicit source block, not an imitation rendered object.
        for raw in &l.view.raw_blocks {
            spans.push(Span::new(raw.range.start, raw.range.end).mono());
        }
        (spans, decorations)
    });
    // A single native Rune input still owns IME, glyph hit testing, caret and
    // selection. Paint/hit metadata belongs to its native layout, not a second
    // code-editor gutter whose separately measured rows drift on wrapped headings.
    let mut field = text_input(&l.field, base)
        .key("input")
        .label(
            if l.view
                .lines
                .iter()
                .any(|line| matches!(line.kind, nomder_core::live_edit::LineKind::Task { .. }))
            {
                "Live Markdown editor. Shift+F6 focuses task checkboxes."
            } else {
                "Live Markdown editor"
            },
        )
        .w_full()
        .min_h(base.line_px() + 8.)
        .color(k.c.text_base)
        .caret(k.c.text_base, k.selection())
        .dir(rune::Direction::Ltr)
        .wrap_greedy()
        .line_home_end(true)
        .indent_with_tab(false)
        .text_substitutions(TextSubstitutions::NONE)
        .autocapitalize(Autocapitalize::None)
        .autocorrect(false)
        .multi_caret_click(rune::MultiCaretClick::Off)
        .spans(spans)
        .text_decorations(decorations)
        .without_field_menu()
        // Rune's read-only property is inherited by native descendants.
        // Do not mark the outer host read-only merely because a child cell
        // is composing: that disables the very child's IME cancel/commit.
        // The main accessor, focus and command guards enforce its ownership.
        .read_only(l.pending.is_some())
        .on_focus_change(move |s: &mut State, focused, tx| s.live_main_focus(target, focused, tx))
        .on_edit_opt(move |s: &mut State| s.live_input(target))
        .on_input_change(move |s: &mut State, tx| s.live_changed(target, tx))
        .on_input_copy(move |s: &mut State, cut, tx| s.live_copy(target, cut, tx))
        .on_input_paste(move |s: &mut State, content, tx| s.live_paste_guard(target, content, tx))
        .on_input_selection(move |s: &mut State, _| s.live_selection(target))
        .on_input_key(move |s: &mut State, ev, tx| {
            if !s.active_doc().is_some_and(|d| target.matches(d)) {
                return true;
            }
            if super::live_rows::task_focus_shortcut(ev) {
                if !super::live_rows::focus_task_controls(s, target, size, tx) {
                    s.status = "No available task checkboxes in Live Edit.".into();
                }
                return true;
            }
            // The Markdown commands are disabled in native code, not the
            // toolbar navigation itself. Keep F6 / Shift+F6 keyboard access.
            if ev.key == rune::Key::Function(6)
                && !ev.mods.shift
                && !ev.mods.alt
                && !ev.mods.ctrl
                && !ev.mods.cmd
                && !ev.mods.logo
                && s.active_doc().is_some_and(|d| d.live_code_selection())
            {
                tx.focus("format-visibility", true);
                return true;
            }
            if s.live_input_key(target, ev, tx) {
                return true;
            }
            if ev.key == rune::Key::Tab && ev.mods.ctrl {
                s.cycle_tab(ev.mods.shift, tx);
                return true;
            }
            if s.active_doc().is_some_and(|d| d.mapped_live_selection()) {
                return super::formatting_toolbar::source_key(s, id, ev, tx);
            }
            false
        });
    // Rune's selected-text drag path is disabled whenever a press handler is
    // installed, even if it declines the event. Only intercept parent presses
    // while the mounted native cell owns input (including its IME transaction).
    // Other Live views retain the existing native selection/drag semantics.
    if l.cell.is_some() {
        field = field
            .on_input_press(move |s: &mut State, press, tx| s.live_main_press(target, press, tx));
    }
    let mut pane = col()
        .key("live-viewport")
        .grow(1.)
        .h_full()
        .min_w(0.)
        .fill(paper);
    pane = super::theme::material::surface(s, pane);
    #[cfg(feature = "table-structure-edit")]
    if !l.view.tables.is_empty() {
        pane = pane.on_layout_tx(move |s: &mut State, rect, tx| {
            s.observe_live_table_viewport(target, rect, tx)
        });
    }
    let source_hint = if !l.view.raw_blocks.is_empty() {
        let active = l.view.raw_at(l.field.focus);
        let n = l.view.raw_blocks.len();
        let label = active.map_or_else(
            || {
                format!(
                    "{n} {} shown as Markdown source",
                    if n == 1 { "block" } else { "blocks" }
                )
            },
            |b| format!("Editing Markdown source: {}", source_label(b.kind)),
        );
        let mut hint = row()
            .key("live-source-hint")
            .label(label.clone())
            .w_full()
            .h(24.)
            .px(18.)
            .gap(8.)
            .items_center()
            .child(text(label).font(k.ty.small).color(k.c.text_muted));
        if active.is_some() && l.pending.is_none() {
            hint = hint.child(
                super::controls::button("live-source-open", "Open in Source", s.is_dark(), |s, tx| {
                    s.open_in_source(tx)
                })
                .py(2.)
                .px(6.),
            );
        }
        Some(hint)
    } else {
        None
    };
    // Unapplied text is genuine recovery state, not a toast. Its actions
    // stay in the viewport chrome and wrap independently of the document,
    // including a narrow reading area with Files open.
    if l.pending.is_some() {
        pane = pane.child(
            col().key("live-pending").role("status").w_full().min_w(0.).px(8.).gap(3.)
                .child(text("Unapplied edit. Your Markdown is unchanged.").font(k.ty.small).color(k.c.text_base).w_full().wrap())
                .child(row().w_full().min_w(0.).gap(4.).flex_wrap().items_center()
                    .child(super::controls::button("live-copy-pending","Copy attempt",s.is_dark(),
                        move |s,tx|s.copy_pending_live(target,tx))
                        .label("Copy attempted version").press_on_return().tab_always(true))
                    .child(super::controls::button("live-discard","Discard edit",s.is_dark(),
                        move |s,tx|s.discard_pending_live(target,tx))
                        .label("Discard attempted edit").press_on_return().tab_always(true))),
        );
    }
    if l.pending_cell.is_some() {
        pane = pane.child(
            col().key("live-pending-cell").role("status").w_full().min_w(0.).px(8.).gap(3.)
                .child(text("Unapplied table cell. Your Markdown is unchanged.").font(k.ty.small).color(k.c.text_base).w_full().wrap())
                .child(row().w_full().min_w(0.).gap(4.).flex_wrap().items_center()
                    .child(super::controls::button("live-cell-copy-pending","Copy attempt",s.is_dark(),
                        move |s,tx|s.copy_pending_cell(target,tx))
                        .label("Copy attempted cell text").press_on_return().tab_always(true))
                    .child(super::controls::button("live-cell-discard","Discard edit",s.is_dark(),
                        move |s,tx|s.discard_pending_cell(target,tx))
                        .label("Discard attempted cell edit").press_on_return().tab_always(true))),
        );
    }
    let field = super::live_tables::attach(s, k, target, base, field);
    let field=super::live_images::attach(s,k,target,base,field);
    let field=super::live_math::attach(s,k,target,base,field);
    let field=super::live_mermaid::attach(s,k,target,base,field);
    let mut pane = pane.child(super::live_rows::chrome(s, k, target, size, field));
    if !l.view.tables.is_empty() {
        let mut hint = row()
            .key("live-table-hint")
            .w_full()
            .h(24.)
            .px(18.)
            .gap(8.)
            .items_center()
            .child(
                text(if l.cell.as_ref().is_some_and(|c|c.lens.is_verbatim()) {
                    "Read-only Markdown selection · Open in Source"
                } else if l.cell.is_some() {
                    "Cell · Tab · Esc"
                } else {
                    "Table · Click a cell or press Enter on the table line"
                })
                .font(k.ty.small)
                .color(k.c.text_muted),
            )
            .child(
                super::controls::button(
                    "live-table-source-open",
                    "Edit table Markdown",
                    s.is_dark(),
                    |s, tx| s.open_in_source(tx),
                )
                .py(2.)
                .px(6.),
            );
        #[cfg(feature = "table-structure-edit")]
        if let Some(button) = super::live_tables::actions_trigger(s, k, target, overlays) {
            hint = hint.child(button);
        }
        pane = pane.child(hint);
    }
    #[cfg(feature = "table-structure-edit")]
    if !l.view.tables.is_empty() {
        pane = pane.child(super::live_tables::actions_context(s, k, overlays));
        super::live_tables::actions_confirm(s, k, overlays);
    }
    // A compact language/command cue outside the editable/clipboard bytes.
    // A single code object advertises its language even when the caret is
    // outside. In a multi-code document, the active object owns the cue.
    if !l.view.code_blocks.is_empty() {
        let active = l.view.code_at(l.field.focus);
        let badge =
            active.or_else(|| (l.view.code_blocks.len() == 1).then(|| &l.view.code_blocks[0]));
        let mut hint = row()
            .key("live-code-hint")
            .w_full()
            .h(24.)
            .px(18.)
            .gap(8.)
            .items_center();
        if let Some(code) = badge {
            let label = format!("Code block: {}  ·  Tab / Shift+Tab indent", code.language);
            hint = hint.child(
                text(label.clone())
                    .key(format!("live-code-language-{}", code.source_row))
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .label(label),
            );
        } else {
            let n = l.view.code_blocks.len();
            hint = hint.child(
                text(format!("{n} code blocks  ·  Select a block to edit"))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            );
        }
        if l.pending.is_none() && active.is_some() {
            hint = hint.child(
                super::controls::button(
                    "live-code-source-open",
                    "Edit fence in Source",
                    s.is_dark(),
                    |s, tx| s.open_in_source(tx),
                )
                .py(2.)
                .px(6.),
            );
        }
        pane = pane.child(hint);
    }
    if d.live_line_break_escape_ready(){
        pane=pane.child(row().key("live-line-break-refusal").w_full().h(24.).px(18.).gap(8.).items_center()
            .child(text("This line break requires Source.").font(k.ty.small).color(k.c.text_muted))
            .child(super::controls::button("live-line-break-source","Open in Source",s.is_dark(),move |s,tx|s.open_live_line_break_source(target,tx)).py(2.).px(6.)));
    }
    if let Some(hint) = source_hint {
        pane.child(hint)
    } else {
        pane
    }
}
