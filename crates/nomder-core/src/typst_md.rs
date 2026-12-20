//! Convert a Markdown snapshot into Typst source for paginated PDF export.
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Converted {
    pub source: String,
    pub images: Vec<ImageRef>,
}

#[derive(Clone, Debug)]
pub struct ImageRef {
    pub key: String,
    pub source: String,
    pub alt: String,
}

pub fn from_markdown(markdown: &str) -> Converted {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_MATH);
    let mut out = String::from(
        "#set page(paper: \"a4\", margin: 18mm, fill: white)\n\
         #set text(size: 11pt)\n\
         #set par(leading: 0.65em)\n\
         #show raw: set text(size: 9.5pt)\n\n",
    );
    let mut images = Vec::new();
    let mut image_keys = HashMap::new();
    let mut stack: Vec<Ctx> = Vec::new();
    let mut table: Option<TableBuild> = None;
    let mut code: Option<CodeBuild> = None;
    let mut link: Option<(String, String)> = None;

    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                stack.push(Ctx::Heading);
                out.push_str(&"=".repeat(heading_level(level) as usize));
                out.push(' ');
            }
            Event::End(TagEnd::Heading(_)) => {
                stack.pop();
                out.push_str("\n\n");
            }
            Event::Start(Tag::Paragraph) => stack.push(Ctx::Paragraph),
            Event::End(TagEnd::Paragraph) => {
                stack.pop();
                if !matches!(stack.last(), Some(Ctx::Item | Ctx::Quote | Ctx::Cell)) {
                    out.push_str("\n\n");
                } else {
                    out.push('\n');
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                stack.push(Ctx::Quote);
                out.push_str("#quote(block: true)[\n");
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                stack.pop();
                out.push_str("]\n\n");
            }
            Event::Start(Tag::List(start)) => {
                stack.push(Ctx::List);
                if start.is_some() {
                    out.push_str("#enum[\n");
                } else {
                    out.push_str("#list[\n");
                }
            }
            Event::End(TagEnd::List(_)) => {
                stack.pop();
                out.push_str("]\n\n");
            }
            Event::Start(Tag::Item) => {
                stack.push(Ctx::Item);
            }
            Event::End(TagEnd::Item) => {
                stack.pop();
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|c: char| c.is_whitespace() || c == ',')
                        .next()
                        .unwrap_or("")
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some(CodeBuild { lang, body: String::new() });
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(block) = code.take() {
                    emit_code(&mut out, &block, &mut images, &mut image_keys);
                }
            }
            Event::Start(Tag::Table(_)) => table = Some(TableBuild::default()),
            Event::End(TagEnd::Table) => {
                if let Some(table) = table.take() {
                    emit_table(&mut out, &table);
                }
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                if let Some(table) = table.as_mut() {
                    table.row.clear();
                }
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if let Some(table) = table.as_mut() {
                    table.rows.push(std::mem::take(&mut table.row));
                }
            }
            Event::Start(Tag::TableCell) => {
                stack.push(Ctx::Cell);
                if let Some(table) = table.as_mut() {
                    table.cell.clear();
                }
            }
            Event::End(TagEnd::TableCell) => {
                stack.pop();
                if let Some(table) = table.as_mut() {
                    table.row.push(std::mem::take(&mut table.cell));
                }
            }
            Event::Start(Tag::Emphasis) => push_mark(&mut out, table.as_mut(), "_"),
            Event::End(TagEnd::Emphasis) => push_mark(&mut out, table.as_mut(), "_"),
            Event::Start(Tag::Strong) => push_mark(&mut out, table.as_mut(), "*"),
            Event::End(TagEnd::Strong) => push_mark(&mut out, table.as_mut(), "*"),
            Event::Start(Tag::Strikethrough) => push_mark(&mut out, table.as_mut(), "#strike["),
            Event::End(TagEnd::Strikethrough) => push_mark(&mut out, table.as_mut(), "]"),
            Event::Start(Tag::Link { dest_url, .. }) => {
                link = Some((dest_url.into_string(), String::new()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((url, label)) = link.take() {
                    push_text(
                        &mut out,
                        table.as_mut(),
                        &format!("#link(\"{}\")[{}]", escape_string(&url), label),
                    );
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let source = dest_url.into_string();
                let key = if let Some(key) = image_keys.get(&source) {
                    key.clone()
                } else {
                    let key = format!("img-{}.bin", images.len());
                    images.push(ImageRef {
                        key: key.clone(),
                        source: source.clone(),
                        alt: String::new(),
                    });
                    image_keys.insert(source, key.clone());
                    key
                };
                stack.push(Ctx::Image(key));
            }
            Event::End(TagEnd::Image) => {
                if let Some(Ctx::Image(key)) = stack.pop() {
                    let alt = images
                        .iter()
                        .find(|image| image.key == key)
                        .map(|image| image.alt.clone())
                        .unwrap_or_default();
                    let snippet = format!(
                        "#box(image(\"{key}\", width: 100%))\n#text(size: 9pt, fill: luma(90))[{}]\n",
                        escape_markup(&alt)
                    );
                    push_text(&mut out, table.as_mut(), &snippet);
                }
            }
            Event::Text(text) => {
                if let Some(code) = code.as_mut() {
                    code.body.push_str(&text);
                } else if matches!(stack.last(), Some(Ctx::Image(_))) {
                    if let Some(Ctx::Image(key)) = stack.last()
                        && let Some(image) = images.iter_mut().find(|image| image.key == *key)
                    {
                        image.alt.push_str(&text);
                    }
                } else if let Some((_, label)) = link.as_mut() {
                    label.push_str(&escape_markup(&text));
                } else {
                    push_text(&mut out, table.as_mut(), &escape_markup(&text));
                }
            }
            Event::Code(text) => {
                let rendered = format!("#raw(\"{}\")", escape_string(&text));
                if let Some((_, label)) = link.as_mut() {
                    label.push_str(&rendered);
                } else {
                    push_text(&mut out, table.as_mut(), &rendered);
                }
            }
            Event::InlineMath(text) => {
                push_text(&mut out, table.as_mut(), &format!("${}$", text.replace('$', "\\$")));
            }
            Event::DisplayMath(text) => {
                push_text(
                    &mut out,
                    table.as_mut(),
                    &format!("\n$ {} $\n", text.replace('$', "\\$")),
                );
            }
            Event::SoftBreak | Event::HardBreak => push_text(&mut out, table.as_mut(), " "),
            Event::Rule => out.push_str("#line(length: 100%)\n\n"),
            Event::TaskListMarker(checked) => {
                push_text(&mut out, table.as_mut(), if checked { "[x] " } else { "[ ] " });
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                push_text(&mut out, table.as_mut(), &escape_markup(&text));
            }
            Event::FootnoteReference(_) | Event::Start(_) | Event::End(_) => {}
        }
    }
    Converted { source: out, images }
}

#[derive(Clone, Debug)]
enum Ctx {
    Heading,
    Paragraph,
    Quote,
    List,
    Item,
    Cell,
    Image(String),
}

struct CodeBuild {
    lang: String,
    body: String,
}

#[derive(Default)]
struct TableBuild {
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell: String,
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn push_mark(out: &mut String, table: Option<&mut TableBuild>, mark: &str) {
    push_text(out, table, mark);
}

fn push_text(out: &mut String, table: Option<&mut TableBuild>, text: &str) {
    if let Some(table) = table {
        table.cell.push_str(text);
    } else {
        out.push_str(text);
    }
}

fn emit_code(
    out: &mut String,
    block: &CodeBuild,
    images: &mut Vec<ImageRef>,
    image_keys: &mut HashMap<String, String>,
) {
    if block.lang.eq_ignore_ascii_case("mermaid") {
        let key = format!("diagram-{}.svg", images.len());
        images.push(ImageRef {
            key: key.clone(),
            source: format!("mermaid:{}", block.body),
            alt: "Mermaid diagram".into(),
        });
        image_keys.insert(format!("mermaid:{}", block.body), key.clone());
        out.push_str(&format!(
            "#image(\"{key}\", width: 100%)\n#raw(\"{}\")\n\n",
            escape_string(block.body.trim())
        ));
        return;
    }
    let lang = if block.lang.is_empty() {
        String::new()
    } else {
        format!("lang: \"{}\"", escape_string(&block.lang))
    };
    out.push_str("#block(width: 100%, fill: luma(245), inset: 8pt, radius: 3pt)[\n");
    out.push_str(&format!(
        "#raw(\"{}\", block: true{})\n]\n\n",
        escape_string(&block.body),
        if lang.is_empty() {
            String::new()
        } else {
            format!(", {lang}")
        }
    ));
}

fn emit_table(out: &mut String, table: &TableBuild) {
    let cols = table.rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    out.push_str("#table(\n  columns: ");
    out.push_str(&cols.to_string());
    out.push_str(",\n  inset: 6pt,\n");
    for row in &table.rows {
        for cell in row {
            out.push_str("  [");
            out.push_str(cell);
            out.push_str("],\n");
        }
        for _ in row.len()..cols {
            out.push_str("  [],\n");
        }
    }
    out.push_str(")\n\n");
}

pub fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' | '#' | '$' | '*' | '_' | '`' | '<' | '>' | '@' | '[' | ']' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub fn escape_string(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_heading_emphasis_and_cjk() {
        let converted = from_markdown("# Title\n\nHello **world** and 中文.\n");
        assert!(converted.source.contains("= Title"));
        assert!(converted.source.contains("*world*"));
        assert!(converted.source.contains("中文"));
    }

    #[test]
    fn records_local_images_and_missing_alt() {
        let converted = from_markdown("![Shot](assets/a.png)\n");
        assert_eq!(converted.images.len(), 1);
        assert_eq!(converted.images[0].source, "assets/a.png");
        assert!(converted.source.contains("img-0.bin"));
    }
}
