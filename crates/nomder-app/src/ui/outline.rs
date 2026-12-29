//! Outline routing and navigation. The panel and every request are bound to
//! the active document; Rune provides focus traversal for the virtual rows.
use super::theme::Palette;
use crate::workspace::{Document, Mode, State, continuous_viewport::scroll_key};
use nomder_core::{outline::Heading, semantic_windows::{HeadingRef, Outline}};
use rune::{Color, El, Icon, ScrollSpec, Tx, col, el, icon, row, text, text_input, tok};
use std::borrow::Cow;


#[derive(Debug, Clone, Copy)]
enum Origin {
    Source,
    Live,
    Find,
    Preview,
}

#[derive(Default)]
pub(crate) struct Navigation {
    within: Option<u64>,
    origin: Option<(u64, Origin)>,
}

pub(super) fn shortcut_label() -> String {
    crate::keymap::outline_label(crate::keymap::Bind::OutlineFocus)
}

pub(super) fn available(s: &State) -> bool {
    s.active_doc().is_some_and(|doc| rows(doc).epoch().is_some() || !doc.literal_page())
}

fn supports_inline_outline(mode: Mode) -> bool {
    mode.preview() || mode == Mode::Live
}

pub(crate) fn shown(s: &State) -> bool {
    s.outline && available(s) && s.active_doc().is_some_and(|doc| supports_inline_outline(doc.mode))
}

fn blocked(s: &State) -> bool {
    s.settings.is_open()
        || s.file_picker_is_open()
        || s.pending_close.is_some()
        || s.tab_rename.is_some()
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
        || s.tab_picker.is_open()
        || s.menu.is_recent()
        || s.tab_context.is_some()
}

fn scope(id: u64) -> String {
    format!("outline-nav-{id}")
}

fn no_headings(id: u64) -> String {
    format!("outline-empty-{id}")
}

pub(crate) fn focus(s: &mut State, tx: &mut Tx) {
    focus_with_visibility(s, tx, true);
}

fn focus_with_visibility(s: &mut State, tx: &mut Tx, keyboard: bool) {
    if blocked(s) || !available(s) {
        return;
    }
    let Some(doc) = s.active_doc() else { return };
    let id = doc.id;
    let initial_mode = doc.mode;
    let switches_to_split = initial_mode == Mode::Editor;
    if s.outline_nav.within == Some(id) && shown(s) {
        return;
    }
    let origin = if s.find_open && s.query.focused {
        Origin::Find
    } else if initial_mode == Mode::Live {
        Origin::Live
    } else if initial_mode.editor() && (doc.editor().focused || !initial_mode.preview()) {
        Origin::Source
    } else {
        Origin::Preview
    };
    hold_visible_heading(s,tx);
    s.outline_nav.origin = Some((id, origin));
    s.outline = true; super::motion::begin_sidebar_transition(s, tx, super::motion::TransitionKind::OutlineSidebar);
    s.menu.close("outline");
    if switches_to_split {
        s.request_mode(Mode::Split, tx);
    }
    let Some(doc) = s.active_doc() else { return };
    let final_mode = doc.mode;
    crate::op_log::operation(crate::app_log::Level::Info, "outline_open", &[
        ("doc", crate::app_log::Value::Count(id)),
        ("mode", crate::app_log::Value::Code(crate::op_log::mode_name(initial_mode))),
        ("target_mode", crate::app_log::Value::Code(crate::op_log::mode_name(final_mode))),
        ("preserved_mode", crate::app_log::Value::Flag(initial_mode == final_mode)),
        ("headings", crate::app_log::Value::Count(rows(doc).len() as u64)),
        ("input", crate::app_log::Value::Code(if keyboard { "keyboard" } else { "pointer" })),
    ]);
    if rows(doc).len() == 0 {
        tx.focus(no_headings(id), keyboard);
    } else {
        // Ask Rune for the next stop in this group after it mounts. This
        // also finds focusable virtual rows without guessing render offsets.
        tx.focus_next_in(scope(id), keyboard);
    }
}

pub(super) fn toggle(s: &mut State, tx: &mut Tx) {
    toggle_with_visibility(s, tx, false);
}

fn toggle_with_visibility(s: &mut State, tx: &mut Tx, keyboard: bool) {
    if blocked(s) {
        return;
    }
    // #206: Narrow opens/closes the Outline drawer; Wide keeps the inline column.
    if super::narrow::is_narrow(s) {
        super::narrow::toggle_outline(s, tx);
        let _ = keyboard;
        return;
    }
    if shown(s) {
        hold_visible_heading(s,tx);
        return_to_document(s, tx, keyboard);
        s.outline = false; super::motion::begin_sidebar_transition(s, tx, super::motion::TransitionKind::OutlineSidebar);
    } else {
        focus_with_visibility(s, tx, keyboard);
    }
}

pub(crate) fn leave_focus(s: &mut State, tx: &mut Tx) -> bool {
    !blocked(s) && shown(s) && return_to_document(s, tx, true)
}

// Preserve a visible, revision-matched heading across width reflow. When
// reading between headings, the viewport's native first-visible anchor owns
// the position instead; never force a hidden chapter to the top.
fn hold_visible_heading(s:&State,tx:&mut Tx){
    let Some(doc)=s.active_doc().filter(|d| d.mode.preview()&&!super::preview::windowed(d))else{return};
    // Full-preview geometry was not tracked while the outline was hidden.
    if !shown(s)&&doc.mode!=Mode::Split{return}
    let source=rows(doc);
    if source.epoch().is_some(){return}
    let Some((revision,epoch,index))=doc.reading_position.outline_heading else{return};
    if revision!=doc.preview_revision||epoch.is_some()||index>=source.len(){return}
    let Some(snapshot)=doc.reading_position.snapshot.as_ref().filter(|p|p.revision==revision)else{return};
    let geometry=&doc.scroll_sync.preview;
    let Some(origin)=geometry.content_y.get()else{return};
    let Some(y)=geometry.block_y.borrow().get(&crate::workspace::BlockId::Heading(index)).copied()else{return};
    let pos=snapshot.position;
    let rel=y-origin-pos.offset[1];
    if rel>=-1.&&rel<=pos.viewport[1]{
        tx.keep_on_screen(format!("heading-{}-{index}",doc.id));
    }
}
fn return_to_document(s: &mut State, tx: &mut Tx, keyboard: bool) -> bool {
    let Some(doc) = s.active_doc() else {
        return false;
    };
    let id = doc.id;
    let is_live = doc.mode == Mode::Live;
    let live_focus = is_live.then(|| doc.live.as_ref().map(|l| l.focus_key()).unwrap_or_else(|| "input".into()));
    let source_visible = doc.mode.editor();
    let preview_scope = rows(doc).epoch().map_or_else(|| format!("scroll-{id}"), |epoch| scroll_key(id, epoch));
    if s.outline_nav.within != Some(id) {
        return false;
    }
    let origin = s
        .outline_nav
        .origin
        .take()
        .filter(|(document, _)| *document == id)
        .map_or(Origin::Preview, |(_, origin)| origin);
    match origin {
        Origin::Find if s.find_open => tx.focus("find", keyboard),
        Origin::Live => {
            if let Some(key) = live_focus {
                tx.focus(key, keyboard);
            } else {
                tx.focus(preview_scope, keyboard);
            }
        }
        Origin::Source if source_visible => tx.focus("input", keyboard),
        _ => {
            if let Some(key) = live_focus {
                tx.focus(key, keyboard);
            } else {
                tx.focus(preview_scope, keyboard);
            }
        }
    }
    true
}

static OUTLINE_ICON: Icon = Icon {
    name: "nomder-document-outline", view: 24.,
    body: r#"<path d="M8 5h12M8 12h12M8 19h12M4 5h.01M4 12h.01M4 19h.01" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
};
static COLLAPSE_ICON: Icon = Icon {
    name: "nomder-document-outline-collapse", view: 24.,
    body: r#"<path d="M6 12h13M10 8l-4 4 4 4M3 5v14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(super) fn width(document_width: f32) -> f32 {
    if document_width.is_finite() { (document_width * 0.24).clamp(100., 218.) } else { 218. }
}
pub(super) fn toggle_button(s: &State, p: &Palette, expanded: bool) -> El {
    let theme = super::theme::tok_for(s);
    let label = if expanded { "Hide Outline" } else { "Show Outline" };
    row().key("outline-direct").role("button").label(label).focusable(true)
        .tab_always(true).press_on_return().keeps_text_selection().expanded(expanded)
        .help(format!("{label} · {} to focus", shortcut_label()))
        .w(23.).h(23.).items_center().justify_center().radius(5.)
        .fill(p.sidebar).hover(theme.hover).press(theme.press).cursor(rune::Cursor::Pointer)
        .child(icon(if expanded { &COLLAPSE_ICON } else { &OUTLINE_ICON }, 15.).color(p.chrome))
        .disabled(!available(s)).on_key(|s: &mut State, ev, tx| {
            if ev.key == rune::Key::Enter {
                toggle_with_visibility(s, tx, true);
                true
            } else { false }
        }).on_press(toggle).press_motion(super::motion::MotionPolicy::current().press.0, super::motion::MotionPolicy::current().press.1)
}

pub(super) fn pane(s: &State, p: &Palette, window_width: f32) -> El {
    let theme = super::theme::tok_for(s);
    let doc = s.active_doc().expect("outline requires an active tab");
    let id = doc.id;
    let source = rows(doc);
    let count = source.len();
    let epoch = source.epoch();
    let title = if doc.large.is_some() && epoch.is_none() {
        "On this page"
    } else {
        "Outline"
    };

    let visible = visible_rows(doc, source);
    let filtered = filter_active(doc);
    let shown_count = visible.len();
    let generation = doc.reading_position.outline_ui.filter_generation;

    let group = col()
        .key(scope(id))
        .role("list")
        .label("Document outline")
        .focus_group()
        .w_full();
    let group = if shown_count > 256 {
        let map = visible.clone();
        group
            .growth(rune::GrowthSpec::default())
            .virtual_rows(
                shown_count,
                26.,
                |_: &State, i| Cow::Owned(format!("outline-row-{i}")),
                move |s: &State, i| {
                    let Some(doc) = s.active_doc().filter(|doc| doc.id == id) else {
                        return el();
                    };
                    let current = rows(doc);
                    if current.epoch() != epoch {
                        return el();
                    }
                    // Re-resolve through the current filter so a stale virtual
                    // index never points at the wrong original heading.
                    let index = if filter_active(doc) || filtered {
                        visible_rows(doc, current).get(i).copied()
                    } else {
                        map.get(i).copied()
                    };
                    let Some(index) = index.filter(|&index| index < current.len()) else {
                        return el();
                    };
                    col().w_full().child(heading(doc, current, index, s.theme.resolved()))
                },
            )
            .virtual_rows_version((epoch, doc.preview_revision, doc.reading_position.outline_heading, generation))
    } else if shown_count > 0 {
        group.children(visible.iter().map(|&i| heading(doc, source, i, s.theme.resolved())))
    } else if count > 0 && filtered {
        group.child(row_without_headings(
            no_match_key(id),
            "No matching headings",
            theme.text_secondary,
        ))
    } else {
        group.child(row_without_headings(
            no_headings(id),
            source.empty_label(),
            theme.text_secondary,
        ))
    };

    let width = width(window_width);
    col()
        .key(format!("outline-panel-{id}"))
        .w(width)
        .h_full()
        .fill(p.sidebar)
        .padding(6.)
        .gap(5.)
        .on_focus_within_change(move |s: &mut State, inside, tx| {
            if inside && s.active_id() == Some(id) {
                s.outline_nav.within = Some(id);
            } else if !inside && s.outline_nav.within == Some(id) {
                s.outline_nav.within = None;
            }
            tx.live_only();
        })
        .child(
            row().w_full().h(25.).items_center()
                .child(text(title).font(tok::type_::LABEL).color(theme.text_secondary).grow(1.))
                .child(toggle_button(s, p, true)),
        )
        .child(filter_input(doc, s.theme.resolved()))
        .child(
            col()
                .key(format!("outline-scroll-{id}"))
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .on_scroll_offset_state(move |s: &mut State, pos, tx| panel_scrolled(s, id, pos, tx))
                .on_layout_tx(move |s: &mut State, _, tx| panel_layout(s, id, tx))
                .child(group),
        )
}

#[derive(Clone, Copy)]
enum Rows<'a> {
    Page(&'a [Heading]),
    Whole { epoch: u64, headings: Option<&'a [HeadingRef]> },
}

impl Rows<'_> {
    fn len(self) -> usize {
        match self {
            Self::Page(headings) => headings.len(),
            Self::Whole { headings, .. } => headings.map_or(0, <[HeadingRef]>::len),
        }
    }

    fn epoch(self) -> Option<u64> {
        match self {
            Self::Page(_) => None,
            Self::Whole { epoch, .. } => Some(epoch),
        }
    }

    fn at_byte(self,byte:u64)->Option<usize>{
        let n=match self{
            Self::Page(h)=>h.partition_point(|head|head.offset as u64<=byte),
            Self::Whole{headings:Some(h),..}=>h.partition_point(|head|head.byte<=byte),
            Self::Whole{headings:None,..}=>0,
        };
        (self.len()>0).then_some(n.saturating_sub(1))
    }
    fn empty_label(self) -> &'static str {
        match self {
            Self::Whole { headings: None, .. } => "Document outline is unavailable for this file. Paged preview still has a page outline.",
            _ => "No headings",
        }
    }
}

fn rows(doc: &Document) -> Rows<'_> {
    let reading = doc.large.as_ref().and_then(|r| r.continuous.as_ref());
    if let Some(reading) = reading.filter(|r| r.engine.screen.is_some()) {
        let headings = match &reading.outline {
            Some(Outline::Complete(headings)) => Some(headings.as_slice()),
            _ => None,
        };
        return Rows::Whole { epoch: reading.epoch, headings };
    }
    Rows::Page(&doc.outline)
}

fn mark(doc:&mut Document,index:usize)->bool{
    let source=rows(doc);
    if index>=source.len(){return false}
    let next=Some((doc.preview_revision,source.epoch(),index));
    doc.reading_position.outline_follow=false;
    if doc.reading_position.outline_heading==next{return false}
    doc.reading_position.outline_heading=next;true
}
pub(crate) fn mark_byte(doc:&mut Document,byte:u64)->bool{
    rows(doc).at_byte(byte).is_some_and(|i|mark(doc,i))
}
/// Heading at the top of the current preview viewport, derived from the
/// revision-matched reading snapshot: the windowed anchor byte, the continuous
/// bookmark, or the normal preview's laid-out heading positions.
fn heading_from_viewport(doc:&Document,source:Rows<'_>)->Option<usize>{
    if source.epoch().is_some(){
        return doc.reading_position.continuous.map(|b|b.byte()).and_then(|b|source.at_byte(b));
    }
    let snapshot=doc.reading_position.snapshot.as_ref().filter(|p|p.revision==doc.preview_revision)?;
    if let Some(byte)=snapshot.anchor.as_ref().and_then(|a|super::scroll_sync::block_byte(doc,a.key())){
        return source.at_byte(byte as u64);
    }
    if super::preview::windowed(doc){return None}
    let geometry=&doc.scroll_sync.preview;
    let origin=geometry.content_y.get()?;
    let limit=snapshot.position.offset[1]+56.;
    geometry.block_y.borrow().iter().filter_map(|(id,y)|match id{
        crate::workspace::BlockId::Heading(index) if *y-origin<=limit=>Some(*index),
        _=>None,
    }).max().filter(|&index|index<source.len()).or_else(||(source.len()>0).then_some(0))
}
fn active_heading(doc:&Document,source:Rows<'_>)->Option<usize>{
    doc.reading_position.outline_heading
        .filter(|(revision,epoch,index)|*revision==doc.preview_revision&&*epoch==source.epoch()&&*index<source.len())
        .map(|(_,_,index)|index)
        .or_else(||{
            let byte=if source.epoch().is_some(){
                doc.reading_position.continuous.map(|b|b.byte())
            }else{
                doc.reading_position.snapshot.as_ref().filter(|p|p.revision==doc.preview_revision)
                    .and_then(|p|p.anchor.as_ref()).and_then(|a|super::scroll_sync::block_byte(doc,a.key())).map(|b|b as u64)
            };
            byte.and_then(|byte|source.at_byte(byte))
        })
        // After an external reload the marker and snapshot anchor belong to the
        // previous revision; recompute from the restored viewport (#102).
        .or_else(||heading_from_viewport(doc,source))
        .or_else(||(source.len()>0).then_some(0))
}
// Non-windowed rendered headings share the existing split-scroll geometry.
// Observe only when Outline is visible rather than paying for the index on
// every frame of ordinary focused reading.
pub(super) fn observe_position(s:&mut State,id:u64,pos:rune::ScrollPos,tx:&mut Tx){
    let visible=shown(s);
    let direct=matches!(pos.source,rune::ScrollSource::Direct|rune::ScrollSource::Momentum);
    let Some(doc)=s.active_doc_mut().filter(|d|d.id==id)else{tx.live_only();return};
    if !visible{
        if direct {doc.reading_position.outline_heading=None;}
        tx.live_only();return
    }
    if super::preview::windowed(doc){
        if direct&&pos.offset[1]<=0.5&&mark(doc,0){tx.local_only()}else{tx.live_only()}
        return
    }
    if doc.large.as_ref().is_some_and(|r|r.continuous.is_some()){tx.live_only();return}
    if !direct&&doc.reading_position.outline_heading.is_some(){tx.live_only();return}
    use crate::workspace::BlockId;
    let target={
        let geometry=&doc.scroll_sync.preview;
        geometry.content_y.get().and_then(|origin|{
            geometry.block_y.borrow().iter().filter_map(|(id,y)|match id{
                BlockId::Heading(index) if *y-origin<=pos.offset[1]+56.=>Some(*index),
                _=>None,
            }).max()
        })
    };
    let changed=target.is_some_and(|i|mark(doc,i));
    if direct { tx.chain_step(|tx|{ note_reading_scroll(s,id,tx); tx.live_only(); }); }
    if changed{tx.local_only()}else{tx.live_only()}
}
fn row_without_headings(key: String, label: &'static str, color: Color) -> El {
    el().key(key)
        .role("group")
        .label(label)
        .focusable(true)
        .tab_always(true)
        .child(text(label).font(tok::type_::LABEL).color(color))
}

fn heading(doc: &Document, source: Rows<'_>, index: usize, resolved: nomder_core::theme::ResolvedTheme) -> El {
    let theme = super::theme::build_tok_theme(resolved.tokens, resolved.dark);
    let (title, level, seek) = match source {
        Rows::Page(headings) => (&*headings[index].title, headings[index].level, None),
        Rows::Whole { epoch, headings: Some(headings) } => {
            let h = &headings[index];
            (&*h.title, h.level, Some((epoch, h.byte)))
        }
        Rows::Whole { headings: None, .. } => unreachable!("empty outline has no rows"),
    };
    let id = doc.id;
    let revision = doc.preview_revision;
    let active=active_heading(doc,source)==Some(index);
    let (fg, bg) = if active { super::theme::outline_active_colors(resolved) } else { (theme.text, Color::TRANSPARENT) };
    col().w_full().min_w(0.)
        .pl(6. + (level.saturating_sub(1).min(4) as f32) * 10.).pr(5.)
        .h(26.).justify_center()
        .radius(4.).fill(bg).a11y_selected(active)
        .hover(theme.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(title.to_owned())
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .key(format!("toc-{id}-{index}"))
        .child(
            text(title.to_owned())
                .font(tok::type_::LABEL)
                .color(fg).truncate().w_full(),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let current = s.docs.iter().find(|d| d.id == id).is_some_and(|d| {
                d.preview_revision == revision && rows(d).epoch() == seek.map(|(epoch, _)| epoch)
            });
            if !current {
                let input = if tx.by_keys() { "keyboard_row" } else { "click" };
                log_navigate(id, revision, input, false, Some(index), "stale_revision");
                return;
            }
            let filtered = s.docs.iter().find(|d| d.id == id).is_some_and(filter_active);
            let input = if tx.by_keys() { "keyboard_row" } else { "click" };
            jump(s, id, index, input, filtered, tx);
        })
}

/// Reveal a pending Outline heading in the Split editor pane once the wrapped
/// source layout is settled. The jump is programmatic, so `scroll_sync` does not
/// mirror it back to the preview. Source text, selection and undo history are untouched.
pub(crate) fn reveal_split_source(d: &mut Document, tx: &mut Tx) {
    let Some(byte) = d.scroll_sync.outline_reveal else { return };
    if d.mode != Mode::Split {
        d.scroll_sync.outline_reveal = None;
        return;
    }
    let source = &d.scroll_sync.source;
    let Some(layout) = source.snapshot().filter(|_| source.is_wrap_settled()) else {
        tx.wake_after(std::time::Duration::from_millis(50));
        return;
    };
    let byte = byte.min(d.editor().text.len());
    let y = (layout.y_for_byte(byte) + layout.pad_y()).max(0.);
    let x = source.scroll_offset()[0];
    d.scroll_sync.outline_reveal = None;
    tx.scroll_to_instant(format!("editor-scroll-{}", d.id), x, y);
}

/// Retry pending Outline reveals for every open tab from the periodic app tick.
pub(crate) fn poll_split_source_reveals(s: &mut State, tx: &mut Tx) {
    let pending: Vec<u64> = s
        .docs
        .iter()
        .filter(|d| d.reading_position.outline_ui.pending_jump.is_some())
        .map(|d| d.id)
        .collect();
    for id in pending {
        observe_jump(s, id, tx);
    }
    // An external reload changes the preview revision without a reading scroll;
    // re-evaluate the active heading and panel follow once for the active tab.
    if let Some(id) = s.active_id()
        && shown(s)
        && s.docs.iter().find(|d| d.id == id).is_some_and(|d| {
            let source = rows(d);
            d.reading_position.outline_ui.logged_active.is_some_and(|logged| {
                Some(logged) != active_heading(d, source).map(|index| (d.preview_revision, source.epoch(), index))
            })
        })
    {
        if let Some(d) = s.docs.iter_mut().find(|d| d.id == id)
            && d.reading_position.outline_ui.follow_request.is_none()
        {
            d.reading_position.outline_ui.follow_request = Some("reload");
        }
        panel_layout(s, id, tx);
    }
    for d in &mut s.docs {
        reveal_split_source(d, tx);
    }
}

// ---------------------------------------------------------------------------
// Outline panel enhancements (#102): active-heading follow, keyword filter and
// keyboard flow from the filter field. Diagnostics carry counts, indices and
// reason codes only; heading titles, filter text and paths are never logged.
// ---------------------------------------------------------------------------

const ROW_HEIGHT: f32 = 26.;

fn filter_key(id: u64) -> String {
    format!("outline-filter-{id}")
}

fn no_match_key(id: u64) -> String {
    format!("outline-no-match-{id}")
}

fn tier(doc: &Document, source: Rows<'_>) -> &'static str {
    if source.epoch().is_some() {
        "continuous"
    } else if doc.large.is_some() {
        "paged"
    } else if super::preview::windowed(doc) {
        "windowed"
    } else {
        "normal"
    }
}

fn title_at<'a>(source: Rows<'a>, index: usize) -> &'a str {
    match source {
        Rows::Page(headings) => &headings[index].title,
        Rows::Whole { headings: Some(headings), .. } => &headings[index].title,
        Rows::Whole { headings: None, .. } => "",
    }
}

fn filter_query(doc: &Document) -> &str {
    doc.reading_position.outline_ui.filter.text.as_str()
}

fn filter_active(doc: &Document) -> bool {
    !filter_query(doc).is_empty()
}

/// Original heading indices visible under the current filter, in document order.
/// Cached per (revision, epoch, query), so frames never re-match unchanged input.
fn visible_rows(doc: &Document, source: Rows<'_>) -> Vec<usize> {
    let query = filter_query(doc);
    if query.is_empty() {
        return (0..source.len()).collect();
    }
    let cache = &doc.reading_position.outline_ui.matches;
    {
        let cached = cache.borrow();
        if let Some((revision, epoch, cached_query, rows)) = cached.as_ref()
            && *revision == doc.preview_revision
            && *epoch == source.epoch()
            && cached_query == query
        {
            return rows.clone();
        }
    }
    let needle = nomder_core::search::case_fold::fold_str(query);
    let rows: Vec<usize> = (0..source.len())
        .filter(|&i| nomder_core::search::case_fold::fold_str(title_at(source, i)).contains(&needle))
        .collect();
    *cache.borrow_mut() = Some((doc.preview_revision, source.epoch(), query.to_owned(), rows.clone()));
    rows
}

fn log_filter(doc: &Document, action: &'static str, started: std::time::Instant) {
    let source = rows(doc);
    let matched = visible_rows(doc, source).len();
    crate::op_log::operation(crate::app_log::Level::Info, "outline_filter", &[
        ("action", crate::app_log::Value::Code(action)),
        ("query_len", crate::app_log::Value::Count(filter_query(doc).chars().count() as u64)),
        ("total", crate::app_log::Value::Count(source.len() as u64)),
        ("matched", crate::app_log::Value::Count(matched as u64)),
        ("tier", crate::app_log::Value::Code(tier(doc, source))),
        ("duration_us", crate::app_log::Value::Count(started.elapsed().as_micros() as u64)),
    ]);
}

fn filter_changed(s: &mut State, tx: &mut Tx) {
    let started = std::time::Instant::now();
    let Some(doc) = s.active_doc_mut() else { return };
    let id = doc.id;
    doc.reading_position.outline_ui.filter_generation = doc.reading_position.outline_ui.filter_generation.wrapping_add(1);
    // A changed result set starts at its top.
    tx.scroll_to_instant(format!("outline-scroll-{id}"), 0., 0.);
    let doc = s.active_doc().expect("active document");
    log_filter(doc, "change", started);
}

fn clear_filter(doc: &mut Document, tx: &mut Tx, action: &'static str) -> bool {
    if doc.reading_position.outline_ui.filter.text.is_empty() {
        return false;
    }
    let started = std::time::Instant::now();
    doc.reading_position.outline_ui.filter = rune::TextEdit::new("");
    doc.reading_position.outline_ui.filter_generation = doc.reading_position.outline_ui.filter_generation.wrapping_add(1);
    let id = doc.id;
    tx.scroll_to_instant(format!("outline-scroll-{id}"), 0., 0.);
    log_filter(doc, action, started);
    true
}

/// Esc while focus is inside the Outline: a non-empty filter is cleared first;
/// otherwise the existing leave_focus returns to the document.
pub(crate) fn escape(s: &mut State, tx: &mut Tx) -> bool {
    if !blocked(s) && shown(s) {
        let inside = s.active_id().is_some_and(|id| s.outline_nav.within == Some(id));
        if inside
            && let Some(doc) = s.active_doc_mut()
            && !doc.reading_position.outline_ui.filter.is_composing()
            && clear_filter(doc, tx, "escape_clear")
        {
            return true;
        }
    }
    leave_focus(s, tx)
}

fn filter_key_input(s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    use rune::Key;
    let Some(doc) = s.active_doc() else { return false };
    if doc.reading_position.outline_ui.filter.is_composing() {
        return false;
    }
    let id = doc.id;
    let source = rows(doc);
    let visible = visible_rows(doc, source);
    match ev.key {
        Key::Down | Key::Up if !ev.mods.shift && !ev.mods.cmd && !ev.mods.alt => {
            if source.len() == 0 {
                tx.focus(no_headings(id), true);
            } else if visible.is_empty() {
                tx.focus(no_match_key(id), true);
            } else {
                let index = if ev.key == Key::Down { visible[0] } else { visible[visible.len() - 1] };
                tx.focus_in(scope(id), format!("toc-{id}-{index}"), true);
                tx.scroll_into_view_in(format!("outline-scroll-{id}"), format!("toc-{id}-{index}"));
            }
            true
        }
        Key::Escape => {
            let Some(doc) = s.active_doc_mut() else { return false };
            let id = doc.id;
            if clear_filter(doc, tx, "escape_clear") {
                // Clearing rebuilds the field; keep keyboard focus in the Outline.
                tx.focus(filter_key(id), true);
                return true;
            }
            return leave_focus(s, tx);
        }
        Key::Enter => {
            let filtered = filter_active(doc);
            match visible.first().copied() {
                Some(index) => {
                    jump(s, id, index, "filter_enter", filtered, tx);
                    let _ = return_to_document(s, tx, true);
                }
                None => {
                    let revision = doc.preview_revision;
                    log_navigate(id, revision, "filter_enter", filtered, None, "no_match");
                }
            }
            true
        }
        _ => false,
    }
}

pub(crate) fn log_navigate_in_mode(
    id: u64,
    revision: u64,
    mode: Mode,
    input: &'static str,
    filtered: bool,
    target: Option<usize>,
    outcome: &'static str,
) {
    crate::op_log::operation(crate::app_log::Level::Info, "outline_navigate", &[
        ("doc", crate::app_log::Value::Count(id)),
        ("revision", crate::app_log::Value::Count(revision)),
        ("mode", crate::app_log::Value::Code(crate::op_log::mode_name(mode))),
        ("preserved_mode", crate::app_log::Value::Flag(true)),
        ("input", crate::app_log::Value::Code(input)),
        ("filtered", crate::app_log::Value::Flag(filtered)),
        ("target", crate::app_log::Value::Count(target.map_or(u64::MAX, |i| i as u64))),
        ("target_heading_idx", crate::app_log::Value::Count(target.map_or(u64::MAX, |i| i as u64))),
        ("outcome", crate::app_log::Value::Code(outcome)),
    ]);
}

fn log_navigate(id: u64, revision: u64, input: &'static str, filtered: bool, target: Option<usize>, outcome: &'static str) {
    crate::op_log::operation(crate::app_log::Level::Info, "outline_navigate", &[
        ("doc", crate::app_log::Value::Count(id)),
        ("revision", crate::app_log::Value::Count(revision)),
        ("input", crate::app_log::Value::Code(input)),
        ("filtered", crate::app_log::Value::Flag(filtered)),
        ("target", crate::app_log::Value::Count(target.map_or(u64::MAX, |i| i as u64))),
        ("outcome", crate::app_log::Value::Code(outcome)),
    ]);
}

/// Track active Outline heading while scrolling in Live Edit (#108).
pub(crate) fn observe_live_position(s: &mut State, id: u64, pos: rune::ScrollPos, tx: &mut Tx) {
    if !shown(s) {
        return;
    }
    let direct = matches!(pos.source, rune::ScrollSource::Direct | rune::ScrollSource::Momentum);
    let Some(doc) = s.active_doc_mut().filter(|d| d.id == id && d.mode == Mode::Live) else {
        return;
    };
    if doc.outline.is_empty() {
        return;
    }
    let anchor = crate::workspace::view_anchor::capture_from_live(doc, pos);
    let target = if pos.offset[1] <= 0.5 {
        Some(0)
    } else {
        // Prefer headings whose measured landmark Y is at or above scroll top + 56px.
        let pts = &doc.view_anchor.live_landmarks.points;
        let by_y = if !pts.is_empty() {
            doc.outline.iter().enumerate().filter_map(|(i, h)| {
                let y = pts.binary_search_by_key(&h.offset, |&(b, _)| b).ok().map(|k| pts[k].1)?;
                (y <= pos.offset[1] + 56.).then_some(i)
            }).max()
        } else {
            None
        };
        by_y.or_else(|| {
            let p = doc.outline.partition_point(|h| h.offset <= anchor.source_byte);
            Some(p.saturating_sub(1))
        })
    };
    let changed = target.is_some_and(|i| mark(doc, i));
    if direct {
        tx.chain_step(move |tx| {
            note_reading_scroll(s, id, tx);
            tx.live_only();
        });
    }
    if changed {
        // The Live Edit scroll handler marks its transaction `live_only`, which
        // skips the view rebuild. The Outline highlight is view state, so ask for
        // a rebuild through a chained step that does not keep `live_only`;
        // otherwise the logged active heading advances while the highlight stays
        // on the previously clicked row (#108).
        tx.chain_step(|_| {});
    }
}

/// Activate original heading `index` exactly like clicking its row.
fn jump(s: &mut State, id: u64, index: usize, input: &'static str, filtered: bool, tx: &mut Tx) {
    let Some(doc) = s.active_doc_mut().filter(|d| d.id == id) else { return };
    let source = rows(doc);
    let revision = doc.preview_revision;
    if index >= source.len() {
        log_navigate(id, revision, input, filtered, Some(index), "stale_revision");
        return;
    }
    let epoch = source.epoch();
    let seek = match source {
        Rows::Whole { epoch, headings: Some(headings) } => Some((epoch, headings[index].byte)),
        _ => None,
    };
    mark(doc, index);
    crate::workspace::view_anchor::supersede_pending(doc, "outline");
    if let Some(byte) = doc.outline.get(index).map(|h| h.offset) {
        crate::workspace::view_anchor::record_heading_anchor(doc, byte);
    }
    if doc.mode == Mode::Live {
        if let Some(byte) = doc.outline.get(index).map(|h| h.offset) {
            let serial = doc.view_anchor.next_live_serial();
            doc.view_anchor.live_jump = Some(crate::workspace::view_anchor::PendingLiveJump {
                revision,
                index,
                source_byte: byte,
                input,
                filtered,
                applied_y: None,
                serial,
            });
        } else {
            log_navigate_in_mode(id, revision, Mode::Live, input, filtered, Some(index), "stale_revision");
        }
        return;
    }
    doc.reading_position.outline_ui.pending_jump = Some((revision, epoch, index, input, filtered));
    if let Some((epoch, byte)) = seek {
        s.activate_continuous_heading(id, epoch, byte, tx);
    } else if let Some(d) = s.active_doc_mut().filter(|d| d.id == id) {
        d.reading_position.cancel_continuous();
        crate::ui::preview::scroll_heading_to_top(tx, id, index);
        if d.mode == Mode::Split && let Some(byte) = d.outline.get(index).map(|h| h.offset) {
            d.scroll_sync.outline_reveal = Some(byte);
            reveal_split_source(d, tx);
        }
    }
}

/// Record a requested jump as completed only once the preview reports the
/// target heading placed near the top of its viewport.
fn observe_jump(s: &mut State, id: u64, tx: &mut Tx) {
    let Some(doc) = s.docs.iter_mut().find(|d| d.id == id) else { return };
    let Some((revision, epoch, index, input, filtered)) = doc.reading_position.outline_ui.pending_jump else { return };
    if revision != doc.preview_revision || epoch != rows(doc).epoch() {
        doc.reading_position.outline_ui.pending_jump = None;
        log_navigate(id, revision, input, filtered, Some(index), "stale_revision");
        return;
    }
    // Placement is observed from the laid-out heading and preview viewport.
    // Continuous reading has no `heading-{id}-{index}` elements; its virtual rows
    // are keyed by epoch and the unit's source byte.
    let target_key = match rows(doc) {
        Rows::Whole { epoch, headings: Some(headings) } if index < headings.len() => {
            crate::workspace::continuous_viewport::row_key(epoch, headings[index].byte)
        }
        _ => format!("heading-{id}-{index}"),
    };
    let viewport = rows(doc).epoch().map_or_else(|| format!("scroll-{id}"), |epoch| scroll_key(id, epoch));
    tx.read_layout(viewport, move |_s: &mut State, view, tx| {
        tx.read_layout(target_key, move |s: &mut State, heading, _tx| {
            let Some(doc) = s.docs.iter_mut().find(|d| d.id == id) else { return };
            if doc.reading_position.outline_ui.pending_jump != Some((revision, epoch, index, input, filtered)) {
                return;
            }
            if revision != doc.preview_revision || epoch != rows(doc).epoch() {
                doc.reading_position.outline_ui.pending_jump = None;
                log_navigate(id, revision, input, filtered, Some(index), "stale_revision");
                return;
            }
            let placed = match (view, heading) {
                (Some([_, top, _, height]), Some([_, y, _, _])) => {
                    let rel = y - top;
                    rel >= -96. && rel <= height.max(64.) && rel <= 96. // windowed wrapper sits above its painted heading (#59)
                }
                _ => false,
            };
            if placed {
                doc.reading_position.outline_ui.pending_jump = None;
                log_navigate(id, revision, input, filtered, Some(index), "jumped");
            }
        });
    });
}

/// Called when a reading scroll updates the active heading (or resumes following).
pub(crate) fn note_reading_scroll(s: &mut State, id: u64, tx: &mut Tx) {
    let visible = shown(s);
    let Some(doc) = s.docs.iter_mut().find(|d| d.id == id) else { return };
    if !visible {
        return;
    }
    let ui = &mut doc.reading_position.outline_ui;
    ui.user_scrolled = false;
    ui.follow_request = Some("reading_scroll");
    panel_layout(s, id, tx);
}

fn log_active(doc: &Document, trigger: &'static str, previous: Option<usize>, index: Option<usize>, follow: &'static str) {
    let source = rows(doc);
    crate::op_log::operation(crate::app_log::Level::Info, "outline_active_heading", &[
        ("doc", crate::app_log::Value::Count(doc.id)),
        ("revision", crate::app_log::Value::Count(doc.preview_revision)),
        ("trigger", crate::app_log::Value::Code(trigger)),
        ("tier", crate::app_log::Value::Code(tier(doc, source))),
        ("previous", crate::app_log::Value::Count(previous.map_or(u64::MAX, |i| i as u64))),
        ("index", crate::app_log::Value::Count(index.map_or(u64::MAX, |i| i as u64))),
        ("follow", crate::app_log::Value::Code(follow)),
    ]);
}

/// Panel layout: decide whether the Outline panel follows the active heading.
fn panel_layout(s: &mut State, id: u64, tx: &mut Tx) {
    let focus_inside = s.outline_nav.within == Some(id);
    let visible = shown(s) && s.active_id() == Some(id);
    let Some(doc) = s.docs.iter_mut().find(|d| d.id == id) else { tx.live_only(); return };
    if !visible {
        tx.live_only();
        return;
    }
    let source = rows(doc);
    let active = active_heading(doc, source);
    let key = active.map(|index| (doc.preview_revision, source.epoch(), index));
    let ui = &doc.reading_position.outline_ui;
    let requested = ui.follow_request;
    let revision_changed = ui.logged_active.is_some_and(|(revision, epoch, _)| revision != doc.preview_revision || epoch != source.epoch());
    let changed = ui.logged_active != key;
    if !changed && requested.is_none() {
        tx.live_only();
        return;
    }
    let trigger = if revision_changed {
        "reload"
    } else if focus_inside {
        "outline_click"
    } else {
        requested.unwrap_or("reading_scroll")
    };
    let previous = ui.logged_active.filter(|_| !revision_changed).map(|(_, _, i)| i);
    let filtered = filter_active(doc);
    let display = active.and_then(|index| visible_rows(doc, source).iter().position(|&i| i == index));
    let already = display.is_some_and(|row| {
        doc.reading_position.outline_ui.panel.is_some_and(|(offset, height)| {
            let top = row as f32 * ROW_HEIGHT;
            height > 0. && top >= offset - 0.5 && top + ROW_HEIGHT <= offset + height + 0.5
        })
    });
    let follow = if filtered {
        "suspended_filter"
    } else if focus_inside {
        "suspended_focus"
    } else if doc.reading_position.outline_ui.user_scrolled {
        "suspended_user_scroll"
    } else if active.is_none() || display.is_none() {
        "no_active"
    } else if already {
        "already_visible"
    } else {
        "followed"
    };
    if follow == "followed" {
        let index = active.expect("followed active heading");
        tx.scroll_into_view_in(format!("outline-scroll-{id}"), format!("toc-{id}-{index}"));
    }
    let doc = s.docs.iter_mut().find(|d| d.id == id).expect("document");
    if changed || (requested.is_some() && follow == "followed") {
        log_active(doc, trigger, previous, active, follow);
    }
    let ui = &mut doc.reading_position.outline_ui;
    ui.logged_active = key;
    ui.follow_request = None;
    if matches!(follow, "followed" | "already_visible") {
        ui.followed = key;
    }
    if follow == "followed" { tx.local_only() } else { tx.live_only() }
}

fn panel_scrolled(s: &mut State, id: u64, pos: rune::ScrollPos, tx: &mut Tx) {
    if let Some(doc) = s.docs.iter_mut().find(|d| d.id == id) {
        let ui = &mut doc.reading_position.outline_ui;
        ui.panel = Some((pos.offset[1], pos.viewport[1]));
        if matches!(pos.source, rune::ScrollSource::Direct | rune::ScrollSource::Momentum) {
            ui.user_scrolled = true;
        }
    }
    tx.live_only();
}

fn filter_input(doc: &Document, resolved: nomder_core::theme::ResolvedTheme) -> El {
    let theme = super::theme::build_tok_theme(resolved.tokens, resolved.dark);
    let id = doc.id;
    text_input(&doc.reading_position.outline_ui.filter, tok::type_::LABEL)
        .key(filter_key(id))
        .label("Filter headings")
        .placeholder("Filter headings", theme.text_secondary)
        .single_line()
        .w_full()
        .h(25.)
        .px(6.)
        .align_y(rune::Align::Center)
        .color(theme.text)
        .fill(theme.bg)
        .radius(4.)
        .on_edit(move |s: &mut State| {
            &mut s.docs.iter_mut().find(|d| d.id == id).expect("outline document").reading_position.outline_ui.filter
        })
        .on_input_change(move |s: &mut State, tx| filter_changed(s, tx))
        .on_input_key(move |s: &mut State, ev, tx| filter_key_input(s, ev, tx))
}
