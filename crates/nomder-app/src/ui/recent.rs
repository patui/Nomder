//! A keyboard- and mouse-accessible list shared by the menu and Ctrl/Cmd+E.
use super::path_label::display_path;
use crate::workspace::State;
use rune::{El, el};
use rune_kit::{Kit, Menu, MenuItem, Placement};

pub(super) fn popup(s: &State, k: &Kit, overlays: &mut Vec<El>) -> El {
    let anchor = el().size(0., 35.);
    if !s.recent_menu {
        return anchor;
    }
    let mut menu = Menu::new("recent")
        .trigger(anchor)
        .label("Recent Files")
        .placement(Placement::BottomEnd)
        .min_width(330.)
        .max_width(500.)
        .focus_return("more")
        .open(true)
        .on_close(|s: &mut State| s.recent_menu = false);
    if s.recent.paths().is_empty() {
        menu = menu.item(
            MenuItem::new("No recent files")
                .key("recent-empty")
                .aria_disabled(true),
        );
    } else {
        for (index, path) in s.recent.paths().iter().enumerate() {
            let full = display_path(path);
            let title = path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_else(|| full.as_str().into());
            let folder = path.parent().map(display_path).unwrap_or_default();
            let path = path.clone();
            menu = menu.item(
                MenuItem::new(title.into_owned())
                    .key(format!("recent-item-{index}"))
                    .description(folder)
                    .help(full)
                    .on_select_tx(move |s: &mut State, tx| s.open_recent(path.clone(), tx)),
            );
        }
        menu = menu.separator().item(
            MenuItem::new("Clear Recent Files")
                .key("recent-clear")
                .on_select(State::clear_recent),
        );
    }
    menu.build(k, overlays)
}
