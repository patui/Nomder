use super::controls::button;
use crate::workspace::{FindResult, Hits, Mode, State};
use rune::{
    El, TextEdit, Tx, row, text, text_input,
    tok::{self, type_},
};
use rune_kit::Markdown;

fn toggle_button(
    key: &'static str,
    label: &'static str,
    help: &'static str,
    active: bool,
    dark: bool,
    t: tok::Theme,
    click: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button(key, label, dark, click)
        .label(help)
        .help(help)
        .a11y_selected(active)
        .fill(if active { t.hover } else { t.card })
}

fn input_style(input: El, t: tok::Theme) -> El {
    input
        .single_line()
        .w(235.)
        .h(27.)
        .px(8.)
        .align_y(rune::Align::Center)
        .color(t.text)
        .fill(t.bg)
        .radius(4.)
}

/// Reset navigation after the query or an option changes.
fn reset_find_results(s: &mut State) {
    s.search_index = None;
    s.preview_search.clear_steps();
    s.preview_search.reveal_after_mode.set(None);
    s.preview_search.reveal_epoch.set(s.preview_search.reveal_epoch.get().wrapping_add(1));
    if let Some(r) = s.active_doc_mut().and_then(|d| d.large.as_mut()) {
        // Drop any in-flight or shown large-file hit computed under the old query/options.
        r.invalidate_disk_find();
        r.hit = None;
        r.reveal_hit = false;
        if s.status == SEARCHING_DISK {
            s.status.clear();
        }
    }
}

pub(crate) fn find_visible(s: &State) -> bool {
    s.find_open && s.active_doc().is_some_and(|d| d.mode.preview() || d.mode == Mode::Live || s.replace_available())
}

pub(super) fn find_panel(s: &State, result: Option<&FindResult>) -> El {
    use rune::col;
    let t = super::theme::tok_for(s);
    let label = if s.active_doc().expect("pane requires an active tab").large.is_some() {
        "Find in file source"
    } else {
        "Find in preview"
    };
    let replace_available = s.replace_available();
    let mut find_row = row()
        .w_full()
        .h(37.)
        .items_center()
        .gap(4.)
        .px(12.)
        .fill(t.card)
        .child(
            input_style(
                text_input(&s.query, type_::LABEL)
                    .key("find")
                    .label(label)
                    .placeholder(label, t.text_secondary),
                t,
            )
                .on_edit(|s: &mut State| &mut s.query)
                .on_input_key(|s: &mut State, ev, tx| {
                    if ev.key == rune::Key::Enter && s.active_doc().is_some_and(|d| d.large.is_some() || d.mode.preview() || d.mode == Mode::Live) && !s.query.is_composing() {
                        find_step(s, tx, !ev.mods.shift);
                        true
                    } else {
                        false
                    }
                })
                .on_input_change(|s: &mut State, _| reset_find_results(s)),
        )
        .child(
            toggle_button("find-match-case", "Aa", "Match Case", s.find_match_case, s.is_dark(), super::theme::control_tok(s.theme.resolved()), |s, _| {
                s.find_match_case = !s.find_match_case;
                reset_find_results(s);
            }),
        )
        .child(
            toggle_button("find-whole-word", "ab", "Whole Word", s.find_whole_word, s.is_dark(), super::theme::control_tok(s.theme.resolved()), |s, _| {
                s.find_whole_word = !s.find_whole_word;
                reset_find_results(s);
            }),
        )
        .child(
            text(if let Some(r) = s.active_doc().expect("pane requires an active tab").large.as_ref() {
                if r.find.is_some() { "Searching…".to_owned() } else { String::new() }
            } else { match result {
                Some(FindResult::Pending) => "Searching…".to_owned(),
                Some(FindResult::Failed) => "Search failed".to_owned(),
                Some(FindResult::Ready(hits)) => hits.len().to_string(),
                None => "0".to_owned(),
            } })
                .key("find-count")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(button("prev", "↑", s.is_dark(), |s, tx| {
            find_step(s, tx, false)
        }))
        .child(button("next", "↓", s.is_dark(), |s, tx| {
            find_step(s, tx, true)
        }));
    if replace_available {
        find_row = find_row.child(toggle_button(
            "toggle-replace",
            "Replace",
            "Toggle Replace (Ctrl+H)",
            s.replace_open,
            s.is_dark(),
            super::theme::control_tok(s.theme.resolved()),
            |s, _| s.toggle_replace_row(),
        ));
    } else if s.active_doc().is_some_and(|d| d.mode == crate::workspace::Mode::Live && d.editable()) {
        // Same explicit transition as Ctrl+H, never an invisible source edit.
        find_row = find_row.child(button("live-replace-source", "Replace in Source", s.is_dark(),
            |s,tx| s.reveal_replace(tx)));
    }
    find_row = find_row.child(button("close-find", "×", s.is_dark(), |s, _| {
        s.find_open = false;
        s.replace_open = false;
        s.query = TextEdit::new("");
        if let Some(r) = s.active_doc_mut().and_then(|d| d.large.as_mut())
            && r.continuous.as_ref().is_some_and(|view| view.engine.screen.is_some())
        {
            r.invalidate_disk_find();
            if s.status == SEARCHING_DISK {
                s.status.clear();
            }
        }
        s.preview_search.clear();
        s.search_index = None;
    }));
    let mut panel = col().w_full().child(find_row);
    if replace_available && s.replace_open {
        panel = panel.child(
            row()
                .key("replace-row")
                .w_full()
                .h(37.)
                .items_center()
                .gap(4.)
                .px(12.)
                .fill(t.card)
                .child(
                    input_style(
                        text_input(&s.replace_text, type_::LABEL)
                            .key("replace-input")
                            .label("Replace with")
                            .placeholder("Replace with", t.text_secondary),
                        t,
                    )
                    .on_edit(|s: &mut State| &mut s.replace_text)
                    .on_input_key(|s: &mut State, ev, tx| {
                        if ev.key == rune::Key::Enter {
                            s.replace_current(tx);
                            true
                        } else {
                            false
                        }
                    }),
                )
                .child(button("replace-one", "Replace", s.is_dark(), |s, tx| {
                    s.replace_current(tx)
                }))
                .child(button("replace-all", "Replace All", s.is_dark(), |s, tx| {
                    s.replace_all(tx)
                })),
        );
    }
    panel
}

pub(crate) fn reveal_find(s: &mut State, tx: &mut Tx) {
    s.menu.close("find");
    let Some(d) = s.active_doc() else { return };
    let needs_preview = !d.mode.preview();
    s.find_open = true;
    s.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
    s.replace_open = false;
    if needs_preview {
        s.request_mode(Mode::Split, tx);
    }
    tx.focus("find", true);
}
pub(crate) const SEARCHING_DISK: &str = "Searching file source…";

pub(crate) fn find_step(s: &mut State, tx: &mut Tx, forward: bool) {
    let options = s.find_options();
    crate::op_log::operation(crate::app_log::Level::Info, "find_step", &[
        ("forward", crate::app_log::Value::Flag(forward)),
        ("query_len", crate::app_log::Value::Count(s.query.text.chars().count() as u64)),
        ("match_case", crate::app_log::Value::Flag(options.match_case)),
        ("whole_word", crate::app_log::Value::Flag(options.whole_word))]);
    let q = s.query.text.clone();
    let options = s.find_options();
    if let Some(r) = s.active_doc_mut().and_then(|d| d.large.as_mut()) {
        if q.is_empty() { return; }
        s.status = match r.start_find(&q, forward, options) {
            Ok(()) => SEARCHING_DISK.into(),
            Err(error) => error,
        };
        tx.wake_after(std::time::Duration::from_millis(30));
        return;
    }
    if s.active_doc().is_some_and(|d| d.mode == crate::workspace::Mode::Live) {
        s.request_mode(crate::workspace::Mode::Split, tx);
    }
    let Some(d) = s.active_doc() else { return };
    if !d.mode.preview() || d.literal_page() {
        return;
    }
    let result = s.preview_search.lookup(d, &s.query.text, s.find_options());
    let hits = match &result {
        FindResult::Pending => {
            s.preview_search.queue_step(d.mode, s.search_index, forward);
            return;
        }
        FindResult::Failed => return,
        FindResult::Ready(hits) => hits,
    };
    let count = hits.len();
    if count == 0 {
        return;
    }
    let index = match (s.search_index, forward) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(current), true) => (current % count + 1) % count,
        (Some(current), false) => (current % count + count - 1) % count,
    };
    reveal_find_index(s, hits, index, tx);
    // Selection is navigation state; highlights already represent every hit.
    tx.live_only();
}

/// Exact current result, shared by immediate and deferred navigation.
fn reveal_find_index(s: &mut State, hits: &Hits, index: usize, tx: &mut Tx) {
    let Some(d) = s.active_doc().filter(|d| d.mode.preview() && !d.literal_page()) else { return };
    if index >= hits.len() { return; }
    let mark = Markdown::highlight_key(index);
    if super::preview::windowed(d)
        && let Some(range) = hits[index].first()
        && let Some(row) = super::preview::row_key_at(d, range.start)
    {
        let scope = format!("scroll-{}", d.id);
        if let Some(target) = super::preview::table_find_target(s, d, range.start, &row) {
            // Reveal the precise nested row in this transaction. The outer table frame can
            // already be visible while a distant body row is not mounted.
            tx.scroll_center_highlight_in_instant(scope, target, mark);
        } else {
            tx.scroll_center_highlight_in(scope, row, mark);
        }
    } else {
        tx.scroll_into_view(mark);
    }
    s.search_index = Some(index);
}

/// Poll before rendering the frame, so the result and any requested navigation
/// become visible together. No stale result is ever returned by lookup.
pub(crate) fn poll_background_find(s: &mut State, tx: &mut Tx) -> bool {
    if !find_visible(s) || s.settings.is_open() || s.history.workbench.open() {
        s.preview_search.clear();
        return false;
    }
    let Some(d) = s.active_doc().filter(|d| d.large.is_none()) else {
        s.preview_search.clear();
        return false;
    };
    let (changed, steps) = s.preview_search.poll(d, &s.query.text, s.find_options());
    if let Some(delay) = s.preview_search.poll_delay() { tx.wake_after(delay); }
    if let Some(steps) = steps
        && let FindResult::Ready(hits) = s.preview_search.lookup(d, &s.query.text, s.find_options())
        && let Some(index) = steps.index(d.mode, hits.len())
    {
        reveal_find_index(s, &hits, index, tx);
    }
    changed
}

/// After a Preview/Split switch, keep the active Find match visible (#12).
///
/// The unified view anchor restores the previous viewport-top position, but the
/// preview pane changes width (wrapping) and height (the Replace row), so a match
/// that sat near the bottom can end up outside the new viewport. Once the anchor
/// restore has settled, measure the active match and reveal it only when it is not
/// fully visible; an already visible match never causes a scroll.
pub(crate) fn reveal_find_match_after_mode_switch(s: &mut State, id: u64, tx: &mut Tx) {
    let Some((doc, index)) = s.preview_search.reveal_after_mode.get() else { return };
    if doc != id || !s.find_open {
        s.preview_search.reveal_after_mode.set(None);
        return;
    }
    let Some(d) = s.active_doc().filter(|d| d.id == id) else {
        s.preview_search.reveal_after_mode.set(None);
        return;
    };
    if !matches!(d.mode, Mode::Preview | Mode::Split) || d.large.is_some() {
        s.preview_search.reveal_after_mode.set(None);
        return;
    }
    if d.view_anchor.pending.as_ref().is_some_and(|p| p.need_preview) {
        // Let the mode-switch anchor restore finish first.
        return;
    }
    if s.preview_search.reveal_measuring.get() {
        return;
    }
    if s.search_index != Some(index) {
        s.preview_search.reveal_after_mode.set(None);
        return;
    }
    let result = s.preview_search.lookup(d, &s.query.text, s.find_options());
    if matches!(&result, FindResult::Pending) { return; }
    if result.hits().is_none_or(|hits| index >= hits.len()) {
        s.preview_search.reveal_after_mode.set(None);
        return;
    }
    s.preview_search.reveal_measuring.set(true);
    let epoch = s.preview_search.reveal_epoch.get();
    let scope = format!("scroll-{id}");
    let mark = Markdown::highlight_key(index);
    tx.read_highlights_after_layout(scope, [mark], move |s: &mut State, batch, tx| {
        s.preview_search.reveal_measuring.set(false);
        tx.live_only();
        if s.preview_search.reveal_epoch.get() != epoch || s.preview_search.reveal_after_mode.get() != Some((id, index)) {
            // A user scroll, query change or another switch superseded this check.
            return;
        }
        let Some(d) = s.active_doc().filter(|d| d.id == id) else {
            s.preview_search.reveal_after_mode.set(None);
            return;
        };
        if d.view_anchor.pending.as_ref().is_some_and(|p| p.need_preview) {
            // The restore is still moving the viewport; measure again afterwards.
            return;
        }
        let viewport_h = batch.viewport_rect.map(|r| r[3]).unwrap_or(0.);
        if viewport_h <= 0.5 {
            return;
        }
        let visible = batch.highlights.first().and_then(|h| h.as_ref()).is_some_and(|h| {
            h.top() >= -0.5 && h.bottom() <= viewport_h + 0.5
        });
        s.preview_search.reveal_after_mode.set(None);
        let outcome = if visible { "already_visible" } else { "revealed" };
        if !visible {
            reveal_find_match(s, id, index, tx);
        }
        crate::op_log::operation(crate::app_log::Level::Info, "find_reveal_after_mode", &[
            ("doc", crate::app_log::Value::Count(id)),
            ("match_index", crate::app_log::Value::Count(index as u64)),
            ("outcome", crate::app_log::Value::Code(outcome)),
        ]);
    });
}

/// Scroll the preview so Find match `index` is visible (centred), like Find navigation.
fn reveal_find_match(s: &mut State, id: u64, index: usize, tx: &mut Tx) {
    let Some(d) = s.active_doc().filter(|d| d.id == id) else { return };
    let result = s.preview_search.lookup(d, &s.query.text, s.find_options());
    let Some(hits) = result.hits() else { return };
    if index >= hits.len() {
        return;
    }
    let scope = format!("scroll-{id}");
    let mark = Markdown::highlight_key(index);
    let windowed_row = super::preview::windowed(d)
        .then(|| {
            hits[index]
                .first()
                .and_then(|range| super::preview::row_key_at(d, range.start).map(|row| (range.start, row)))
        })
        .flatten();
    if let Some((start, row)) = windowed_row {
        if let Some(target) = super::preview::table_find_target(s, d, start, &row) {
            tx.scroll_center_highlight_in_instant(scope, target, mark);
        } else {
            tx.scroll_center_highlight_in_instant(scope, row, mark);
        }
    } else {
        tx.scroll_center_in_instant(scope, mark);
    }
}

pub(super) fn large_reader(s: &State) -> El {
    let d = s.active_doc().expect("pane requires an active tab");
    let r = d
        .large
        .as_ref()
        .expect("large page controls only for large documents");
    let page = r.current + 1;
    let count = r.pages.len();
    let t = super::theme::tok_for(s);
    let prev = page.saturating_sub(1);
    row()
        .key("large-reader")
        .w_full()
        .h(36.)
        .items_center()
        .gap(7.)
        .px(12.)
        .fill(t.card)
        .child(
            text(if r.hit.is_some() { "Read-only · Search result in source" } else if d.literal_page() {
                "Read-only · Raw text (block crosses page)"
            } else {
                "Read-only · Page-local preview"
            })
            .color(t.text)
            .font(type_::LABEL)
            .key("large-reader-mode"),
        )
        .child(
            button("page-prev", "‹", s.is_dark(), move |s, tx| {
                s.go_to_page(Some(prev), tx)
            })
            .label("Previous page")
            .disabled(page == 1),
        )
        .child(
            text_input(&r.jump, type_::LABEL)
                .key("page-jump")
                .label("Go to page (press Enter)")
                .help("Type a page number and press Enter")
                .single_line()
                .w(56.)
                .h(25.)
                .px(6.)
                .align_y(rune::Align::Center)
                .color(t.text)
                .fill(t.bg)
                .radius(4.)
                .on_edit_opt(|s: &mut State| {
                    s.active_doc_mut()?.large.as_mut().map(|r| &mut r.jump)
                })
                .on_input_key(|s: &mut State, ev, tx| {
                    if ev.key == rune::Key::Enter {
                        s.go_to_page(None, tx);
                        true
                    } else {
                        false
                    }
                }),
        )
        .child(
            text(if r.worker.is_some() { "/ Indexing…".to_owned() } else if r.index_error.is_some() { "/ Index unavailable (reload to retry)".to_owned() } else { format!("/ {count}") })
                .key("page-count")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(
            button("page-next", "›", s.is_dark(), move |s, tx| {
                s.go_to_page(Some(page + 1), tx)
            })
            .label("Next page")
            .disabled(page == count),
        )
}
