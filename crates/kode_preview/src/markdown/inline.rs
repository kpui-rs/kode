// @author kongweiguang

//! Structured GFM inline spans, link classification, heading slugs, and table alignments.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// Bold emphasis style flag on [`InlineSpan`].
pub const INLINE_BOLD: u16 = 1 << 0;
/// Italic emphasis style flag on [`InlineSpan`].
pub const INLINE_ITALIC: u16 = 1 << 1;
/// GFM strikethrough style flag on [`InlineSpan`].
pub const INLINE_STRIKE: u16 = 1 << 2;
/// Inline code span flag on [`InlineSpan`].
pub const INLINE_CODE: u16 = 1 << 3;
/// Clickable hyperlink flag on [`InlineSpan`]; `link_index` points into [`RichInline::links`].
pub const INLINE_LINK: u16 = 1 << 4;
/// Inline image marker flag on [`InlineSpan`]; `image_index` points into [`RichInline::images`].
pub const INLINE_IMAGE: u16 = 1 << 5;

/// Semantic target category for a clickable Markdown hyperlink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// Remote `http://`, `https://`, or `mailto:` destination.
    External,
    /// Same-document heading or footnote anchor (`#slug`).
    Anchor,
    /// Workspace-relative file link (for example `./guide.md` or `docs/a.md#sec`).
    LocalFile,
}

/// One parsed hyperlink target attached to an [`InlineSpan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineLink {
    /// Raw link destination string from Markdown source.
    pub url: String,
    /// Optional tooltip title (`[text](url "title")`).
    pub title: Option<String>,
    /// Classified destination kind driving click routing.
    pub kind: LinkKind,
}

impl InlineLink {
    /// Classifies a Markdown URL destination without panicking on empty strings.
    #[must_use]
    pub fn classify(url: &str) -> LinkKind {
        let trimmed = url.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:")
        {
            LinkKind::External
        } else if trimmed.starts_with('#') {
            LinkKind::Anchor
        } else {
            LinkKind::LocalFile
        }
    }

    /// Splits a relative local link into `(path_part, optional_anchor_slug)`.
    #[must_use]
    pub fn split_local_target(&self) -> (&str, Option<&str>) {
        match self.url.split_once('#') {
            Some((path, anchor)) if !anchor.is_empty() => (path, Some(anchor)),
            Some((path, _)) => (path, None),
            None => (self.url.as_str(), None),
        }
    }
}

/// One parsed inline image reference (`![alt](src)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineImageRef {
    /// Alternative text shown when loading fails or inside compact badge labels.
    pub alt: String,
    /// Raw image path or URL from Markdown source.
    pub src: String,
}

/// One contiguous styled byte span within [`RichInline::text`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    /// Inclusive UTF-8 start byte offset inside [`RichInline::text`].
    pub start: usize,
    /// Exclusive UTF-8 end byte offset inside [`RichInline::text`].
    pub end: usize,
    /// Bitwise combination of `INLINE_*` flags.
    pub flags: u16,
    /// Index into [`RichInline::links`] when `flags & INLINE_LINK != 0`.
    pub link_index: Option<u16>,
    /// Index into [`RichInline::images`] when `flags & INLINE_IMAGE != 0`.
    pub image_index: Option<u16>,
}

impl InlineSpan {
    /// Returns whether the given `INLINE_*` flag is active on this span.
    #[must_use]
    pub const fn has(self, flag: u16) -> bool {
        self.flags & flag != 0
    }
}

/// Flattened display text paired with non-overlapping rich inline spans and link metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichInline {
    /// Plain display text with Markdown syntax delimiters removed.
    pub text: String,
    /// Ordered, UTF-8-aligned style spans covering styled slices of `text`.
    pub spans: Vec<InlineSpan>,
    /// Deduplicated hyperlink targets referenced by [`InlineSpan::link_index`].
    pub links: Vec<InlineLink>,
    /// Inline image references referenced by [`InlineSpan::image_index`].
    pub images: Vec<InlineImageRef>,
}

impl RichInline {
    /// Builds a plain unstyled inline run without running the Markdown parser.
    #[must_use]
    pub fn plain(text: String) -> Self {
        Self {
            text,
            spans: Vec::new(),
            links: Vec::new(),
            images: Vec::new(),
        }
    }

    /// Returns the first hyperlink target contained in this inline sequence, if any.
    #[must_use]
    pub fn primary_link(&self) -> Option<&InlineLink> {
        self.links.first()
    }

    /// Appends plain text under the specified flags and optional link/image indices.
    fn push(&mut self, segment: &str, flags: u16, link_index: Option<u16>, image_index: Option<u16>) {
        if segment.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(segment);
        let end = self.text.len();
        if flags == 0 {
            return;
        }
        if let Some(last) = self.spans.last_mut()
            && last.end == start
            && last.flags == flags
            && last.link_index == link_index
            && last.image_index == image_index
        {
            last.end = end;
        } else {
            self.spans.push(InlineSpan {
                start,
                end,
                flags,
                link_index,
                image_index,
            });
        }
    }
}

/// Column alignment parsed from a GFM table separator row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableColumnAlign {
    /// Left-aligned column (default when no colons are specified).
    #[default]
    Left,
    /// Center-aligned column (`:---:`).
    Center,
    /// Right-aligned column (`---:`).
    Right,
}

/// Parses one GFM separator cell (`:---`, `:---:`, `---:`, `---`) into column alignment.
#[must_use]
pub fn parse_table_alignment(cell: &str) -> TableColumnAlign {
    let trimmed = cell.trim();
    let left = trimmed.starts_with(':');
    let right = trimmed.ends_with(':');
    match (left, right) {
        (true, true) => TableColumnAlign::Center,
        (false, true) => TableColumnAlign::Right,
        _ => TableColumnAlign::Left,
    }
}

/// Generates a stable GitHub-style heading anchor slug preserving Unicode word characters.
#[must_use]
pub fn heading_slug(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    let mut last_dash = false;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
            last_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !slug.is_empty() && !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

#[derive(Clone, Copy, Debug, Default)]
struct ActiveStyle {
    flags: u16,
    link_index: Option<u16>,
}

/// Parses inline Markdown syntax via `pulldown-cmark` while retaining structured style spans.
///
/// Using the real `CommonMark` parser ensures nested bold/italic, escaped delimiters, inline
/// code spans containing `*`/`_`, strikethrough, and badge links (`[![alt](img)](url)`)
/// remain accurate without fragile regex stripping.
#[must_use]
pub fn parse_inline(raw: &str) -> RichInline {
    let mut out = RichInline::default();
    let mut stack: Vec<ActiveStyle> = vec![ActiveStyle::default()];
    let mut image_capture: Option<(String, String)> = None;
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;

    for event in Parser::new_ext(raw, options) {
        match event {
            Event::Start(Tag::Strong) => push_flag(&mut stack, INLINE_BOLD),
            Event::Start(Tag::Emphasis) => push_flag(&mut stack, INLINE_ITALIC),
            Event::Start(Tag::Strikethrough) => push_flag(&mut stack, INLINE_STRIKE),
            Event::Start(Tag::Link {
                dest_url, title, ..
            }) => {
                let idx = push_link(&mut out, &dest_url, &title);
                let mut next = current_style(&stack);
                next.flags |= INLINE_LINK;
                next.link_index = idx;
                stack.push(next);
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                image_capture = Some((String::new(), dest_url.to_string()));
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link)
                if stack.len() > 1 =>
            {
                stack.pop();
            }
            Event::End(TagEnd::Image) => {
                if let Some((alt, src)) = image_capture.take() {
                    let img_idx = u16::try_from(out.images.len()).ok();
                    let label = if alt.is_empty() {
                        "[image]".to_owned()
                    } else {
                        format!("[{alt}]")
                    };
                    out.images.push(InlineImageRef { alt, src });
                    let st = current_style(&stack);
                    out.push(&label, st.flags | INLINE_IMAGE, st.link_index, img_idx);
                }
            }
            Event::Code(code) => {
                if let Some((alt, _)) = image_capture.as_mut() {
                    alt.push_str(&code);
                } else {
                    let st = current_style(&stack);
                    out.push(&code, st.flags | INLINE_CODE, st.link_index, None);
                }
            }
            Event::Text(text) => {
                if let Some((alt, _)) = image_capture.as_mut() {
                    alt.push_str(&text);
                } else {
                    let st = current_style(&stack);
                    out.push(&text, st.flags, st.link_index, None);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((alt, _)) = image_capture.as_mut() {
                    alt.push(' ');
                } else {
                    let st = current_style(&stack);
                    out.push(" ", st.flags, st.link_index, None);
                }
            }
            Event::FootnoteReference(label) => {
                let st = current_style(&stack);
                let marker = format!("[^{label}]");
                out.push(&marker, st.flags | INLINE_CODE, st.link_index, None);
            }
            _ => {}
        }
    }
    out
}

/// Splits a Markdown inline run at byte boundaries while clamping spans cleanly to each chunk.
///
/// Keeping chunked spans UTF-8-safe preserves rich styling even for long CJK paragraphs
/// split to honor KPUI's per-slot byte budget.
#[must_use]
pub fn slice_rich_inline(inline: &RichInline, byte_start: usize, byte_end: usize) -> RichInline {
    let len = inline.text.len();
    let start = byte_start.min(len);
    let end = byte_end.min(len).max(start);
    let Some(text_slice) = inline.text.get(start..end) else {
        return RichInline::default();
    };
    let mut spans = Vec::new();
    for span in &inline.spans {
        if span.end <= start || span.start >= end {
            continue;
        }
        let s = span.start.max(start) - start;
        let e = span.end.min(end) - start;
        if s < e && text_slice.is_char_boundary(s) && text_slice.is_char_boundary(e) {
            spans.push(InlineSpan {
                start: s,
                end: e,
                flags: span.flags,
                link_index: span.link_index,
                image_index: span.image_index,
            });
        }
    }
    RichInline {
        text: text_slice.to_owned(),
        spans,
        links: inline.links.clone(),
        images: inline.images.clone(),
    }
}

fn current_style(stack: &[ActiveStyle]) -> ActiveStyle {
    stack.last().copied().unwrap_or_default()
}

fn push_flag(stack: &mut Vec<ActiveStyle>, flag: u16) {
    let mut next = current_style(stack);
    next.flags |= flag;
    stack.push(next);
}

fn push_link(out: &mut RichInline, dest_url: &str, title: &str) -> Option<u16> {
    let idx = u16::try_from(out.links.len()).ok()?;
    let title_opt = (!title.is_empty()).then(|| title.to_owned());
    out.links.push(InlineLink {
        url: dest_url.to_owned(),
        title: title_opt,
        kind: InlineLink::classify(dest_url),
    });
    Some(idx)
}
