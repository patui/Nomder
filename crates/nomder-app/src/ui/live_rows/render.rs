//! Decorative native elements never become editor, clipboard, or persistence bytes.
use super::activation::try_task;
use super::geometry::{on_layout, on_live_scroll, queue_landmark_read, queue_read, queue_target_scroll_read};
use super::*;

/// Adds layout-only structural row chrome around the already-configured lone native display input.
/// The caller keeps all input, selection, IME, copy and source transaction callbacks.
pub(crate) fn chrome(s: &State, k: &Kit, target: InputTarget, size: f32, field: El) -> El {
    let Some(d) = active(s, target) else {
        return field;
    };
    let Some(l) = d.live.as_ref() else {
        return field;
    };
    let lines = &l.view.lines;
    let ticket = Ticket::read(s, target, size);
    let valid_structure = validate_structural_lines(lines, &l.view.visible);
    let fitted = structural_indents(&l.view, size)
        .filter(|_| valid_structure)
        .map(|ideal| fit_indents(lines, &ideal, size, l.rows.width));
    let can_layout = fitted.is_some();
    // The body remains the coordinate origin for certified pinned controls.
    // A padded field wrapper supplies the document margins, including the
    // native quote rail; per-row layout supplies *only* structural indentation.
    let n = l.view.visible.bytes().filter(|&b| b == b'\n').count() + 1;
    let mut layouts = vec![
        LineLayout {
            first_line_x: 0.,
            wrap_x: 0.,
            nowrap: false
        };
        n
    ];
    if let Some(fitted) = fitted.as_ref() {
        for (line, &origin) in lines.iter().zip(&fitted.origins) {
            let x = (origin - PAD).max(0.);
            layouts[line.display_row] = LineLayout {
                first_line_x: x,
                wrap_x: x,
                nowrap: false,
            };
        }
    }
    // A fenced body's display rows may differ from all subsequent physical
    // source rows. Native layout only ever indexes display rows.
    for code in &l.view.code_blocks {
        for i in code.display_rows.clone() {
            if let Some(r) = layouts.get_mut(i) {
                *r = LineLayout {
                    first_line_x: 12.,
                    wrap_x: 12.,
                    nowrap: false,
                };
            }
        }
    }
    let mut marks = match (ticket.as_ref(), fitted.as_ref()) {
        (Some(t), Some(fitted)) => lines
            .iter()
            .enumerate()
            .filter(|(i, _)| fitted.marker_fits.get(*i).copied().unwrap_or(false))
            .map(|(i, line)| {
                TextHighlight::caret(line.body_start, Color::TRANSPARENT)
                    .caret_width(1.)
                    .downstream()
                    .key(t.key(i))
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    // Native full-visual-line rail. Quoted text is independently indented by
    // LineLayout; contiguous physical quote spans are combined, no fake glyphs.
    let mut quote_fills = Vec::<std::ops::Range<usize>>::new();
    if can_layout {
        for line in lines
            .iter()
            .filter(|line| matches!(line.kind, LineKind::Quote))
        {
            if line.body_end <= line.body_start {
                continue;
            }
            if let Some(last) = quote_fills.last_mut() {
                let gap = l.view.visible.get(last.end..line.body_start).unwrap_or("");
                if matches!(gap, "\n" | "\r\n") {
                    last.end = line.body_end;
                    continue;
                }
            }
            quote_fills.push(line.body_start..line.body_end);
        }
    }
    let mut fills = quote_fills
        .into_iter()
        .map(|r| LineFill::new(r.start, r.end).left_bar(2., k.c.text_muted.alpha(0.7)))
        .collect::<Vec<_>>();
    // Same native field line fill as other decorations; no rich buffer or
    // independent scroll/caret. Use the closing-line separator for *paint*
    // only, so a final intentional empty row still has a visual surface.
    let code_bg = if s.dark {
        crate::ui::theme::rgb(37, 40, 46)
    } else {
        crate::ui::theme::rgb(243, 245, 247)
    };
    for code in &l.view.code_blocks {
        let end = code.visible.end;
        let rest = &l.view.visible[end..];
        let paint_end = end
            + if rest.starts_with("\r\n") {
                2
            } else if rest.starts_with('\n') {
                1
            } else {
                0
            };
        fills.push(
            LineFill::new(code.visible.start, paint_end)
                .bg(code_bg)
                .radius(5.),
        );
        if code.visible.is_empty()
            || (rest.is_empty() && l.view.visible[code.visible.clone()].ends_with('\n'))
        {
            // Empty EOF has no intersection for LineFill. A native caret
            // decoration marks that exact real body row, without owning input.
            marks.push(
                TextHighlight::caret(code.visible.end, k.c.text_muted.alpha(0.55))
                    .caret_width(3.)
                    .downstream()
                    .key(format!("live-empty-code-{}", code.source_row)),
            );
        }
    }
    let mut lm_probe: Option<(u64, Vec<(usize, String)>)> = None;
    let mut scroll_probe: Option<(bool, u64, f32, String)> = None;
    if l.field.text == l.view.visible && l.pending.is_none() && l.rows.width > 0. {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        d.id.hash(&mut h);
        l.field.model_id().hash(&mut h);
        d.editor().content_revision().hash(&mut h);
        l.rows.width.to_bits().hash(&mut h);
        l.rows.scale.to_bits().hash(&mut h);
        rune::text::font_epoch().hash(&mut h);
        s.appearance.current().preview_percent.hash(&mut h);
        d.outline.len().hash(&mut h);
        d.blocks.len().hash(&mut h);
        let lm_key = h.finish();
        if d.view_anchor.live_landmarks.key != lm_key {
            let sampled = crate::workspace::view_anchor::sample_live_landmarks(
                &d.outline,
                &d.blocks,
                d.editor().text.len(),
                96,
            );
            let mut pairs = Vec::with_capacity(sampled.len());
            for (i, source_byte) in sampled.into_iter().enumerate() {
                let vis = l.view.to_display(source_byte);
                if vis <= l.field.text.len() && l.field.text.is_char_boundary(vis) {
                    let key = format!("live-lm-{}-{}-{:x}-{i}", d.id, l.field.model_id(), lm_key);
                    marks.push(
                        TextHighlight::caret(vis, Color::TRANSPARENT)
                            .caret_width(1.)
                            .downstream()
                            .key(key.clone()),
                    );
                    pairs.push((source_byte, key));
                }
            }
            if !pairs.is_empty() {
                lm_probe = Some((lm_key, pairs));
            }
        }
        let target_req = if let Some(jump) = d.view_anchor.live_jump.as_ref().filter(|j| j.applied_y.is_none()) {
            Some((true, jump.serial, jump.source_byte, 0.0f32))
        } else if let Some(p) = d.view_anchor.pending.as_ref().filter(|p| p.need_live && p.live_applied_y.is_none()) {
            Some((false, p.live_serial, p.anchor.source_byte, p.anchor.local_offset))
        } else {
            None
        };
        if let Some((is_jump, serial, source_byte, local_offset)) = target_req {
            let vis = l.view.to_display(source_byte);
            if vis <= l.field.text.len() && l.field.text.is_char_boundary(vis) {
                let key = format!("live-scroll-target-{}-{}-{}", d.id, l.field.model_id(), serial);
                marks.push(
                    TextHighlight::caret(vis, Color::TRANSPARENT)
                        .caret_width(1.)
                        .downstream()
                        .key(key.clone()),
                );
                scroll_probe = Some((is_jump, serial, local_offset, key));
            }
        }
    }
    let field = field
        .w_full()
        .line_layouts(layouts)
        .text_highlights(marks)
        .line_fills(fills);
    let mut body = col()
        .key(format!("live-{}-{}", d.id, l.field.model_id()))
        .w_full()
        .child(col().w_full().px(PAD).py(12.).child(field));
    if let Some((lm_key, pairs)) = lm_probe {
        body = body.child(
            el().key(format!("live-lm-probe-{}-{}-{:x}", d.id, l.field.model_id(), lm_key))
                .size(0., 0.)
                .on_mount(move |s: &mut State, tx| {
                    queue_landmark_read(s, target, lm_key, pairs.clone(), tx);
                }),
        );
    }
    if let Some((is_jump, serial, local_offset, key)) = scroll_probe {
        body = body.child(
            el().key(format!("live-scroll-probe-{}-{}-{}", d.id, l.field.model_id(), serial))
                .size(0., 0.)
                .on_mount(move |s: &mut State, tx| {
                    queue_target_scroll_read(s, target, is_jump, serial, local_offset, key.clone(), tx);
                }),
        );
    }
    if let Some(t) = ticket.as_ref().filter(|_| can_layout && !lines.is_empty()) {
        let captured = t.clone();
        body = body.child(
            el().key(format!("live-row-layout-probe-{:x}", t.digest()))
                .size(0., 0.)
                .on_mount(move |s: &mut State, tx| {
                    queue_read(s, target, size, captured.clone(), tx);
                }),
        );
    }
    let certified = ticket.as_ref().filter(|_| can_layout).and_then(|t| {
        l.rows
            .ready
            .as_ref()
            .filter(|r| r.ticket == *t && r.target.matches(d) && r.rows.len() == lines.len())
    });
    // Visual continuity: when exact hit-test certification for the current
    // edit/resize frame is still in flight, keep matching markers mounted from
    // the last certified snapshot so edits and resizes never cause a 1-frame
    // disappearance. Interactive edits remain strictly gated on `certified`.
    let retained = if certified.is_none() && can_layout {
        l.rows
            .retained
            .as_ref()
            .filter(|ret| ret.doc == d.id && ret.field_model == l.field.model_id())
    } else {
        None
    };
    if certified.is_some() || retained.is_some() {
        // A task indicator is an interactive selection target, not decorative
        // workspace chrome. The generic weak border nearly vanishes on paper.
        // Keep Kit's accessibility + hit/focus behavior, with document ink.
        let mut task_kit = k.clone();
        let original = k
            .metrics
            .checkbox
            .unwrap_or_else(|| rune_kit::CheckboxColors::kit(k));
        task_kit.metrics.checkbox = Some(rune_kit::CheckboxColors {
            unchecked_border: Some(k.c.text_muted),
            border: k.c.text_muted,
            fill: k.c.text_muted,
            mark: k.c.layer_01,
            ..original
        });
        for (index, line) in lines.iter().enumerate() {
            if !fitted
                .as_ref()
                .is_some_and(|f| f.marker_fits.get(index).copied().unwrap_or(false))
            {
                continue;
            }
            let (placed, is_certified) = if let Some(ready) = certified {
                let Some(p) = ready.rows.get(index).and_then(|p| *p) else {
                    continue;
                };
                (p, true)
            } else if let Some(ret) = retained {
                let Some(mut p) = ret.find(line) else {
                    continue;
                };
                // On a resize frame before new highlights arrive, align x to
                // the synchronously fitted indent origin so clamped markers
                // stay inside the new viewport immediately.
                if let Some(origin) = fitted.as_ref().and_then(|f| f.origins.get(index).copied()) {
                    if (p.anchor[0] - origin).abs() > EPS {
                        p.anchor[0] = origin;
                    }
                }
                (p, false)
            } else {
                continue;
            };
            let a = placed.anchor;
            let cx = a[0] + a[2] * 0.5;
            let cy = a[1] + a[3] * 0.5;
            let slot = slot_width(line, size);
            let x = (cx - slot - GAP).max(0.);
            let h = (size * 1.35).max(20.);
            let top = cy - h * 0.5;
            let marker = match &line.kind {
                LineKind::Task { checked, .. } => {
                    let label: String = l
                        .view
                        .visible
                        .get(line.body_start..line.body_end)
                        .unwrap_or_default()
                        .chars()
                        .take(80)
                        .collect();
                    let label = label.trim();
                    let disabled = d.has_disk_conflict();
                    let certified_ticket = is_certified.then(|| ticket.clone()).flatten();
                    let cb = Checkbox::new(*checked)
                        .label(if label.is_empty() {
                            "Task item".to_owned()
                        } else {
                            format!("Task: {label}")
                        })
                        .hide_label()
                        .on_toggle_tx(move |s, tx| {
                            if let Some(t) = certified_ticket.clone() {
                                try_task(s, target, size, t, index, placed, tx);
                            }
                        })
                        .build(&task_kit)
                        .key(format!("live-task-{}", line.row))
                        .preserve_focus_on_press(true)
                        .disabled(disabled);
                    el().key(format!("live-slot-task-{}", line.row))
                        .pin(Some(x), Some(top), None, None)
                        .size(slot, h)
                        .center()
                        .on_key(move |s: &mut State, ev, tx| {
                            if task_focus_shortcut(ev) {
                                if active(s, target).is_some() {
                                    tx.focus("input", true);
                                }
                                true
                            } else {
                                s.live_key(target, ev, tx)
                            }
                        })
                        .child(cb)
                }
                LineKind::Bullet => el()
                    .key(format!("live-slot-bullet-{}", line.row))
                    .pin(Some(x), Some(top), None, None)
                    .size(slot, h)
                    .center()
                    .child(
                        text("•")
                            .key(format!("live-list-marker-{}", line.row))
                            .font(TextStyle::new(size, 400.))
                            .color(k.c.text_muted)
                            .a11y_hidden(),
                    ),
                LineKind::Numbered { spelling } => el()
                    .key(format!("live-slot-num-{}", line.row))
                    .pin(Some(x), Some(top), None, None)
                    .size(slot, h)
                    .center()
                    .child(
                        text(spelling.clone())
                            .key(format!("live-list-marker-{}", line.row))
                            .font(TextStyle::new(size, 400.))
                            .color(k.c.text_muted)
                            .label(format!("Ordered item {spelling}")),
                    ),
                LineKind::Rule => {
                    let x = cx.max(PAD);
                    el().key(format!("live-rule-{}", line.row))
                        .pin(Some(x), Some(cy - 0.5), None, None)
                        .size((l.rows.width - x - PAD).max(0.), 1.)
                        .fill(k.c.text_muted.alpha(0.6))
                        .role("separator")
                        .label("Horizontal rule")
                }
                LineKind::Quote if line.body_start == line.body_end => el()
                    .key(format!("live-quote-{}", line.row))
                    .pin(Some(PAD), Some(a[1]), None, None)
                    .size(2., a[3])
                    .fill(k.c.text_muted.alpha(0.7))
                    .a11y_hidden(),
                LineKind::Quote => continue,
            };
            body = body.child(marker);
        }
    }
    let mut scroll = col()
        .key(viewport_key(d.id, l.field.model_id()))
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_layout_tx(move |s, rect, tx| on_layout(s, target, rect, tx))
        .on_scroll_offset_state(move |s, pos, tx| on_live_scroll(s, target, pos, tx))
        .child(body);
    // Live Edit carries the same native scrollbar as the other document viewports.
    // The scroll body is sized by its parent, so the wrapper pins it to its edges.
    scroll = crate::ui::scroll_sync::document_scrollbar(s.dark).fill_viewport(scroll);
    col().w_full().grow(1.).min_h(0.).child(scroll)
}
