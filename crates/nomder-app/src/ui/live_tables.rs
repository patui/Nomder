//! Bounded in-flow native grid for parser-certified table objects. The
//! existing outer input owns normal text; exactly one temporary cell input
//! is mounted inside the actual cell's native geometry.
use crate::workspace::{
    State,
    live_edit::{CellHitTarget, CellTarget, InputTarget, cell_key, cell_text_key, input_key},
};
use nomder_core::{
    live_edit::{CellAddress, TableObject},
    table_edit::{Alignment, Row},
};
use rune::{
    Align, Autocapitalize, Cursor, El, TextStyle, TextSubstitutions, col, row, text, text_input,
};
use rune_kit::{Kit, Markdown, MarkdownStyle};

#[cfg(feature = "table-structure-edit")]
mod actions;
#[cfg(feature = "table-structure-edit")]
pub(super) use actions::{
    confirm as actions_confirm, context as actions_context, trigger as actions_trigger,
};

fn alignment(a: Alignment) -> Align {
    match a {
        Alignment::Default | Alignment::Left => Align::Start,
        Alignment::Center => Align::Center,
        Alignment::Right => Align::End,
    }
}
fn source_fallback(
    s: &State,
    k: &Kit,
    t: &TableObject,
    raw: &str,
    base: TextStyle,
    stale: bool,
) -> El {
    if let Some(doc)=s.active_doc(){
        crate::workspace::live_edit::table_diag::geometry_once(doc.editor().model_id(),doc.editor().content_revision(),t.source.start,stale);
    }
    // Fail visible, not invisible: exact original table spelling and the
    // explicit Source route when native plan geometry cannot be certified.
    col()
        .key(format!("live-table-fallback-{}", t.source.start))
        .w_full()
        .gap(4.)
        .child(
            text(if stale {
                "Table source changed — original Markdown (read-only)"
            } else {
                "Table layout unavailable — original Markdown"
            })
            .font(k.ty.small)
            .color(k.c.text_muted),
        )
        .child(
            text(raw.to_owned())
                .font(base.family(rune::tok::Family::Mono))
                .color(k.c.text_base)
                .wrap_anywhere(),
        )
        .child(super::controls::button(
            format!("live-table-source-{}", t.source.start),
            "Open in Source",
            s.is_dark(),
            |s, tx| s.open_in_source(tx),
        ))
}
fn grid(s: &State, k: &Kit, target: InputTarget, t: &TableObject, base: TextStyle) -> El {
    let d = s.active_doc().expect("bound table grid");
    let l = d.live.as_ref().expect("bound table grid");
    // The watcher can install a new canonical source before the next
    // projection, or retain an old pending recovery view above the Live
    // size limit. Never read its old table offsets against the new source.
    if !l.current(d.editor()) {
        return source_fallback(s, k, t, t.source_snapshot(), base, true);
    }
    let Some(source) = d.editor().text.get(t.source.clone()) else {
        return source_fallback(s, k, t, t.source_snapshot(), base, true);
    };
    if source != t.source_snapshot() {
        return source_fallback(s, k, t, t.source_snapshot(), base, true);
    }
    let available = l.rows.content_width();
    let mut style = MarkdownStyle::neutral(s.is_dark())
        .table_font(base)
        .table_cell_padding(8., 5.)
        // Content-sized columns, like Preview: a small table stays narrow (#264).
        .table_full_width(false)
        .table_header_weight(600.)
        .table_wrap_long_text(true)
        .table_min_column(26.);
    if let Some(w) = available {
        style = style.text_width(w);
    }
    let Some(plan) = Markdown::new(source)
        .dialect(super::preview::dialect())
        .scroll_wide(true)
        .table_plan(0, &style)
    else {
        return source_fallback(s, k, t, source, base, false);
    };
    let mut widths = plan.column_widths().to_vec();
    // #264: content-sized columns are planned from the committed source, which
    // does not include an in-progress IME composition. Keep the column being
    // edited wide enough for its draft (including preedit) so composing or
    // typing in a narrow cell does not wrap into a very tall column.
    if let Some(c) = l
        .cell
        .as_ref()
        .filter(|c| c.lens.address.table_start == t.source.start)
        && let Some(width) = widths.get_mut(c.lens.address.column)
    {
        let mut draft = c.field.text.clone();
        if let Some((preedit, _)) = c.field.preedit()
            && !preedit.is_empty()
        {
            let at = c
                .field
                .preedit_target()
                .map_or(draft.len(), |(start, _)| start);
            if let Some(at) = (at <= draft.len())
                .then_some(at)
                .filter(|at| draft.is_char_boundary(*at))
            {
                draft.insert_str(at, preedit);
            } else {
                draft.push_str(preedit);
            }
        }
        let size = base.size;
        let longest = draft
            .lines()
            .map(|line| {
                line.chars()
                    .map(|ch| if ch.is_ascii() { 0.62 } else { 1.0 })
                    .sum::<f32>()
                    * size
            })
            .fold(0., f32::max);
        let wanted = longest + 16. + 1.;
        let cap = available.unwrap_or(wanted);
        if wanted.is_finite() && wanted > *width {
            *width = wanted.min(cap.max(*width));
        }
    }
    let total: f32 = widths.iter().sum();
    if widths.len() != t.raw.alignment.len()
        || widths.iter().any(|x| !x.is_finite() || *x <= 0.)
        || !total.is_finite()
        || total <= 0.
    {
        return source_fallback(s, k, t, source, base, false);
    }
    let cells = t.raw.alignment.len();
    // Every physical column shares one presented width and hit boundary.
    // Independent frame springs on reused cell keys can overlap neighboring
    // cells after insert/delete/move or Undo, while they still accept input.
    // Snap this grid subtree together, not the surrounding application.
    let mut table = col()
        .instant_changes()
        .key(format!("live-table-{}", t.source.start))
        .w_full()
        .role("table")
        .row_count(t.raw.rows.len() + 1)
        .column_count(cells)
        .border(0.5, k.c.border_base);
    let known = available.is_some();
    let overflow = available.is_some_and(|w| total > w + 1.);
    if overflow {
        table = table.w(total);
    } else if known {
        // #264: the grid hugs its content-sized columns; the rows and header
        // fill stretch with it, so a small table no longer spans the pane.
        table = table.w(total).self_start();
    }
    for (ordinal, (r, physical)) in t.rows().enumerate() {
        let header = r == Row::Header;
        let mut band = row()
            .key(format!("live-table-row-{}-{}", t.source.start, ordinal))
            .role("row")
            .row_index(ordinal + 1)
            .w_full()
            .items_stretch();
        if header {
            band = band.fill(k.c.layer_01);
        }
        for (column, _cell) in physical.cells.iter().enumerate() {
            let a = CellAddress {
                table_start: t.source.start,
                row: r,
                column,
            };
            let Some(value) = t.cell_visible(r,column) else {
                return source_fallback(s,k,t,source,base,false);
            };
            let Some(runs)=t.cell_runs(r,column) else {
                return source_fallback(s,k,t,source,base,false);
            };
            let mark = if header {
                TextStyle {
                    weight: 600.,
                    ..base
                }
            } else {
                base
            };
            let align = alignment(t.raw.alignment[column]);
            // #253: a cell is a text-editing surface whether or not it currently
            // mounts the inline editor, so inactive cells show the same I-beam as
            // the active cell instead of flipping to a pointing hand. While Live
            // Edit is guarded or the disk copy changed, editing is blocked and the
            // cell shows the plain arrow rather than implying editability.
            let cell_editable = !l.guarded_for_ui() && !d.disk_changed;
            let cell_cursor = if cell_editable {
                Cursor::Text
            } else {
                Cursor::Default
            };
            let mut box_ = col()
                .key(cell_key(a))
                .role(if header { "columnheader" } else { "cell" })
                .column_index(column + 1)
                .min_w(0.)
                .min_h(base.line_px() + 10.)
                .px(8.)
                .py(5.)
                .border(0.5, k.c.border_base);
            if known {
                box_ = box_.w(widths[column]);
            } else {
                box_ = box_.w_frac(widths[column] / total).shrink();
            }
            let label = format!(
                "Table row {}, column {}: {}",
                ordinal + 1,
                column + 1,
                value
            );
            if let Some(c) = l.cell.as_ref().filter(|c| c.lens.address == a) {
                let ct = CellTarget::bind(d).expect("bound active table cell");
                let (spans,decorations)=super::live_edit::inline_paint(k,mark.size,c.lens.runs());
                let editor = text_input(&c.field, mark)
                    .key(input_key(a))
                    .label(format!(
                        "{} table row {}, column {}",
                        if c.lens.is_verbatim() {"Read-only Markdown selection in"} else {"Edit"},
                        ordinal + 1,
                        column + 1
                    ))
                    .w_full()
                    .min_w(0.)
                    .min_h(base.line_px())
                    .align(align)
                    .color(k.c.text_base)
                    .spans(spans)
                    .text_decorations(decorations)
                    .caret(k.c.text_base, k.selection())
                    .wrap_anywhere()
                    .text_substitutions(TextSubstitutions::NONE)
                    .autocapitalize(Autocapitalize::None)
                    .autocorrect(false)
                    .multi_caret_click(rune::MultiCaretClick::Off)
                    .without_field_menu()
                    .read_only(
                        c.lens.is_verbatim() || l.pending_cell.is_some() || (d.disk_changed && !c.field.is_composing()),
                    )
                    .on_edit_opt(move |s: &mut State| s.live_cell_input(ct))
                    .on_input_selection(move |s: &mut State, _| s.live_cell_selection(ct))
                    .on_input_change(move |s: &mut State, tx| s.live_cell_changed(ct, tx))
                    .on_input_copy(move |s: &mut State, cut, tx| s.live_cell_copy(ct, cut, tx))
                    .on_input_paste(move |s: &mut State, c, tx| s.live_cell_paste(ct, c, tx))
                    .on_input_key(move |s: &mut State, e, tx| s.live_cell_key(ct, e, tx));
                #[cfg(feature = "table-structure-edit")]
                let editor = if let Some(hit) = CellHitTarget::bind(d, target, a) {
                    editor.on_secondary_press(move |s: &mut State, p, tx| {
                        s.open_live_table_actions(
                            hit,
                            crate::workspace::live_edit::TableActionAnchor::Pointer(p),
                            tx,
                        )
                    })
                } else {
                    editor
                };
                // The mounted editor defaults to the I-beam; blocked states
                // (guarded / disk conflict make it read-only) use the arrow.
                box_ = box_
                    .label(label)
                    .cursor(cell_cursor)
                    .border(1., k.c.border_strong)
                    .child(if cell_editable {
                        editor
                    } else {
                        editor.cursor(Cursor::Default)
                    });
            } else {
                let Some(hit) = CellHitTarget::bind(d, target, a) else {
                    return source_fallback(s, k, t, t.source_snapshot(), base, true);
                };
                let (spans,decorations)=super::live_edit::inline_paint(k,mark.size,runs);
                box_ = box_
                    .label(label)
                    .cursor(cell_cursor)
                    .focusable(cell_editable)
                    .hover(k.c.layer_01)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.activate_live_cell_press(hit, tx)
                    })
                    .on_key(move |s: &mut State, e, tx| {
                        if matches!(e.key, rune::Key::Enter)
                            || matches!(&e.key,rune::Key::Text(x) if x==" ")
                        {
                            s.activate_live_cell_hit(hit, tx);
                            true
                        } else {
                            false
                        }
                    })
                    .child(
                        text(value.to_owned())
                            .key(cell_text_key(a))
                            .w_full()
                            .font(mark)
                            .color(k.c.text_base)
                            .spans(spans)
                            .text_decorations(decorations)
                            .align(align)
                            .wrap_anywhere(),
                    );
                #[cfg(feature = "table-structure-edit")]
                {
                    box_ = box_.on_secondary_press(move |s: &mut State, p, tx| {
                        s.open_live_table_actions(
                            hit,
                            crate::workspace::live_edit::TableActionAnchor::Pointer(p),
                            tx,
                        )
                    });
                }
            }
            band = band.child(box_);
        }
        table = table.child(band);
    }
    if overflow {
        row().w_full().min_w(0.).scroll_x().child(table)
    } else if known {
        // A line widget stretches its child across the line, so keep the
        // content-sized grid inside a full-width row (#264).
        row().w_full().min_w(0.).child(table)
    } else {
        table
    }
}

pub(super) fn attach(
    s: &State,
    k: &Kit,
    target: InputTarget,
    base: TextStyle,
    mut field: El,
) -> El {
    let Some(l) = s.active_doc().and_then(|d| d.live.as_ref()) else {
        return field;
    };
    for t in &l.view.tables {
        field = field.line_widget_auto(t.anchor, grid(s, k, target, t, base));
    }
    field
}
