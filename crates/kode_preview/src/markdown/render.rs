// @author kongweiguang

//! `CommonMark` HTML rendering with line-level syntax spans injected at code fences.

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd, html};

use super::{CodeSpan, CodeSpanKind, PreviewSyntaxProvider};

/// Renders `CommonMark` structures and inserts escaped syntax spans into fenced code blocks.
#[must_use]
pub fn render_markdown_html(source: &str, provider: &dyn PreviewSyntaxProvider) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES;
    let mut events = Vec::new();
    let mut code_capture: Option<CodeCapture> = None;
    for (event, _) in Parser::new_ext(source, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_ascii_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                code_capture = Some(CodeCapture {
                    language,
                    text: String::new(),
                });
                events.push(Event::Start(Tag::CodeBlock(kind)));
            }
            Event::Text(text) if code_capture.is_some() => {
                if let Some(capture) = code_capture.as_mut() {
                    capture.text.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) if code_capture.is_some() => {
                if let Some(capture) = code_capture.take() {
                    let html = highlighted_code(&capture.language, &capture.text, provider);
                    events.push(Event::Html(CowStr::from(html)));
                }
                events.push(Event::End(TagEnd::CodeBlock));
            }
            other => events.push(other),
        }
    }
    let mut output = String::new();
    html::push_html(&mut output, events.into_iter());
    output
}

#[derive(Debug)]
struct CodeCapture {
    language: String,
    text: String,
}

/// Builds safe HTML for code lines while checking every provider span boundary.
fn highlighted_code(language: &str, code: &str, provider: &dyn PreviewSyntaxProvider) -> String {
    let mut output = String::new();
    for raw_line in code.split_inclusive('\n') {
        let line = raw_line
            .strip_suffix('\n')
            .unwrap_or(raw_line)
            .strip_suffix('\r')
            .unwrap_or(raw_line.strip_suffix('\n').unwrap_or(raw_line));
        let mut spans = provider.tokenize_line(language, line);
        spans.sort_by_key(|span| (span.range.start, span.range.end));
        append_highlighted_line(&mut output, line, &spans);
        if raw_line.ends_with('\n') {
            output.push('\n');
        }
    }
    output
}

/// Escapes plain source and safely wraps valid, non-overlapping provider spans.
fn append_highlighted_line(output: &mut String, line: &str, spans: &[CodeSpan]) {
    let mut cursor = 0_usize;
    for span in spans {
        if span.range.start < cursor
            || span.range.end > line.len()
            || line.get(span.range.clone()).is_none()
        {
            continue;
        }
        if let Some(prefix) = line.get(cursor..span.range.start) {
            escape_html(output, prefix);
        }
        output.push_str("<span class=\"");
        output.push_str(span_class(span.kind));
        output.push_str("\">");
        if let Some(token) = line.get(span.range.clone()) {
            escape_html(output, token);
        }
        output.push_str("</span>");
        cursor = span.range.end;
    }
    if let Some(suffix) = line.get(cursor..) {
        escape_html(output, suffix);
    }
}

/// Returns a stable CSS class for one syntax category.
fn span_class(kind: CodeSpanKind) -> &'static str {
    match kind {
        CodeSpanKind::Keyword => "syntax-keyword",
        CodeSpanKind::Identifier => "syntax-identifier",
        CodeSpanKind::Number => "syntax-number",
        CodeSpanKind::String => "syntax-string",
        CodeSpanKind::Comment => "syntax-comment",
        CodeSpanKind::Punctuation => "syntax-punctuation",
    }
}

/// Escapes text nodes without allowing token content to become markup.
fn escape_html(output: &mut String, text: &str) {
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            other => output.push(other),
        }
    }
}
