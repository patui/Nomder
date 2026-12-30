//! #110 (2026-12-30) generated selection-deletion matrix: every inline
//! marker kind and nesting × every prose block context × selection endpoints
//! at row edges, marker edges, inside spans, trailing newline, across blocks,
//! in both drag directions and with Delete and Backspace. Each case must be
//! one exact canonical source transaction whose visible result is the visible
//! text minus the selection, or be refused with a specific DeleteBlocker.
use super::{DeleteBlocker, Projection, StructuralEdit};
use std::collections::BTreeMap;

pub(super) const INLINE: &[&str] = &[
    "plain", "**bold**", "__bold__", "*ital*", "_ital_", "***both***", "**_both_**", "~~gone~~", "**~~bs~~**",
    "`code`", "**`bc`**", "[link](https://e.x)", "[**bl**](u)", "![img](p.png)", "\\*esc\\*", "<b>html</b>",
    "**还可以吧** *天气真的不催哦*", "中**粗**，*斜*。", "**名称 [BF16]**",
];
/// (name, block spelling with {} for the target row, prefix needed on a sibling row)
pub(super) const BLOCKS: &[(&str, &str)] = &[
    ("paragraph", "{}"),
    ("paragraph-middle-row", "上一行 above\n{}\n下一行 below"),
    ("heading", "## {}"),
    ("quote", "> {}\n> 第二 quote"),
    ("bullet", "- {}\n- 兄弟 sibling"),
    ("ordered", "1. {}\n2. 兄弟 sibling"),
    ("nested", "- 父 parent\n  - {}\n  - 兄弟 sibling"),
    ("ordered-nested", "1. 父 parent\n   - {}\n2. 下一项 next"),
    ("task", "- [ ] {}\n- [x] 完成 done"),
];

pub(super) fn doc(block: &str, inline: &str) -> String {
    format!("前文 alpha **lead**\n\n{}\n\n后文 *omega* tail\n", block.replace("{}", &format!("左 {inline} 右")))
}

/// Interesting visible endpoints: every row edge, every run edge (= marker
/// edge), inside every run, inside the neighbor blocks.
fn points(p: &Projection) -> Vec<usize> {
    let v = &p.visible;
    let mut pts = vec![0, v.len()];
    for (i, c) in v.char_indices() {
        if c == '\n' {
            let e = if i > 0 && v.as_bytes()[i - 1] == b'\r' { i - 1 } else { i };
            pts.extend([e, i + 1]);
        }
    }
    for r in &p.runs {
        pts.extend([r.range.start, r.range.end]);
        let mid = (r.range.start + r.range.end) / 2;
        if let Some(m) = (mid..r.range.end).find(|&m| v.is_char_boundary(m)) { pts.push(m); }
    }
    for needle in ["alpha", "左", "右", "omega", "sibling", "quote", "next", "done", "above", "below"] {
        if let Some(at) = v.find(needle) { pts.extend([at, at + needle.len()]); }
    }
    pts.retain(|&x| x <= v.len() && v.is_char_boundary(x) && !(x > 0 && v.as_bytes()[x - 1] == b'\r' && v.as_bytes().get(x) == Some(&b'\n')));
    pts.sort_unstable();
    pts.dedup();
    pts
}

#[derive(Default)]
pub(super) struct Report {
    pub cases: usize,
    pub deleted: usize,
    pub refused: BTreeMap<String, Vec<String>>,
    pub wrong: Vec<String>,
}

pub(super) fn run(crlf: bool) -> Report {
    let mut rep = Report::default();
    for (bname, block) in BLOCKS {
        for inline in INLINE {
            let mut raw = doc(block, inline);
            if crlf { raw = raw.replace('\n', "\r\n"); }
            let p = Projection::parse(&raw).unwrap_or_else(|e| panic!("{raw:?} {e:?}"));
            let pts = points(&p);
            for (i, &a) in pts.iter().enumerate() {
                for &b in &pts[i + 1..] {
                    let proposed = format!("{}{}", &p.visible[..a], &p.visible[b..]);
                    let mut first: Option<String> = None;
                    for (original, cmd) in [((a, b), StructuralEdit::Delete), ((b, a), StructuralEdit::Backspace), ((a, b), StructuralEdit::Cut)] {
                        rep.cases += 1;
                        let tag = format!("{bname} {inline:?} {:?} crlf={crlf} {cmd:?} fwd={}", &p.visible[a..b], original.0 < original.1);
                        match p.delete_intent(&raw, original, a..b, cmd, false) {
                            Ok(Some(ch)) => {
                                rep.deleted += 1;
                                let reparsed = Projection::parse(&ch.candidate).map(|n| n.visible);
                                let ok = ch.expected == raw
                                    && ch.source_after.0 == ch.source_after.1
                                    && ch.source_before == p.source_selection(original.0, original.1).or_else(|_| p.object_selection(original.0, original.1)).unwrap()
                                    && reparsed.as_deref() == Ok(ch.next.visible.as_str())
                                    && (ch.next.visible == proposed || emptied_row(&proposed, &ch.next.visible) || raw_literal(&p, &raw, a, b, &ch.candidate) || block_removed(&p, a, b, &proposed, &ch.next.visible))
                                    && first.as_ref().is_none_or(|f| f == &ch.candidate)
                                    // Rows that start before the selection keep their block kind,
                                    // except the documented #144 lazy-join unwrap below.
                                    && (p.lines.iter().filter(|l| l.body_start < a).map(|l| &l.kind).eq(ch.next.lines.iter().filter(|l| l.body_start < a).map(|l| &l.kind))
                                        || lazy_join_unwrap(&p, &raw, a, b)
                                        || raw_literal(&p, &raw, a, b, &ch.candidate));
                                if !ok { rep.wrong.push(format!("{tag} -> {:?} (visible {:?})", ch.candidate, ch.next.visible)); }
                                first = Some(ch.candidate);
                            }
                            Ok(None) => rep.wrong.push(format!("{tag} -> no plan")),
                            Err(_) => {
                                let why = p.delete_blocker(&raw, a, b);
                                rep.refused.entry(format!("{why:?}")).or_default().push(tag);
                            }
                        }
                    }
                }
            }
        }
    }
    rep
}

/// #159 raw-source text (raw fallback blocks, visible escapes) is deleted
/// literally: exactly the selected source bytes, no concealed byte touched;
/// the reparse may then render the remainder differently.
fn raw_literal(p: &Projection, raw: &str, a: usize, b: usize, got: &str) -> bool {
    let _ = (a, b);
    p.source_selection(a, b).is_ok_and(|(l, r)| format!("{}{}", &raw[..l], &raw[r..]) == got)
}

/// #148 a wholly selected block object goes with its block; the surrounding
/// blocks keep their separation instead of merging.
fn block_removed(p: &Projection, a: usize, b: usize, proposed: &str, actual: &str) -> bool {
    let strip = |s: &str| s.replace(['\r', '\n'], "");
    (p.raw_blocks.iter().any(|r| a <= r.range.start && r.range.end <= b) || p.touches_embedded_object(a, b))
        && strip(proposed) == strip(actual)
}

/// #144: when a selection runs from inside a list or quote out past its end
/// and joins the following block's text onto a new row of it, CommonMark would
/// make that row a lazy continuation, so the container's own prefixes are
/// unwrapped into paragraphs (visible text unchanged). Only containers that end
/// inside the selection qualify.
fn lazy_join_unwrap(p: &Projection, raw: &str, a: usize, b: usize) -> bool {
    p.roots.iter().any(|r| {
        let end = r.source.start + raw[r.source.clone()].trim_end_matches(['\r', '\n']).len();
        let v = p.to_display(r.source.start)..p.to_display(end);
        (v.start < a && a <= v.end && v.end < b)
            && matches!(r.kind, super::RootKind::List | super::RootKind::Other(super::RawKind::Quote))
    })
}

/// #153 emptied-construct semantics: wholly selecting a list/quote/heading
/// row's text removes that emptied construct with its row.
fn emptied_row(proposed: &str, actual: &str) -> bool {
    let p: Vec<&str> = proposed.split('\n').collect();
    let x: Vec<&str> = actual.split('\n').collect();
    p.len() == x.len() + 1 && (0..p.len()).any(|i| p[i].trim_end_matches('\r').is_empty() && { let mut q = p.clone(); q.remove(i); q == x })
}

#[test]
fn generated_selection_delete_matrix_is_canonical_or_specifically_refused() {
    for crlf in [false, true] {
        let rep = run(crlf);
        let refused: usize = rep.refused.values().map(Vec::len).sum();
        println!("MATRIX crlf={crlf}: {} cases, {} deleted, {} refused, {} wrong", rep.cases, rep.deleted, refused, rep.wrong.len());
        for (k, v) in &rep.refused { println!("  REFUSED {k}: {} e.g. {:?}", v.len(), &v[..v.len().min(8)]); }
        for w in rep.wrong.iter().take(40) { println!("  WRONG {w}"); }
        assert!(rep.wrong.is_empty(), "{} wrong", rep.wrong.len());
        assert!(rep.cases > 10_000);
    }
}

/// The owner's 2026-12-30 retest: a whole soft-wrapped row of bold + italic +
/// CJK plain text, selected by drag in either direction, with or without its
/// line break, inside the screenshot's surrounding structure.
#[test]
fn owner_retest_whole_rich_row_deletes() {
    let raw = "时间轴已经对齐，模型适配。\n**还可以吧** *天气真的不催哦* 你说的我不动;\n\n## 3. 识别\n\nCohere 2.0 只用于**桌面单文件识别**。\n\n1. 打开单文件语音识别\n2. 如果名称里没有 `BF16`，下拉框会显示成 `名称 [BF16]`\n3. 执行设备：\n   - Windows x64：自动、CPU\n   - Windows ARM64：固定 CPU\n4. 这台机器上 **BF16** 只验证过 **CPU**。\n";
    for raw in [raw.to_string(), raw.replace('\n', "\r\n")] {
        let p = Projection::parse(&raw).unwrap();
        let line = "还可以吧 天气真的不催哦 你说的我不动;";
        let a = p.visible.find(line).unwrap();
        let b = a + line.len();
        let nl = if p.visible[b..].starts_with("\r\n") { 2 } else { 1 };
        for (lo, hi) in [(a, b), (a, b + nl), (a - nl, b)] {
            for (orig, cmd) in [((lo, hi), StructuralEdit::Delete), ((hi, lo), StructuralEdit::Backspace)] {
                let ch = p.delete_intent(&raw, orig, lo..hi, cmd, false)
                    .unwrap_or_else(|e| panic!("{:?} {cmd:?}: {e:?} / {:?}", &p.visible[lo..hi], p.delete_blocker(&raw, lo, hi)))
                    .unwrap();
                assert_eq!(ch.next.visible, format!("{}{}", &p.visible[..lo], &p.visible[hi..]));
                assert!(!ch.candidate.contains("还可以吧") && !ch.candidate.contains("**还") && !ch.candidate.contains("*天"), "{:?}", ch.candidate);
                assert_eq!(ch.expected, raw);
            }
        }
    }
}

/// Every refusal the matrix still produces is one of the documented unsafe
/// reasons, each with concrete examples pinned here.
#[test]
fn remaining_refusals_are_specific_documented_reasons() {
    let cases = [
        // Joining a nested run to a separate untouched paragraph must not
        // rewrite the first character of that neighboring root merely to
        // repair intraword delimiter flanking.
        (doc("{}", "**_both_**"), " 右\n\n", DeleteBlocker::Formatting),
        // An ordered item numbered 2 cannot interrupt a paragraph.
        (doc("1. {}\n2. 兄弟 sibling", "**bold**"), "lead\n\n左 ", DeleteBlocker::Structure),
        // A selection from rendered prose into a raw-source block.
        (doc("{}", "<b>html</b>"), "lead\n\n左", DeleteBlocker::PartialRaw),
    ];
    for (raw, sel, want) in cases {
        let p = Projection::parse(&raw).unwrap();
        let a = p.visible.find(sel).unwrap_or_else(|| panic!("{sel:?} in {:?}", p.visible));
        let b = a + sel.len();
        assert!(p.delete_intent(&raw, (a, b), a..b, StructuralEdit::Delete, false).is_err(), "{raw:?} {sel:?}");
        assert_eq!(p.delete_blocker(&raw, a, b), want, "{raw:?} {sel:?}");
    }
}

#[test]
fn dbg110_nested(){
    let raw=doc("- 父 parent\n  - {}\n  - 兄弟 sibling","**bold**");
    let p=Projection::parse(&raw).unwrap();
    for (from,to) in [("parent","左"),("父","左 bo"),("左","兄"),("右","兄弟"),("ad","父"),("ad","左"),("bold","sib"),("sibling","后文"),("parent","sibling")] {
        let a=p.visible.find(from).unwrap(); let b=p.visible.find(to).unwrap()+to.len();
        let r=p.delete_intent(&raw,(a,b),a..b,StructuralEdit::Delete,false);
        println!("NEST {:?} -> {:?} {:?}",&p.visible[a..b], r.as_ref().map(|c|c.as_ref().map(|c|c.candidate.clone())), r.is_err().then(||p.delete_blocker(&raw,a,b)));
    }
}
