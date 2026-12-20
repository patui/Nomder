//! Build searchable PDF bytes from a Markdown snapshot with Typst.
use crate::cjk_font;
use nomder_core::{
    files::linked_image_in,
    preview_style::Style,
    typst_md::{self, ImageRef},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use typst::{
    Library, LibraryExt, World,
    diag::{FileError, FileResult},
    foundations::{Bytes, Datetime, Duration},
    syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot},
    text::{Font, FontBook},
    utils::LazyHash,
};
use typst_layout::PagedDocument;

pub struct Job {
    pub print: bool,
    pub path: Option<PathBuf>,
    pub bytes: Option<Vec<u8>>,
    pub inbox: std::sync::mpsc::Receiver<Result<Vec<u8>, String>>,
}

pub struct Request {
    pub markdown: String,
    pub base: Option<PathBuf>,
    pub remote: HashMap<String, Vec<u8>>,
    pub style: Style,
}

pub fn render(request: &Request) -> Result<Vec<u8>, String> {
    let mut converted = typst_md::from_markdown(&request.markdown);
    if request.style == Style::GitHub {
        converted.source = converted.source.replacen(
            "#set text(size: 11pt)",
            "#set text(size: 11pt)\n#show heading: set text(weight: \"semibold\")",
            1,
        );
    }
    let mut files = HashMap::new();
    for image in &converted.images {
        match resolve_image(image, request) {
            Some(bytes) => {
                files.insert(image.key.clone(), bytes);
            }
            None => {
                let label = if image.alt.is_empty() {
                    image.source.as_str()
                } else {
                    image.alt.as_str()
                };
                let note = format!(
                    "#text(fill: luma(90))[Missing image: {}]",
                    typst_md::escape_markup(label)
                );
                converted.source = converted
                    .source
                    .replace(&format!("#box(image(\"{}\", width: 100%))", image.key), &note)
                    .replace(&format!("#image(\"{}\", width: 100%)", image.key), &note);
            }
        }
    }
    compile(&converted.source, files)
}

fn resolve_image(image: &ImageRef, request: &Request) -> Option<Vec<u8>> {
    if let Some(src) = image.source.strip_prefix("mermaid:") {
        let style = rune_kit::MarkdownStyle::neutral(false);
        return rune_kit::mermaid::svg(src, &style).map(String::into_bytes);
    }
    if image.source.starts_with("https://") || image.source.starts_with("http://") {
        return request.remote.get(&image.source).cloned();
    }
    let base = request.base.as_ref()?;
    let path = linked_image_in(base, &image.source)?;
    fs::read(path).ok()
}

fn compile(source: &str, files: HashMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let world = PdfWorld::new(source, files)?;
    let compiled = typst::compile::<PagedDocument>(&world);
    let document = compiled.output.map_err(|errors| {
        errors
            .iter()
            .map(|error| error.message.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default()).map_err(|errors| {
        errors
            .iter()
            .map(|error| error.message.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })
}

struct PdfWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    main: FileId,
    source: Source,
    files: HashMap<FileId, Bytes>,
}

impl PdfWorld {
    fn new(source: &str, files: HashMap<String, Vec<u8>>) -> Result<Self, String> {
        let fonts = load_fonts();
        if fonts.is_empty() {
            return Err("No usable fonts were found for PDF export.".into());
        }
        let main = file_id("main.typ")?;
        let mut stored = HashMap::new();
        for (name, bytes) in files {
            stored.insert(file_id(&name)?, Bytes::new(bytes));
        }
        Ok(Self {
            library: LazyHash::new(Library::default()),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            main,
            source: Source::new(main, source.to_owned()),
            files: stored,
        })
    }
}

impl World for PdfWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::NotFound(PathBuf::from("missing source")))
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main {
            Ok(Bytes::from_string(self.source.text().to_owned()))
        } else {
            self.files
                .get(&id)
                .cloned()
                .ok_or_else(|| FileError::NotFound(PathBuf::from("missing asset")))
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }
    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

fn file_id(name: &str) -> Result<FileId, String> {
    let path = VirtualPath::new(name).map_err(|error| error.to_string())?;
    Ok(RootedPath::new(VirtualRoot::Project, path).intern())
}

fn load_fonts() -> Vec<Font> {
    static FONTS: OnceLock<Vec<Font>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = Vec::new();
            for path in font_paths() {
                if let Ok(bytes) = fs::read(&path) {
                    fonts.extend(Font::iter(Bytes::new(bytes)));
                }
            }
            if let Some((bytes, _)) = cjk_font::installed() {
                fonts.extend(Font::iter(Bytes::new(bytes.to_vec())));
            }
            fonts
        })
        .clone()
}

fn font_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "windows")]
    if let Some(windir) = std::env::var_os("WINDIR") {
        let fonts = PathBuf::from(windir).join("Fonts");
        paths.extend([
            fonts.join("segoeui.ttf"),
            fonts.join("arial.ttf"),
            fonts.join("consola.ttf"),
            fonts.join("calibri.ttf"),
        ]);
    }
    #[cfg(target_os = "macos")]
    paths.extend([
        PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf"),
        PathBuf::from("/System/Library/Fonts/Menlo.ttc"),
        PathBuf::from("/Library/Fonts/Arial.ttf"),
    ]);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    paths.extend([
        PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
    ]);
    paths
}

pub fn save_pdf(path: &Path, bytes: &[u8]) -> Result<(), String> {
    nomder_core::files::save_pdf(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_pdf_keeps_searchable_english_and_chinese() {
        let pdf = render(&Request {
            markdown: "# Title\n\nHello Nomder.\n\n中文可搜索。\n".into(),
            base: None,
            remote: HashMap::new(),
            style: Style::Nomder,
        })
        .expect("pdf");
        assert!(pdf.starts_with(b"%PDF-"));
        let text = pdf_extract::extract_text_from_mem(&pdf).expect("extract");
        assert!(text.contains("Hello Nomder"), "{text}");
        assert!(text.contains("中文可搜索"), "{text}");
    }

    #[test]
    fn missing_image_leaves_a_visible_note_and_pdf_write_is_atomic() {
        let pdf = render(&Request {
            markdown: "![Gone](missing.png)\n".into(),
            base: None,
            remote: HashMap::new(),
            style: Style::Nomder,
        })
        .expect("pdf");
        let text = pdf_extract::extract_text_from_mem(&pdf).expect("extract");
        assert!(text.contains("Missing image"), "{text}");
        let dir = std::env::temp_dir().join(format!("nomder-pdf-{}", std::process::id()));
        let _ = fs::create_dir(&dir);
        let path = dir.join("out.pdf");
        save_pdf(&path, &pdf).unwrap();
        assert!(path.is_file());
        assert!(save_pdf(&path, b"not-pdf").is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn long_code_and_tables_remain_searchable() {
        let pdf = render(&Request {
            markdown: "| Name | Value |\n| --- | --- |\n| Alpha | 中文 |\n\n```\nfn very_long_identifier_that_should_wrap_inside_the_page_margin_without_clipping_the_searchable_text() {}\n```\n".into(),
            base: None,
            remote: HashMap::new(),
            style: Style::Nomder,
        })
        .expect("pdf");
        let text = pdf_extract::extract_text_from_mem(&pdf).expect("extract");
        assert!(text.contains("Alpha"), "{text}");
        assert!(text.contains("中文"), "{text}");
        assert!(text.contains("very_long_identifier"), "{text}");
    }

    #[test]
    fn local_png_is_embedded_without_network() {
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x01, 0x73, 0x52, 0x47, 0x42, 0x00,
            0xAE, 0xCE, 0x1C, 0xE9, 0x00, 0x00, 0x00, 0x04, 0x67, 0x41, 0x4D, 0x41, 0x00, 0x00,
            0xB1, 0x8F, 0x0B, 0xFC, 0x61, 0x05, 0x00, 0x00, 0x00, 0x09, 0x70, 0x48, 0x59, 0x73,
            0x00, 0x00, 0x0E, 0xC3, 0x00, 0x00, 0x0E, 0xC3, 0x01, 0xC7, 0x6F, 0xA8, 0x64, 0x00,
            0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x18, 0x57, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
            0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0xA6, 0x5C, 0x9B, 0x5D, 0x00, 0x00, 0x00, 0x00,
            0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let dir = std::env::temp_dir().join(format!("nomder-pdf-img-{}", std::process::id()));
        let _ = fs::create_dir(&dir);
        let dir = dir.canonicalize().unwrap();
        fs::write(dir.join("dot.png"), PNG).unwrap();
        let pdf = render(&Request {
            markdown: "Caption\n\n![Dot](dot.png)\n".into(),
            base: Some(dir.clone()),
            remote: HashMap::new(),
            style: Style::Nomder,
        })
        .expect("pdf");
        let text = pdf_extract::extract_text_from_mem(&pdf).expect("extract");
        assert!(text.contains("Caption"), "{text}");
        assert!(!text.contains("Missing image"), "{text}");
        let _ = fs::remove_dir_all(dir);
    }
}
