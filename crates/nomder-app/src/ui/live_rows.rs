//! Candidate native row-chrome adapter. Geometry only; source mutation is owned
//! by State::apply_live_task. Keep one editable TextEdit and one scroll body.
use crate::workspace::{Document, State, live_edit::InputTarget};
use nomder_core::live_edit::{LineKind, StructuralLine};
use rune::{
    Color, El, HighlightLayoutBatch, LineFill, LineLayout, NodeId, ScrollSpec, TextHighlight,
    TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Checkbox, Kit};
use std::hash::{Hash, Hasher};

const PAD: f32 = 18.;
const GAP: f32 = 7.;
use nomder_core::live_edit::MAX_STRUCTURAL_ROWS as MAX_ROWS;
const EPS: f32 = 1. / 256.;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Ticket {
    doc: u64,
    source_model: u64,
    source_rev: u64,
    field_model: u64,
    field_rev: u64,
    input_epoch: u64,
    geometry_epoch: u64,
    width: u32,
    scale: u32,
    font_epoch: u64,
    font: String,
    preview_percent: u16,
    size: u32,
    dark: bool,
}
impl Ticket {
    fn read(s: &State, target: InputTarget, size: f32) -> Option<Self> {
        let d = s.active_doc().filter(|d| target.matches(d))?;
        let l = d.live.as_ref()?;
        if !l.current(d.editor())
            || l.field.is_composing()
            || l.pending.is_some()
            || l.field.text != l.view.visible
        {
            return None;
        }
        let r = &l.rows;
        let prefs = s.appearance.current();
        if !r.width.is_finite()
            || r.width <= 2. * PAD
            || !r.scale.is_finite()
            || r.scale <= 0.
            || !size.is_finite()
            || size <= 0.
        {
            return None;
        }
        Some(Self {
            doc: d.id,
            source_model: d.editor().model_id(),
            source_rev: d.editor().content_revision(),
            field_model: l.field.model_id(),
            field_rev: l.field.content_revision(),
            input_epoch: target.epoch(),
            geometry_epoch: r.epoch,
            width: r.width.to_bits(),
            scale: r.scale.to_bits(),
            font_epoch: rune::text::font_epoch(),
            font: prefs.preview_family.clone(),
            preview_percent: prefs.preview_percent,
            size: size.to_bits(),
            dark: s.dark,
        })
    }

    fn digest(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn key(&self, index: usize) -> String {
        // Key only identifies a geometry read. Actual permission requires full
        // ticket equality, active InputTarget, and canonical source validation.
        format!(
            "live-row-anchor-{}-{}-{}-{}",
            self.doc,
            self.field_model,
            self.digest(),
            index
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Placed {
    owner: NodeId,
    anchor: [f32; 4],
}
#[derive(Clone)]
struct Ready {
    target: InputTarget,
    ticket: Ticket,
    rows: Vec<Placed>,
}

#[derive(Default)]
pub(crate) struct RowState {
    width: f32,
    scale: f32,
    epoch: u64,
    serial: u64,
    ready: Option<Ready>,
    failed: Option<Ticket>,
    activation: Option<u64>,
}

impl RowState {
    fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.ready = None;
        self.failed = None;
        self.activation = None;
    }
}
fn viewport_key(doc: u64, field_model: u64) -> String {
    format!("live-rows-scroll-{doc}-{field_model}")
}

fn active_rows_mut(s: &mut State, target: InputTarget) -> Option<&mut RowState> {
    let d = s.active_doc_mut().filter(|d| target.matches(d))?;
    Some(&mut d.live.as_mut()?.rows)
}

fn active(s: &State, target: InputTarget) -> Option<&Document> {
    s.active_doc().filter(|d| target.matches(d))
}

fn slot_width(line: &StructuralLine, size: f32) -> f32 {
    match &line.kind {
        LineKind::Numbered { spelling } => (size * (spelling.chars().count() as f32 + 1.)).max(24.),
        LineKind::Task { .. } | LineKind::Bullet => (size * 1.5).max(24.),
        _ => 0.,
    }
}

fn indent(line: &StructuralLine, size: f32) -> f32 {
    let nesting = line.level as f32 * (size * 1.35).max(16.);
    match &line.kind {
        LineKind::Quote => PAD + nesting + 13.,
        LineKind::Rule => PAD,
        _ => PAD + nesting + slot_width(line, size) + GAP,
    }
}

fn eligible(lines: &[StructuralLine], visible: &str, size: f32, width: f32) -> bool {
    if lines.len() > MAX_ROWS {
        return false;
    }
    let mut starts = vec![0];
    starts.extend(visible.match_indices('\n').map(|(i, _)| i + 1));
    let count = starts.len();
    lines.windows(2).all(|w| w[0].row < w[1].row)
        && lines.iter().all(|l| {
            l.row < count
                && l.body_start <= l.body_end
                && l.body_start >= starts[l.row]
                && l.body_end <= starts.get(l.row + 1).copied().unwrap_or(visible.len())
                && visible.is_char_boundary(l.body_start)
                && visible.is_char_boundary(l.body_end)
                && indent(l, size).is_finite()
                && (width <= 0. || indent(l, size) + PAD + size < width)
        })
}

mod activation;
mod geometry;
mod render;
pub(crate) use render::chrome;
