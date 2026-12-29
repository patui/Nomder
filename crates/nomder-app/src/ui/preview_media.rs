//! Image lightbox and Mermaid enlarge overlays. Pixels come from the existing preview cache.
use super::{preview, preview_style};
use crate::workspace::{
    State,
    modal::{ModalCloseReason, ModalKind},
};
use nomder_core::{images::markdown_images, preview_style::Style};
use rune::{
    Color, Cursor, El, Image, Key, KeyEvent, Tx, TxHandler, col, el, row, text,
    tok::{self, type_},
};
use rune_kit::{
    Button, ButtonVariant, Canvas, ControlSize, IconButton, IconButtonVariant, ImageZoom, Kit,
    Preview, WheelMode, ZoomPan, glyphs,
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
    s.modal_note_open(ModalKind::ImageViewer, 0, "image-preview");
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
            .color(super::theme::tok_for(s).text)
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
                s.modal_note_close(ModalKind::ImageViewer, ModalCloseReason::CloseButton, "none");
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
                                .color(super::theme::tok_for(s).text),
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
        diagram_overlay(s, k, source, window, overlays);
    }
}

fn prominent_close_button(s: &State, k: &Kit) -> El {
    let neutral = k.forced.is_none() && super::theme::is_neutral_standard(s.theme.resolved());
    let (bg, hover, press, fg) = if k.forced.is_some() {
        (k.c.surface_raised, k.c.surface_raised, k.c.surface_raised, k.c.text_base)
    } else if neutral && k.dark {
        (
            Color::srgb_u8(244, 244, 245),
            Color::srgb_u8(228, 228, 231),
            Color::srgb_u8(212, 212, 216),
            Color::srgb_u8(24, 24, 27),
        )
    } else if neutral {
        (
            Color::srgb_u8(24, 24, 27),
            Color::srgb_u8(39, 39, 42),
            Color::srgb_u8(9, 9, 11),
            Color::srgb_u8(255, 255, 255),
        )
    } else {
        (
            k.c.bg_inverse,
            k.c.bg_inverse.alpha(0.88),
            k.c.bg_inverse.alpha(0.76),
            k.c.text_inverse,
        )
    };
    let label_style = rune::TextStyle {
        weight: 600.,
        ..k.ty.ui_compact
    };
    let btn = row()
        .key("diagram-close")
        .min_w(88.)
        .min_h(32.)
        .px(14.)
        .py(6.)
        .gap(6.)
        .items_center()
        .justify_center()
        .radius(7.)
        .fill(bg)
        .hover(hover)
        .press(press)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Close diagram")
        .help("Close diagram (Esc)")
        .focusable(true)
        .autofocus()
        .press_on_return()
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.close_diagram_viewer(ModalCloseReason::CloseButton, tx);
        })
        .child(text("×").font(label_style).color(fg))
        .child(text("Close").font(label_style).color(fg));
    k.focus_ring(btn, 2., 1.)
}

fn diagram_overlay(s: &State, k: &Kit, source: &str, window: [f32; 2], overlays: &mut Vec<El>) {
    let t = super::theme::tok_for(s);
    let style = if s.preview_style.selected() == Style::GitHub {
        preview_style::GitHub::for_state(s, k).markdown(k)
    } else {
        preview_style::nomder(k, s.is_dark())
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
    let card_w = (window[0] - 48.).clamp(280., 1160.).min((window[0] - 16.).max(200.));
    let card_h = (window[1] - 48.).clamp(220., 860.).min((window[1] - 16.).max(180.));
    let pane = [(card_w - 40.).max(200.), (card_h - 92.).max(140.)];
    let content = s.diagram_size;
    let (card_bg, card_border, canvas_bg) =
        if k.forced.is_none() && super::theme::is_neutral_standard(s.theme.resolved()) {
            if s.is_dark() {
                (Color::srgb_u8(28, 28, 32), Color::srgb_u8(63, 63, 70), Color::srgb_u8(20, 20, 23))
            } else {
                (Color::srgb_u8(255, 255, 255), Color::srgb_u8(212, 212, 216), Color::srgb_u8(248, 249, 250))
            }
        } else {
            (k.c.surface_raised, k.c.border_base, k.c.bg_base)
        };
    let copy_btn = Button::new("Copy source")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Regular)
        .on_press(|s: &mut State, tx: &mut Tx| {
            if let Some(source) = s.viewing_diagram.clone() {
                tx.copy(source);
            }
        })
        .build(k)
        .key("diagram-copy-source")
        .label("Copy to clipboard");

    let header = row()
        .key("diagram-preview-header")
        .w_full()
        .items_center()
        .gap(10.)
        .child(text("Diagram").font(k.ty.ui_medium).color(k.c.text_base))
        .child(text("Esc to close").font(k.ty.small).color(k.c.text_muted))
        .child(el().grow(1.))
        .child(copy_btn)
        .child(prominent_close_button(s, k));

    let viewport = col()
        .key("diagram-preview-viewport")
        .w_full()
        .grow(1.)
        .min_w(0.)
        .min_h(0.)
        .center()
        .fill(canvas_bg)
        .border(1., k.c.border_muted)
        .radius(8.)
        .clip_rounded(8.)
        .child(if content[0] < 2. || content[1] < 2. {
            diagram
                .key("diagram-zoom-content")
                .on_layout_tx(|s: &mut State, rect, _tx: &mut Tx| {
                    s.diagram_size = [rect[2].max(1.), rect[3].max(1.)];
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
        });

    let mut card = col()
        .key("diagram-preview")
        .w(card_w)
        .h(card_h)
        .padding(16.)
        .gap(12.)
        .radius(12.)
        .fill(card_bg)
        .border(1., card_border)
        .role("dialog")
        .label("Diagram viewer")
        .modal_tx(true, |s: &mut State, tx: &mut Tx| {
            s.close_diagram_viewer(ModalCloseReason::Backdrop, tx);
        })
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                s.close_diagram_viewer(ModalCloseReason::Escape, tx);
                true
            } else {
                false
            }
        })
        .child(header)
        .child(viewport);
    if let Some(ret) = s.diagram_focus_return() {
        card = card.focus_return(ret.to_owned());
    }

    overlays.push(
        el()
            .key("diagram-preview-scrim")
            .absolute(0., 0.)
            .w(window[0])
            .h(window[1])
            .fill(Color::srgb_u8(0, 0, 0).alpha(0.62))
            .a11y_hidden(),
    );
    overlays.push(
        col()
            .key("diagram-preview-layer")
            .absolute(0., 0.)
            .w(window[0])
            .h(window[1])
            .center()
            .child(card),
    );
}
