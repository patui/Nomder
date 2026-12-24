//! Image lightbox and Mermaid enlarge overlays. Pixels come from the existing preview cache.
use super::{controls::button, preview, preview_style};
use crate::workspace::State;
use nomder_core::{images::markdown_images, preview_style::Style};
use rune::{
    Color, El, Image, Key, KeyEvent, Tx, TxHandler, col, el, row, text,
    tok::{self, type_},
};
use rune_kit::{
    Canvas, ControlSize, IconButton, IconButtonVariant, ImageZoom, Kit, Preview, WheelMode, ZoomPan,
    glyphs,
};

#[derive(Clone)]
pub(crate) struct GalleryImage {
    pub(crate) src: String,
    pub(crate) alt: String,
}

#[derive(Clone)]
pub(crate) struct ImageView {
    pub(crate) image: Option<Image>,
    pub(crate) size: [f32; 2],
    pub(crate) alt: String,
    pub(crate) src: String,
    pub(crate) items: Vec<GalleryImage>,
    pub(crate) index: usize,
}

pub(crate) fn open(s: &mut State, image: Image, size: [f32; 2], alt: String, src: String) {
    s.viewing_diagram = None;
    s.image_zoom = ImageZoom::new();
    s.image_zoom.set_wheel_mode(WheelMode::Zoom);
    let items = gallery_items(s);
    let index = items
        .iter()
        .position(|item| item.src == src && item.alt == alt)
        .or_else(|| items.iter().position(|item| item.src == src))
        .unwrap_or(0);
    let items = if items.is_empty() {
        vec![GalleryImage {
            src: src.clone(),
            alt: alt.clone(),
        }]
    } else {
        items
    };
    s.viewing_image = Some(ImageView {
        image: Some(image),
        size,
        alt,
        src,
        items,
        index,
    });
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(view) = s.viewing_image.as_ref() else {
        return false;
    };
    if view.image.as_ref().is_some_and(Image::is_ready) {
        if let Some(size) = view.image.as_ref().and_then(Image::size) {
            let next = [size[0] as f32, size[1] as f32];
            if view.size != next {
                if let Some(view) = s.viewing_image.as_mut() {
                    view.size = next;
                }
                return true;
            }
        }
        return false;
    }
    if view.image.as_ref().is_some_and(|image| image.error().is_some()) {
        return false;
    }
    let src = view.src.clone();
    let missing = view.image.is_none();
    if missing && let Some(image) = preview::decode_image(s, &src)
        && let Some(view) = s.viewing_image.as_mut()
    {
        view.image = Some(image);
    }
    tx.wake_after(std::time::Duration::from_millis(32));
    true
}

fn gallery_items(s: &State) -> Vec<GalleryImage> {
    let Some(d) = s.active_doc() else {
        return Vec::new();
    };
    if d.literal_page() {
        return Vec::new();
    }
    markdown_images(d.preview_source())
        .into_iter()
        .filter(|image| preview::image_loadable(s, &image.src))
        .map(|image| GalleryImage {
            src: image.src,
            alt: image.alt,
        })
        .collect()
}

fn show_index(s: &mut State, index: usize) {
    let Some(view) = s.viewing_image.as_ref() else {
        return;
    };
    if view.items.is_empty() {
        return;
    }
    let index = index % view.items.len();
    if index == view.index
        && view
            .image
            .as_ref()
            .is_some_and(|image| image.is_ready() || image.error().is_some())
    {
        return;
    }
    let item = view.items[index].clone();
    s.image_zoom.reset();
    let image = preview::decode_image(s, &item.src);
    let size = image
        .as_ref()
        .and_then(Image::size)
        .map(|[w, h]| [w as f32, h as f32])
        .unwrap_or([1., 1.]);
    if let Some(view) = s.viewing_image.as_mut() {
        view.index = index;
        view.src = item.src;
        view.alt = item.alt;
        view.image = image;
        view.size = size;
    }
}

fn step(s: &mut State, delta: isize) {
    let Some(view) = s.viewing_image.as_ref() else {
        return;
    };
    let len = view.items.len();
    if len < 2 {
        return;
    }
    let next = (view.index as isize + delta).rem_euclid(len as isize) as usize;
    show_index(s, next);
}

fn nav_button(k: &Kit, key: &str, label: &str, icon: &'static rune::Icon, delta: isize) -> El {
    IconButton::new(icon)
        .on_press(TxHandler::new(move |s: &mut State, _tx| {
            step(s, delta);
        }))
        .variant(IconButtonVariant::Ghost)
        .press_on_return(true)
        .label(label)
        .help(label)
        .control_size(ControlSize::Small)
        .build(k)
        .key(key)
}

pub(super) fn overlays(s: &State, k: &Kit, window: [f32; 2], overlays: &mut Vec<El>) {
    crate::animated_images::sync_viewer_open(s.viewing_image.is_some());
    if let Some(view) = &s.viewing_image {
        let ready = view.image.as_ref().is_some_and(Image::is_ready);
        let picture = if ready {
            let image = view.image.as_ref().expect("ready gallery image");
            el()
                .key(format!("image-preview-picture-{}", view.index))
                .pixels(image.pixels())
                .w(view.size[0])
                .h(view.size[1])
        } else {
            text(if view.alt.is_empty() {
                "Image preview".into()
            } else {
                view.alt.clone()
            })
            .font(type_::LABEL)
            .color(tok::theme(s.dark).text)
        };
        let mut preview = Preview::new(|s: &mut State| &mut s.image_zoom, view.size, picture)
            .label(if view.alt.is_empty() {
                "Image preview".into()
            } else {
                view.alt.clone()
            })
            .wheel_mode(WheelMode::Zoom)
            .on_close(|s: &mut State, _tx| {
                s.viewing_image = None;
                s.image_zoom = ImageZoom::new();
            })
            .on_key(|s: &mut State, ev: &KeyEvent, _tx| match ev.key {
                Key::Left => {
                    step(s, -1);
                    true
                }
                Key::Right => {
                    step(s, 1);
                    true
                }
                _ => false,
            });
        if view.items.len() > 1 {
            preview = preview
                .leading(
                    row()
                        .items_center()
                        .gap(8.)
                        .child(nav_button(
                            k,
                            "image-gallery-prev",
                            "Previous image",
                            &glyphs::CHEVRON_LEFT,
                            -1,
                        ))
                        .child(
                            text(format!("{} / {}", view.index + 1, view.items.len()))
                                .font(type_::LABEL)
                                .color(tok::theme(s.dark).text),
                        )
                        .key("image-gallery-count"),
                )
                .trailing(nav_button(
                    k,
                    "image-gallery-next",
                    "Next image",
                    &glyphs::CHEVRON_RIGHT,
                    1,
                ));
        }
        // Rune's preview root and backdrop are unfilled. A translucent dark scrim dims the
        // Markdown preview underneath in both themes while keeping it faintly visible. Preview
        // animations are paused while the viewer is open, so the visible preview cannot flicker.
        overlays.push(
            el()
                .key("image-viewer-backdrop")
                .absolute(0., 0.)
                .w(window[0])
                .h(window[1])
                .fill(Color::srgb_u8(0, 0, 0).alpha(0.70))
                .child(preview.build(&s.image_zoom, k, window, false)),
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
