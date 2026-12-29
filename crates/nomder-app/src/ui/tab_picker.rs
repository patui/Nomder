//! Search long tab strips using Rune's existing virtualized searchable list.
//! The closed picker neither creates rows nor touches document payloads.
use super::{path_label::display_path, tab_window, theme::Palette};
use crate::workspace::State;
use nomder_core::search::file_rank::rank_titled_paths;
use rune::{Color, Cursor, El, Icon, icon, row};
use rune_kit::{Combobox, ComboboxOption, Kit, Placement};

static TAB_LIST: Icon = Icon {
    name: "nomder-open-tabs",
    view: 24.,
    body: r#"<path d="M4 5h16M4 9h16M4 13h16m-12 4 4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(super) fn visible(s: &State) -> bool {
    tab_window::enabled(s.docs.len()) || s.tab_picker.is_open()
}

pub(super) fn button(s: &State, k: &Kit, p: &Palette, overlays: &mut Vec<El>) -> El {
    let theme = super::theme::tok_for(s);
    let trigger = row()
        .key("open-tabs-button")
        .role("button")
        .label("Open Tabs")
        .help("Open Tabs")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(23., 23.)
        .items_center()
        .justify_center()
        .radius(5.)
        .fill(Color::TRANSPARENT)
        .hover(theme.hover)
        .press(theme.press)
        .child(icon(&TAB_LIST, 15.).color(p.chrome));
    let options = if s.tab_picker.is_open() {
        (0..s.docs.len())
            .map(|i| {
                let tab = s.tab_header_at(i);
                let detail = tab.path.map(display_path).unwrap_or_default();
                ComboboxOption::new(tab.id.to_string(), tab.title).detail(detail)
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let selected = s.active_id().map(|id| id.to_string());
    Combobox::new(
        "nomder-open-tabs",
        &s.tab_picker,
        &options,
        |s: &mut State| &mut s.tab_picker,
    )
    .trigger(trigger)
    .label("Open Tabs")
    .current(selected.as_deref())
    .search_label("Search open tabs")
    .search_placeholder("Search open tabs…")
    .empty_message("No matching tabs")
    .placement(Placement::BottomEnd)
    .width(380.)
    .max_height(300.)
    .filter_with(|options, query| {
        rank_titled_paths(options.len(), query, |i| {
            (options[i].label.as_str(), options[i].detail.as_str())
        })
    })
    .on_choose(|s, id, tx| {
        if let Ok(id) = id.parse()
            && s.activate_tab(id)
        {
            super::motion::begin_tab_transition(s, tx);
            s.reveal_active_tab(tx);
        }
    })
    .build(k, overlays)
}
