//! Image lightbox and Mermaid enlarge overlays. Pixels come from the existing preview cache.
use super::{controls::button, preview_style};
use crate::workspace::State;
use nomder_core::preview_style::Style;
use rune::{
    Color, El, Image, Tx, col, el, row, text,
    tok::{self, type_},
};
use rune_kit::{Canvas, ImageZoom, Kit, Preview, ZoomPan};

#[derive(Clone)]
pub(crate) struct ImageView {
    pub(crate) image: Image,
    pub(crate) size: [f32; 2],
    pub(crate) alt: String,
}

pub(super) fn overlays(s: &State, k: &Kit, window: [f32; 2], overlays: &mut Vec<El>) {
    if let Some(view) = &s.viewing_image {
        let picture = el()
            .pixels(view.image.pixels())
            .w(view.size[0])
            .h(view.size[1]);
        overlays.push(
            Preview::new(|s: &mut State| &mut s.image_zoom, view.size, picture)
                .label(if view.alt.is_empty() {
                    "Image preview".into()
                } else {
                    view.alt.clone()
                })
                .on_close(|s: &mut State, _tx| {
                    s.viewing_image = None;
                    s.image_zoom = ImageZoom::new();
                })
                .build(&s.image_zoom, k, window, false),
        );
    }
    if let Some(source) = &s.viewing_diagram {
        overlays.push(diagram_overlay(s, k, source, window));
    }
}

fn diagram_overlay(s: &State, k: &Kit, source: &str, window: [f32; 2]) -> El {
    let t = tok::theme(s.dark);
    let style = if s.preview_style.selected() == Style::GitHub {
        preview_style::GitHub::new(s.dark).markdown(k)
    } else {
        preview_style::nomder(k, s.dark)
    };
    let diagram = rune_kit::mermaid::diagram(
        source,
        &style,
        rune_kit::mermaid::FenceState::new(false, false),
        None,
    )
    .unwrap_or_else(|| {
        text(source.to_owned())
            .font(rune::TextStyle::new(12., 400.).mono())
            .color(t.text)
    });
    let pane = [
        (window[0] - 48.).max(240.),
        (window[1] - 120.).max(180.),
    ];
    let content = s.diagram_size;
    col()
        .key("diagram-preview")
        .absolute(0., 0.)
        .w(window[0])
        .h(window[1])
        .fill(Color::srgb_u8(0, 0, 0).alpha(0.55))
        .child(
            col()
                .w_full()
                .h_full()
                .padding(24.)
                .gap(12.)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(8.)
                        .child(text("Diagram").font(type_::LABEL).color(t.text))
                        .child(el().grow(1.))
                        .child(button("diagram-copy-source", "Copy to clipboard", s.dark, |s, tx| {
                            if let Some(source) = s.viewing_diagram.clone() {
                                tx.copy(source);
                            }
                        }))
                        .child(button("diagram-close", "Close", s.dark, |s, _| {
                            s.viewing_diagram = None;
                            s.diagram_zoom = ZoomPan::new();
                        })),
                )
                .child(if content[0] < 2. || content[1] < 2. {
                    diagram
                        .key("diagram-zoom-content")
                        .on_layout_tx(|s: &mut State, rect, tx: &mut Tx| {
                            s.diagram_size = [rect[2].max(1.), rect[3].max(1.)];
                            tx.live_only();
                        })
                } else {
                    Canvas::new(
                        |s: &mut State| &mut s.diagram_zoom,
                        content,
                        diagram.key("diagram-zoom-content"),
                    )
                    .key("diagram-zoom")
                    .label("Diagram preview")
                    .grows(true)
                    .build(&s.diagram_zoom, pane)
                }),
        )
}
