//! Rendered Preview table borders (#130) and parity with Live Edit (#264).
use crate::{
    app,
    menu_tests::{Fixture, key, settle},
    workspace::{Mode, State},
};
use nomder_core::{
    preview_style::Style,
    theme::{AppearancePreference, ContrastPreference, ThemeId, ThemePreference},
};
use rune::{ElementInfo, Env, Key, Runtime};
use std::path::Path;

const EMPTY: &str = "| | | | |
|---|---|---|---|
| | | | |
| | | | |
";
const ALIGNED: &str = "| Left | Center | Right |
|:---|:---:|---:|
| A | B | C |
| | | |
";
const SINGLE: &str = "| |
|:---:|
| |
| One |
";
const FILLED: &str = "| Name | Type | Description |
|:---|:---:|---:|
| module | STRING | 中文说明文字 |
| brandIds | NUMBER | id |
";

fn open(path: &Path, width: f32, scale: f32) -> Runtime<State> {
    let mut state = State::default();
    state.set_dark(false);
    let mut rt = app::build()
        .with_state(state)
        .headless_runtime((width, 780.), Env::new(false, scale));
    rt.update(|s, _| s.open(&[path.to_path_buf()]));
    settle(&mut rt);
    mode(&mut rt, Mode::Preview);
    rt
}

fn mode(rt: &mut Runtime<State>, mode: Mode) {
    rt.update(|s, tx| {
        s.request_mode(mode, tx);
    });
    settle(rt);
}

fn style(rt: &mut Runtime<State>, github: bool) {
    rt.update(|s, _| {
        s.preview_style
            .choose(if github { Style::GitHub } else { Style::Nomder })
            .unwrap();
    });
    settle(rt);
}

fn under(e: &ElementInfo, parent: &ElementInfo) -> bool {
    e.path
        .strip_prefix(&parent.path)
        .is_some_and(|rest| rest.starts_with('/'))
}

struct Grid {
    table: ElementInfo,
    container: ElementInfo,
    rows: Vec<ElementInfo>,
    cells: Vec<Vec<ElementInfo>>,
}

fn grid(rt: &Runtime<State>, live: bool) -> Grid {
    let nodes: Vec<_> = rt.elements().into_iter().filter(|e| !e.exiting).collect();
    let d = rt.state.active_doc().unwrap();
    let container_key = if live {
        "live-table-0".to_string()
    } else {
        d.key()
    };
    let container = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(container_key.as_str()))
        .unwrap_or_else(|| panic!("missing container {container_key}"))
        .clone();
    let table = if live {
        container.clone()
    } else {
        nodes
            .iter()
            .find(|e| e.role == "table" && under(e, &container))
            .expect("preview table")
            .clone()
    };
    let mut rows: Vec<_> = nodes
        .iter()
        .filter(|e| e.role == "row" && under(e, &table))
        .cloned()
        .collect();
    rows.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    let cells = rows
        .iter()
        .map(|r| {
            let mut cells: Vec<_> = nodes
                .iter()
                .filter(|e| (e.role == "cell" || e.role == "columnheader") && under(e, r))
                .cloned()
                .collect();
            cells.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
            cells
        })
        .collect();
    Grid {
        table,
        container,
        rows,
        cells,
    }
}

struct Picture {
    w: u32,
    h: u32,
    data: Vec<u8>,
    origin: [f32; 2],
    viewport: [f32; 4],
    scale: f32,
}

impl Picture {
    fn capture(rt: &mut Runtime<State>, scale: f32) -> Self {
        let id = rt.state.active_doc().unwrap().id;
        let key = format!("scroll-{id}");
        let viewport = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key.as_str()))
            .expect("preview viewport")
            .rect;
        let pixels = rt
            .capture_subtree_pixels(&key)
            .expect("capture preview pixels");
        let (w, h, data) = pixels.to_rgba().expect("RGBA capture");
        Self {
            w,
            h,
            data,
            origin: [viewport[0], viewport[1]],
            viewport,
            scale,
        }
    }

    fn pixel(&self, x: i32, y: i32) -> Option<[i32; 3]> {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return None;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        Some([
            self.data[i] as i32,
            self.data[i + 1] as i32,
            self.data[i + 2] as i32,
        ])
    }

    fn point(&self, x: f32, y: f32) -> [i32; 2] {
        [
            ((x - self.origin[0]) * self.scale).floor() as i32,
            ((y - self.origin[1]) * self.scale).floor() as i32,
        ]
    }

    /// Search a narrow band around the expected edge. The reference is the
    /// interior of the adjacent cell, so header and body fills are handled.
    fn line(&self, vertical: bool, edge: f32, along: f32, reference: [f32; 2]) -> bool {
        let [rx, ry] = self.point(reference[0], reference[1]);
        let bg = self.pixel(rx, ry).expect("reference inside capture");
        let [cx, cy] = self.point(
            if vertical { edge } else { along },
            if vertical { along } else { edge },
        );
        let radius = (2. * self.scale).ceil() as i32;
        (-radius..=radius).any(|delta| {
            let p = if vertical {
                self.pixel(cx + delta, cy)
            } else {
                self.pixel(cx, cy + delta)
            };
            p.is_some_and(|p| (0..3).map(|i| (p[i] - bg[i]).abs()).sum::<i32>() >= 12)
        })
    }
}

fn check_borders(
    rt: &mut Runtime<State>,
    scale: f32,
    cols: usize,
    label: &str,
    failures: &mut Vec<String>,
) {
    let g = grid(rt, false);
    assert_eq!(g.rows.len(), 3, "{label}: header and two body rows");
    for row in &g.cells {
        assert_eq!(row.len(), cols, "{label}: columns");
    }
    let p = Picture::capture(rt, scale);
    let t = g.table.rect;
    let left = t[0].max(p.viewport[0]);
    let right = (t[0] + t[2]).min(p.viewport[0] + p.viewport[2]);
    let visible = |x: f32| x >= left - 0.5 && x <= right + 0.5;
    // Overflowing tables intentionally fade their interior near a scrollable edge.
    let first = g.cells[0].first().unwrap().rect;
    let last = g.cells[0].last().unwrap().rect;
    let faded = |x: f32| {
        (first[0] < t[0] - 1. && x < left + 24.)
            || (last[0] + last[2] > t[0] + t[2] + 1. && x > right - 24.)
    };

    let text_nodes: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.text.as_deref().is_some_and(|t| !t.is_empty()))
        .collect();
    let row_has_text: Vec<bool> = g
        .rows
        .iter()
        .map(|r| text_nodes.iter().any(|e| under(e, r)))
        .collect();
    for (ri, row) in g.cells.iter().enumerate() {
        for ci in 0..=cols {
            let cell = &row[ci.min(cols - 1)];
            let edge = if ci == 0 {
                t[0] + 0.25
            } else if ci == cols {
                t[0] + t[2] - 0.25
            } else {
                cell.rect[0]
            };
            if !visible(edge) || (ci > 0 && ci < cols && faded(edge)) {
                continue;
            }
            let refx = if ci == cols { edge - 5. } else { edge + 5. };
            if refx < left || refx >= right {
                continue;
            }
            // Vertical padding keeps these samples clear of the cell's text.
            for (part, y) in [
                ("top", cell.rect[1] + 2.5),
                ("middle", cell.rect[1] + cell.rect[3] * 0.5),
                ("bottom", cell.rect[1] + cell.rect[3] - 2.5),
            ] {
                if part == "middle" && row_has_text[ri] {
                    continue;
                }
                if !p.line(true, edge, y, [refx, y]) {
                    failures.push(format!("{label}: missing vertical border row={ri} col={ci} {part} at ({edge:.2},{y:.2}); table={t:?}"));
                }
            }
        }

        // Each row is checked at its upper and lower horizontal boundary.
        for (bottom, edge) in [
            (
                false,
                if ri == 0 {
                    t[1] + 0.25
                } else {
                    g.rows[ri].rect[1] - 0.25
                },
            ),
            (
                true,
                if ri + 1 == g.rows.len() {
                    t[1] + t[3] - 0.25
                } else {
                    g.rows[ri].rect[1] + g.rows[ri].rect[3] + 0.25
                },
            ),
        ] {
            for (ci, cell) in row.iter().enumerate() {
                let refy = if bottom {
                    cell.rect[1] + cell.rect[3] - 3.
                } else {
                    cell.rect[1] + 3.
                };
                // Horizontal padding keeps these samples clear of text.
                for x in [cell.rect[0] + 4., cell.rect[0] + cell.rect[2] - 4.] {
                    if x < left + 3. || x > right - 3. || faded(x) {
                        continue;
                    }
                    if !p.line(false, edge, x, [x, refy]) {
                        failures.push(format!(
                            "{label}: missing horizontal border row={ri} col={ci} {} at ({x:.2},{edge:.2}); table={t:?}",
                            if bottom { "bottom" } else { "top" }
                        ));
                    }
                }
            }
        }
    }
}

fn finish(failures: Vec<String>) {
    assert!(
        failures.is_empty(),
        "{} missing border samples:\n{}",
        failures.len(),
        failures
            .iter()
            .take(60)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn preview_empty_table_header_keeps_right_outer_border_130() {
    let f = Fixture::new();
    let path = f.file("empty.md", EMPTY);
    let mut failures = Vec::new();
    for width in [900.25, 1200., 1201.5] {
        let mut rt = open(&path, width, 1.);
        for m in [Mode::Preview, Mode::Split] {
            mode(&mut rt, m);
            check_borders(
                &mut rt,
                1.,
                4,
                &format!("width={width} {m:?}"),
                &mut failures,
            );
        }
    }
    finish(failures);
}

#[test]
fn preview_table_border_matrix_shapes_scales_and_styles() {
    let f = Fixture::new();
    let mut failures = Vec::new();
    for (name, source, cols) in [
        ("empty", EMPTY, 4),
        ("aligned", ALIGNED, 3),
        ("single", SINGLE, 1),
    ] {
        let path = f.file(&format!("{name}.md"), source);
        for scale in [1., 1.25, 1.5] {
            let mut rt = open(&path, 1001.25, scale);
            for github in [false, true] {
                style(&mut rt, github);
                for m in [Mode::Preview, Mode::Split] {
                    mode(&mut rt, m);
                    check_borders(
                        &mut rt,
                        scale,
                        cols,
                        &format!("{name} scale={scale} github={github} {m:?}"),
                        &mut failures,
                    );
                }
            }
        }
    }
    finish(failures);
}

#[test]
fn preview_table_borders_in_every_theme() {
    let f = Fixture::new();
    let path = f.file("themes.md", EMPTY);
    let mut failures = Vec::new();
    let mut rt = open(&path, 1103.5, 1.);
    rt.state.theme = nomder_core::theme::ThemeState::load(f.0.join("theme-store"));
    let mut index = 0;
    for theme in ThemeId::ALL {
        for appearance in [AppearancePreference::Light, AppearancePreference::Dark] {
            for contrast in [ContrastPreference::Standard, ContrastPreference::High] {
                let scale = [1., 1.25, 1.5][index % 3];
                index += 1;
                rt.set_viewport((1103.5, 780.), scale);
                rt.update(|s, _| {
                    s.apply_theme(ThemePreference {
                        theme,
                        appearance,
                        contrast,
                    });
                });
                settle(&mut rt);
                for github in [false, true] {
                    style(&mut rt, github);
                    for m in [Mode::Preview, Mode::Split] {
                        mode(&mut rt, m);
                        check_borders(
                            &mut rt,
                            scale,
                            4,
                            &format!(
                                "{theme:?} {appearance:?} {contrast:?} scale={scale} github={github} {m:?}"
                            ),
                            &mut failures,
                        );
                    }
                }
            }
        }
    }
    finish(failures);
}

fn wide_source() -> String {
    let mut s = String::new();
    for row in 0..3 {
        s.push('|');
        for c in 0..40 {
            if row == 1 {
                s.push_str(":---:|");
            } else {
                s.push_str(&format!("中文宽表格内容{c}|"));
            }
        }
        s.push('\n');
    }
    s.push_str(&format!("|{}\n", " |".repeat(40)));
    s
}

#[test]
fn preview_wide_cjk_table_borders_before_and_after_horizontal_scroll() {
    let f = Fixture::new();
    let source = wide_source();
    let path = f.file("wide.md", &source);
    let mut failures = Vec::new();
    for scale in [1., 1.25, 1.5] {
        let mut rt = open(&path, 1000.25, scale);
        for github in [false, true] {
            style(&mut rt, github);
            for m in [Mode::Preview, Mode::Split] {
                mode(&mut rt, m);
                let g = grid(&rt, false);
                let scroll = rt
                    .elements()
                    .into_iter()
                    .find(|e| {
                        !e.exiting && e.key.as_deref() == Some("scroll") && under(e, &g.table)
                    })
                    .expect("horizontal table viewport");
                assert!(
                    g.cells[0].iter().map(|c| c.rect[2]).sum::<f32>() > scroll.rect[2] + 10.,
                    "wide CJK table must overflow"
                );
                let sp = scroll.path.clone();
                rt.update(move |_, tx| tx.scroll_to_instant(sp.clone(), 0., 0.));
                settle(&mut rt);
                check_borders(
                    &mut rt,
                    scale,
                    40,
                    &format!("wide start scale={scale} github={github} {m:?}"),
                    &mut failures,
                );

                let start = grid(&rt, false).cells[0][0].rect[0];
                let sp = scroll.path.clone();
                rt.update(move |_, tx| tx.scroll_to_instant(sp.clone(), 100_000., 0.));
                settle(&mut rt);
                let end = grid(&rt, false);
                assert!(
                    end.cells[0][0].rect[0] < start - 10.,
                    "table scrolled horizontally"
                );
                let last = end.cells[0].last().unwrap().rect;
                assert!(
                    (last[0] + last[2] - (end.table.rect[0] + end.table.rect[2])).abs() <= 3.,
                    "last column reaches the right edge after scrolling: {last:?}, {:?}",
                    end.table.rect
                );
                check_borders(
                    &mut rt,
                    scale,
                    40,
                    &format!("wide end scale={scale} github={github} {m:?}"),
                    &mut failures,
                );
            }
        }
    }
    finish(failures);
}

#[test]
fn preview_and_split_tables_match_live_edit_width_columns_padding_and_wrapping_264() {
    let f = Fixture::new();
    let wrapping = format!(
        "| Short | Long |\n|---|---|\n| a | {} |\n| b | c |\n",
        "wrapping 中文内容 ".repeat(18)
    );
    for (index, source) in [EMPTY, FILLED, SINGLE, wrapping.as_str()]
        .iter()
        .enumerate()
    {
        let path = f.file(&format!("parity-{index}.md"), source);
        for width in [640.25, 1200.] {
            let mut rt = open(&path, width, 1.);
            // Give Live Edit the same available width as the Preview pane;
            // the pre-existing reading-page gutters differ by mode (#149).
            let mut reference = open(&path, width, 1.);
            mode(&mut reference, Mode::Live);
            for github in [false, true] {
                style(&mut rt, github);
                for m in [Mode::Preview, Mode::Split] {
                    mode(&mut rt, m);
                    let g = grid(&rt, false);
                    let label = format!("case={index} width={width} github={github} {m:?}");
                    let mut reference_width = g.table.rect[2] + 36.;
                    for _ in 0..3 {
                        reference.set_viewport((reference_width, 780.), 1.);
                        settle(&mut reference);
                        let measured: f32 = grid(&reference, true).cells[0]
                            .iter()
                            .map(|c| c.rect[2])
                            .sum();
                        let desired: f32 = g.cells[0].iter().map(|c| c.rect[2]).sum();
                        if (measured - desired).abs() < 0.5 {
                            break;
                        }
                        reference_width += desired - measured;
                    }
                    let live = grid(&reference, true);
                    let live_nodes = reference.elements();
                    assert!(
                        (g.table.rect[0] - g.container.rect[0]).abs() <= 1.
                            && (g.table.rect[2] - g.container.rect[2]).abs() <= 1.5,
                        "{label}: table {:?} must fill content {:?}",
                        g.table.rect,
                        g.container.rect
                    );
                    let id = rt.state.active_doc().unwrap().id;
                    let viewport_key = format!("scroll-{id}");
                    let nodes = rt.elements();
                    let vp = nodes
                        .iter()
                        .find(|e| e.key.as_deref() == Some(viewport_key.as_str()) && !e.exiting)
                        .unwrap()
                        .rect;
                    let gutter = if m == Mode::Split { 12. } else { 16. };
                    assert!(
                        (g.table.rect[2] - (vp[2] - 2. * gutter)).abs() <= 1.5,
                        "{label}: table {:?} does not fill viewport {vp:?}",
                        g.table.rect
                    );
                    let inner: f32 = g.cells[0].iter().map(|c| c.rect[2]).sum();
                    let live_inner: f32 = live.cells[0].iter().map(|c| c.rect[2]).sum();
                    assert!(
                        (inner - g.table.rect[2]).abs() <= 2.,
                        "{label}: columns fill table"
                    );
                    assert_eq!(g.cells.len(), live.cells.len(), "{label}");
                    for (ri, row) in g.cells.iter().enumerate() {
                        assert_eq!(row.len(), live.cells[ri].len(), "{label}");
                        for (ci, cell) in row.iter().enumerate() {
                            let other = &live.cells[ri][ci];
                            assert_eq!(cell.inset, [8., 5., 8., 5.], "{label}: padding");
                            assert_eq!(cell.inset, other.inset, "{label}: Live padding");
                            let ratio = cell.rect[2] / inner;
                            let live_ratio = other.rect[2] / live_inner;
                            assert!(
                                (ratio - live_ratio).abs() * g.table.rect[2] <= 12.
                                    || (ratio - live_ratio).abs() <= 0.04,
                                "{label}: column {ci} ratio {ratio} vs Live {live_ratio}"
                            );
                            let find_text = |all: &[ElementInfo], c: &ElementInfo| {
                                all.iter()
                                    .find(|e| {
                                        !e.exiting
                                            && under(e, c)
                                            && e.text.as_deref().is_some_and(|t| !t.is_empty())
                                    })
                                    .cloned()
                            };
                            if let Some(text) = find_text(&nodes, cell) {
                                let live_text = find_text(&live_nodes, other).expect("Live text");
                                let a = text.text_style.as_ref().unwrap();
                                let b = live_text.text_style.as_ref().unwrap();
                                assert_eq!((a.size, a.weight), (b.size, b.weight), "{label}: font");
                                assert_eq!(a.family, b.family, "{label}: font family");
                                assert_eq!(a.line_height, b.line_height, "{label}: line height");
                                assert!(
                                    (cell.rect[3] - other.rect[3]).abs() <= a.line_height + 1.,
                                    "{label}: wrapping row={ri} col={ci}: {:?} vs {:?}",
                                    cell.rect,
                                    other.rect
                                );
                            }
                        }
                    }
                    if index == 3 {
                        assert!(
                            g.rows[1].rect[3] > g.rows[0].rect[3] * 1.5,
                            "{label}: long text wraps"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn preview_table_overlay_preserves_readonly_behavior_and_diagnostics() {
    let f = Fixture::new();
    let path = f.file("readonly-table.md", FILLED);
    let start = crate::app_log::captured().len();
    let mut rt = open(&path, 1100., 1.);
    for m in [Mode::Preview, Mode::Split] {
        mode(&mut rt, m);
        let g = grid(&rt, false);
        let c = g.cells[1][0].rect;
        rt.pointer_down(c[0] + c[2] / 2., c[1] + c[3] / 2.);
        rt.pointer_up(c[0] + c[2] / 2., c[1] + c[3] / 2.);
        key(&mut rt, Key::Text("changed".into()));
        key(&mut rt, Key::Backspace);
        settle(&mut rt);
        let d = rt.state.active_doc().unwrap();
        assert_eq!(d.editor().text, FILLED);
        assert!(!d.dirty());
    }
    let logs = crate::app_log::captured();
    let records: Vec<_> = logs[start..]
        .iter()
        .filter(|r| r.contains("\"container_layout\""))
        .cloned()
        .collect();
    assert!(
        records
            .iter()
            .any(|r| r.contains("\"mode\":\"preview\"") && r.contains("\"measured\"")),
        "{records:?}"
    );
    assert!(
        records
            .iter()
            .any(|r| r.contains("\"mode\":\"split_preview\"") && r.contains("\"measured\"")),
        "{records:?}"
    );
    assert!(
        records
            .iter()
            .all(|r| !r.contains("readonly-table") && !r.contains("module") && !r.contains("中文"))
    );
    // Repeated settled frames must not emit duplicate layout diagnostics.
    let before = crate::app_log::captured().len();
    for _ in 0..3 {
        settle(&mut rt);
    }
    let repeated: Vec<_> = crate::app_log::captured()[before..]
        .iter()
        .filter(|r| r.contains(r#""container_layout""#))
        .cloned()
        .collect();
    assert!(repeated.is_empty(), "{repeated:?}");
    for r in records {
        eprintln!("{r}");
    }
}
