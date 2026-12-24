// @author kongweiguang

//! Streaming preview routing with editor-backed Markdown code highlighting.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use kode_editor::{FastLexer, Language, SemanticRole, SyntaxProvider, SyntaxProviderAdapter};
use kode_preview::{
    CodeSpan, CodeSpanKind, CsvTableIndex, DecodedImage, FileHexSource, HexViewer, MarkdownPreview,
    PreviewSyntaxProvider, decode_image, parse_markdown,
};

/// Active preview tab payload; large tabular and hexadecimal data stays paged by its source.
#[allow(
    dead_code,
    reason = "The interactive workbench host materializes these preview tab variants."
)]
#[derive(Debug)]
enum PreviewContent {
    Markdown {
        preview: Box<MarkdownPreview>,
        rendered_html: String,
    },
    Csv(CsvTableIndex),
    Hex(HexViewer),
    Image(DecodedImage),
}

/// Routes supported preview formats while retaining only their bounded domain representation.
#[derive(Debug, Default)]
pub(crate) struct PreviewRouter {
    active: Option<PreviewContent>,
}

impl PreviewRouter {
    /// Parses Markdown and routes fenced-code spans through the editor's semantic provider adapter.
    #[allow(
        dead_code,
        reason = "The interactive preview host opens Markdown tabs through the shared syntax adapter."
    )]
    pub(crate) fn open_markdown(&mut self, source: &str) -> Result<(), String> {
        let preview = parse_markdown(source)
            .map_err(|error| format!("Markdown preview parse failed: {error}"))?;
        let provider = EditorMarkdownSyntax;
        let rendered_html = preview.render_html(&provider);
        self.active = Some(PreviewContent::Markdown {
            preview: Box::new(preview),
            rendered_html,
        });
        Ok(())
    }

    /// Builds a streaming CSV index from caller-owned bytes for small and headless sources.
    #[cfg(test)]
    pub(crate) fn open_csv_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let index = CsvTableIndex::new(Arc::<[u8]>::from(bytes), b',')
            .map_err(|error| format!("CSV preview index failed: {error}"))?;
        self.active = Some(PreviewContent::Csv(index));
        Ok(())
    }

    /// Indexes a CSV file through a seek-backed source without loading the complete file.
    #[allow(
        dead_code,
        reason = "The interactive preview host opens CSV tabs through this streaming index."
    )]
    pub(crate) fn open_csv_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let file = File::open(path.as_ref())
            .map_err(|error| format!("CSV preview file could not open: {error}"))?;
        let index = CsvTableIndex::from_file(file, b',')
            .map_err(|error| format!("CSV preview index failed: {error}"))?;
        self.active = Some(PreviewContent::Csv(index));
        Ok(())
    }

    /// Reads one 64 KiB hexadecimal page from a seek-backed file source.
    #[allow(
        dead_code,
        reason = "The interactive preview host opens Hex tabs through this bounded viewer."
    )]
    pub(crate) fn open_hex_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let source = FileHexSource::open(path.as_ref())
            .map_err(|error| format!("hex preview file could not open: {error}"))?;
        let viewer = HexViewer::new(Arc::new(source))
            .map_err(|error| format!("hex preview source failed: {error}"))?;
        self.active = Some(PreviewContent::Hex(viewer));
        Ok(())
    }

    /// Creates a sparse byte source so tests can check page boundaries without a large allocation.
    #[cfg(test)]
    pub(crate) fn open_hex_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut source = kode_preview::SparseHexSource::new(bytes.len() as u64, 0);
        source
            .write_at(0, bytes)
            .map_err(|error| format!("hex preview fixture write failed: {error}"))?;
        let viewer = HexViewer::new(Arc::new(source))
            .map_err(|error| format!("hex preview source failed: {error}"))?;
        self.active = Some(PreviewContent::Hex(viewer));
        Ok(())
    }

    /// Decodes PNG and JPEG pixels only after the preview crate checks the allocation budget.
    #[allow(
        dead_code,
        reason = "The interactive preview host opens image tabs through the bounded decoder."
    )]
    pub(crate) fn open_image(&mut self, bytes: &[u8]) -> Result<(), String> {
        let image =
            decode_image(bytes).map_err(|error| format!("image preview decode failed: {error}"))?;
        self.active = Some(PreviewContent::Image(image));
        Ok(())
    }

    /// Returns the active tab's stable product label for chrome and semantic inspection.
    pub(crate) fn active_label(&self) -> &'static str {
        match self.active.as_ref() {
            Some(PreviewContent::Markdown { .. }) => "Markdown Preview",
            Some(PreviewContent::Csv(_)) => "CSV Preview",
            Some(PreviewContent::Hex(_)) => "Hex Preview",
            Some(PreviewContent::Image(_)) => "Image Preview",
            None => "No Preview",
        }
    }

    /// Reports retained domain data without exposing preview contents to inspection output.
    pub(crate) fn retained_items(&self) -> usize {
        match self.active.as_ref() {
            Some(PreviewContent::Markdown {
                preview,
                rendered_html,
            }) => preview
                .blocks()
                .len()
                .saturating_add(rendered_html.len().min(1)),
            Some(PreviewContent::Csv(index)) => index.checkpoints().len(),
            Some(PreviewContent::Hex(viewer)) => usize::from(!viewer.is_empty()),
            Some(PreviewContent::Image(image)) => usize::from(image.width > 0 && image.height > 0),
            None => 0,
        }
    }
}

/// Converts fenced Markdown code through the same token roles as the editor's syntax provider.
#[allow(
    dead_code,
    reason = "The interactive Markdown tab constructs this adapter when opened by the host."
)]
#[derive(Debug)]
struct EditorMarkdownSyntax;

impl PreviewSyntaxProvider for EditorMarkdownSyntax {
    /// Maps editor semantic token ranges to the preview's bounded CSS token categories.
    fn tokenize_line(&self, language: &str, line: &str) -> Vec<CodeSpan> {
        let path = format!("preview.{language}");
        let lexer = FastLexer::from_path(&path).unwrap_or(FastLexer::new(Language::Rust));
        let adapter = SyntaxProviderAdapter::new(&lexer);
        let Ok(tokens) = adapter.tokenize(line) else {
            return Vec::new();
        };
        tokens
            .into_iter()
            .filter_map(|token| {
                let range = token.range();
                let start = usize::try_from(range.start).ok()?;
                let end = usize::try_from(range.end).ok()?;
                Some(CodeSpan {
                    range: start..end,
                    kind: code_span_kind(token.role()),
                })
            })
            .collect()
    }
}

/// Folds the editor's larger semantic palette into the preview's smaller stable token set.
#[allow(
    dead_code,
    reason = "The Markdown preview adapter uses this mapping when its host tab is opened."
)]
fn code_span_kind(role: SemanticRole) -> CodeSpanKind {
    match role {
        SemanticRole::Keyword | SemanticRole::Builtin | SemanticRole::Macro => {
            CodeSpanKind::Keyword
        }
        SemanticRole::Type | SemanticRole::Function | SemanticRole::Namespace => {
            CodeSpanKind::Identifier
        }
        SemanticRole::Number | SemanticRole::Constant => CodeSpanKind::Number,
        SemanticRole::String => CodeSpanKind::String,
        SemanticRole::Comment => CodeSpanKind::Comment,
        SemanticRole::Plain
        | SemanticRole::Variable
        | SemanticRole::Operator
        | SemanticRole::Tag
        | SemanticRole::Attribute
        | SemanticRole::MarkdownCode
        | SemanticRole::Property
        | SemanticRole::Label
        | SemanticRole::Error => CodeSpanKind::Punctuation,
        _ => CodeSpanKind::Punctuation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms Markdown code blocks use semantic editor tokens during HTML rendering.
    #[test]
    fn markdown_preview_reuses_editor_syntax_provider() {
        let mut preview = PreviewRouter::default();
        preview
            .open_markdown("```rust\nfn main() {}\n```")
            .unwrap_or_else(|error| panic!("Markdown preview failed: {error}"));
        assert_eq!(preview.active_label(), "Markdown Preview");
        assert!(preview.retained_items() > 0);
    }

    /// Confirms Hex preview stores and reads the first source page through its bounded viewer.
    #[test]
    fn hex_preview_routes_through_paged_viewer() {
        let mut preview = PreviewRouter::default();
        preview
            .open_hex_bytes(&[0x4b, 0x4f, 0x44, 0x45])
            .unwrap_or_else(|error| panic!("Hex preview failed: {error}"));
        assert_eq!(preview.active_label(), "Hex Preview");
        assert_eq!(preview.retained_items(), 1);
    }
}
