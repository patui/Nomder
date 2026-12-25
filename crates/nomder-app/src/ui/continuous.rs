use super::{controls::button, preview, preview_style, theme::rgb, typography};
use crate::workspace::{
    State,
    continuous::PlanStatus,
    continuous_viewport::{FIND_MARK, row_key, scroll_key},
};
use nomder_core::{
    preview_style::Style,
    semantic_windows::{Kind, Unit},
};
use rune::{
    Color, El, GrowthSpec, ScrollSpec, col, el, row, text,
    tok::{self, type_},
};
use rune_kit::{Kit, Markdown, ScrollBar, ScrollBarStyle};
use std::borrow::Cow;

pub(super) fn active(s: &State) -> bool {
    s.active_doc()
        .and_then(|d| d.large.as_ref())
        .and_then(|r| r.continuous.as_ref())
        .is_some_and(|reading| reading.engine.screen.is_some())
}

pub(super) fn status(s: &State) -> Option<El> {
    let r = s.active_doc()?.large.as_ref()?;
    let reading = r.continuous.as_ref()?;
    let is_active = reading.engine.screen.is_some();
    let label = if is_active {
        "Read-only · Continuous preview"
    } else {
        match &reading.status {
            PlanStatus::Planning => "Paged preview · Preparing continuous view…",
            PlanStatus::Indexed(_) => "Paged preview · Continuous view available",
            PlanStatus::Compatibility(_) => "Paged preview · Compatibility mode",
            PlanStatus::Paused => "Paged preview · Reload to prepare continuous view",
        }
    };
    let t = tok::theme(s.dark);
    let mut content = row()
        .w_full()
        .h(34.)
        .px(12.)
        .gap(8.)
        .items_center()
        .fill(t.card)
        .child(
            text(label)
                .key("continuous-status")
                .truncate()
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    if is_active {
        let page = r.current + 1;
        content = content.child(button(
            "continuous-close",
            "Paged preview",
            s.dark,
            move |s, tx| {
                s.go_to_page(Some(page), tx);
            },
        ));
    } else if matches!(reading.status, PlanStatus::Indexed(_)) {
        content = content.child(button(
            "continuous-open",
            "Use continuous preview",
            s.dark,
            State::open_continuous,
        ));
    }
    Some(content)
}

fn estimate(unit: &Unit, percent: u16) -> f32 {
    let length = (unit.range.end - unit.range.start) as f32;
    let points = match unit.kind {
        Kind::Heading => 44.,
        Kind::FencedCode => 46. + (length / 76.).ceil() * 18.,
        Kind::Paragraph => 12. + (length / 100.).ceil() * 22.,
        Kind::Table | Kind::TightList => 24. + (length / 55.).ceil() * 22.,
    };
    (points * f32::from(percent) / 100.).max(28.)
}

pub(super) fn pane(s: &State, k: &Kit, background: Color) -> Option<El> {
    let d = s.active_doc()?;
    let reading = d.large.as_ref()?.continuous.as_ref()?;
    reading.engine.screen.as_ref()?;
    let PlanStatus::Indexed(units) = &reading.status else {
        return None;
    };
    let units = units.clone();
    let for_estimate = units.clone();
    let for_key = units.clone();
    let (doc, epoch) = (d.id, reading.epoch);
    let t = tok::theme(s.dark);
    let preferences = s.appearance.current();
    let percent = preferences.preview_percent;
    let scaled = k.with_text_scale(k.text_scale() * f32::from(percent) / 100.);
    let family = typography::font(&preferences.preview_family, tok::Family::Sans);
    let github =
        (s.preview_style.selected() == Style::GitHub).then(|| preview_style::GitHub::new(s.dark));
    let style = github.map_or_else(
        || preview_style::nomder_content(&scaled, s.dark, family),
        |colors| colors.markdown_content(&scaled, family),
    );
    let bg = github.map_or(background, |colors| colors.background);
    let list = col()
        .key("continuous-view")
        .label("Continuous Markdown preview")
        .w_full()
        .min_w(0.)
        .px(super::preview::content_padding(false))
        .pt(16.)
        .pb(24.)
        .growth(GrowthSpec::default())
        .virtual_rows(
            units.len(),
            48.,
            move |_: &State, index| Cow::Owned(row_key(epoch, for_key[index].range.start)),
            move |s: &State, index| {
                let screen = s
                    .active_doc()
                    .filter(|d| d.id == doc)
                    .and_then(|d| d.large.as_ref())
                    .and_then(|r| r.continuous.as_ref())
                    .filter(|reading| reading.epoch == epoch)
                    .and_then(|reading| reading.engine.screen.as_ref());
                let Some(screen) = screen else {
                    return el().min_h(28.);
                };
                let Some(source) = screen.bytes.get(&index) else {
                    return col().w_full().h(estimate(&units[index], percent)).no_scroll_anchor().child(
                        text("Loading section…")
                            .font(type_::LABEL)
                            .color(t.text_secondary),
                    );
                };
                let mut md = Markdown::borrowed()
                    .key(format!("continuous-unit-{index}"))
                    .dialect(preview::dialect())
                    .tasks_read_only()
                    .link_menu(false)
                    .link_targets(State::preview_link_target)
                    .on_link_tx(|s: &mut State, url, tx| {
                        // Same policy as the normal preview; never launches non-HTTP(S) targets.
                        s.follow_preview_link(url, tx);
                    });
                if screen.anchor.index == index
                    && let Some(mark) = screen.anchor.mark.clone()
                {
                    if let Some(query) = &screen.find_query {
                        if s.find_open && s.query.text.as_str() == query.as_str()
                            && s.active_doc().and_then(|d| d.large.as_ref())
                                .is_some_and(|r| r.is_continuous_find_cursor(query, screen.anchor.byte))
                        {
                            let active = rune_kit::markdown::Highlight::current().key(FIND_MARK);
                            md = md.highlights([(mark, active)]);
                        }
                    } else {
                        md = md.highlights([mark]);
                    }
                }
                col()
                    .w_full()
                    .min_w(0.)
                    .min_h(28.)
                    .child(md.render_str(&style, source))
            },
        )
        .virtual_rows_version(epoch)
        .virtual_row_estimates(move |_: &State, i| estimate(&for_estimate[i], percent))
        .virtual_row_estimates_version((epoch, percent))
        .virtual_overscan(0.65, 0.30)
        .on_visible_rows(move |s: &mut State, rows| s.note_continuous_view(doc, epoch, rows));

    Some(
        col()
            .key(scroll_key(doc, epoch))
            .role("region")
            .label("Read-only continuous document")
            .focusable(true)
            .w_full()
            .h_full()
            .min_w(0.)
            .grow(1.)
            .fill(bg)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list)
            .on_mount(move |s: &mut State, tx| s.reapply_continuous_route(doc, epoch, tx))
            .on_scroll_offset_state(move |s: &mut State, pos, tx| {
                if s.note_continuous_scroll(doc, epoch, pos) {
                    s.capture_continuous_position(false, tx);
                }
                tx.live_only();
            })
            .scroll_bar_styled(
                ScrollBarStyle::native(
                    if s.dark {
                        rgb(95, 98, 105)
                    } else {
                        rgb(211, 211, 211)
                    },
                    if s.dark {
                        rgb(125, 128, 135)
                    } else {
                        rgb(173, 175, 179)
                    },
                )
                .inside()
                .always_visible()
                .width(8.),
            ),
    )
}
