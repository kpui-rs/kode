// @author kongweiguang

//! Bounded structural validation for untrusted offline SVG text.

use crate::{MAX_SVG_NODES_AND_PATHS, MediaError};

const MAX_SVG_DEPTH: usize = 128;

/// Counts accepted SVG elements, path elements, and maximum nesting depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgValidation {
    /// Number of opening element nodes.
    pub nodes: usize,
    /// Number of path elements, included again in the combined budget.
    pub paths: usize,
    /// Greatest element nesting depth encountered.
    pub max_depth: usize,
}

/// Validates SVG tag structure, nesting, script policy, remote URL policy, and complexity.
pub fn validate_svg(svg: &str) -> Result<SvgValidation, MediaError> {
    let bytes = svg.as_bytes();
    if contains_ascii_case_insensitive(bytes, b"http://")
        || contains_ascii_case_insensitive(bytes, b"https://")
    {
        return Err(MediaError::ExternalSvgUrl);
    }
    if contains_ascii_case_insensitive(bytes, b"<!entity")
        || contains_ascii_case_insensitive(bytes, b"<!doctype")
    {
        return Err(MediaError::InvalidSvg);
    }
    let mut state = SvgState::default();
    let mut cursor = 0_usize;
    while cursor < bytes.len() {
        if bytes[cursor] != b'<' {
            cursor += 1;
            continue;
        }
        if starts_with_at(bytes, cursor, b"<!--") {
            cursor = find_sequence(bytes, cursor + 4, b"-->")
                .map(|end| end + 3)
                .ok_or(MediaError::InvalidSvg)?;
            continue;
        }
        let end = find_tag_end(bytes, cursor + 1).ok_or(MediaError::InvalidSvg)?;
        let tag = trim_ascii(bytes.get(cursor + 1..end).ok_or(MediaError::InvalidSvg)?);
        state.process_tag(tag)?;
        cursor = end + 1;
    }
    state.finish()
}

#[derive(Default)]
struct SvgState {
    stack: Vec<Vec<u8>>,
    nodes: usize,
    paths: usize,
    max_depth: usize,
    root_seen: bool,
}

impl SvgState {
    /// Validates and records one already bounded element tag.
    fn process_tag(&mut self, tag: &[u8]) -> Result<(), MediaError> {
        if tag.is_empty() || tag[0] == b'!' || tag[0] == b'?' {
            return Ok(());
        }
        if tag[0] == b'/' {
            let closing = trim_ascii(&tag[1..]);
            let name = tag_name(closing);
            if name.is_empty()
                || !trim_ascii(closing.get(name.len()..).unwrap_or_default()).is_empty()
            {
                return Err(MediaError::InvalidSvg);
            }
            let Some(open_name) = self.stack.pop() else {
                return Err(MediaError::InvalidSvg);
            };
            return if open_name.eq_ignore_ascii_case(name) {
                Ok(())
            } else {
                Err(MediaError::InvalidSvg)
            };
        }
        let name = tag_name(tag);
        if name.is_empty() {
            return Err(MediaError::InvalidSvg);
        }
        if self.stack.is_empty() {
            if self.root_seen || !name.eq_ignore_ascii_case(b"svg") {
                return Err(MediaError::InvalidSvg);
            }
            self.root_seen = true;
        }
        if name.eq_ignore_ascii_case(b"script") {
            return Err(MediaError::SvgScript);
        }
        self.nodes = self.nodes.saturating_add(1);
        if name.eq_ignore_ascii_case(b"path") {
            self.paths = self.paths.saturating_add(1);
        }
        if self.nodes.saturating_add(self.paths) > MAX_SVG_NODES_AND_PATHS {
            return Err(MediaError::SvgComplexityExceeded);
        }
        if !is_self_closing(tag) {
            self.stack.push(name.to_ascii_lowercase());
            self.max_depth = self.max_depth.max(self.stack.len());
            if self.stack.len() > MAX_SVG_DEPTH {
                return Err(MediaError::SvgNestingExceeded);
            }
        }
        Ok(())
    }

    /// Closes validation only after exactly one well-formed SVG root.
    fn finish(self) -> Result<SvgValidation, MediaError> {
        if !self.root_seen || !self.stack.is_empty() {
            return Err(MediaError::InvalidSvg);
        }
        Ok(SvgValidation {
            nodes: self.nodes,
            paths: self.paths,
            max_depth: self.max_depth,
        })
    }
}

/// Finds one closing angle bracket without treating quoted attribute values as markup.
fn find_tag_end(bytes: &[u8], mut cursor: usize) -> Option<usize> {
    let mut quote = None;
    while let Some(byte) = bytes.get(cursor).copied() {
        if let Some(active_quote) = quote {
            if byte == active_quote {
                quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(cursor);
        }
        cursor += 1;
    }
    None
}

/// Returns the element name prefix from one already bounded tag body.
fn tag_name(tag: &[u8]) -> &[u8] {
    let end = tag
        .iter()
        .position(|byte| byte.is_ascii_whitespace() || *byte == b'/' || *byte == b'>')
        .unwrap_or(tag.len());
    tag.get(..end).unwrap_or_default()
}

/// Checks whether a tag body ends with an XML self-closing slash.
fn is_self_closing(tag: &[u8]) -> bool {
    tag.iter()
        .rev()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace())
        == Some(b'/')
}

/// Trims ASCII whitespace from both ends of one byte slice.
fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(u8::is_ascii_whitespace) {
        bytes = bytes.get(1..).unwrap_or_default();
    }
    while bytes.last().is_some_and(u8::is_ascii_whitespace) {
        bytes = bytes
            .get(..bytes.len().saturating_sub(1))
            .unwrap_or_default();
    }
    bytes
}

/// One lightweight SVG drawable primitive extracted after [`validate_svg`] succeeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgPrimitive {
    /// A `<path d="...">` element.
    Path { d: String },
    /// A `<rect>` element with raw geometry attributes.
    Rect { raw: String },
    /// A `<circle>` or `<ellipse>` element.
    Circle { raw: String },
    /// A `<line>` or `<polyline>` element.
    Line { raw: String },
}

/// Extracts bounded drawable primitives from an already validated SVG document.
pub fn extract_svg_primitives(svg: &str) -> Result<Vec<SvgPrimitive>, MediaError> {
    let _ = validate_svg(svg)?;
    let bytes = svg.as_bytes();
    let mut out = Vec::new();
    let mut cursor = 0_usize;
    while cursor < bytes.len() && out.len() < MAX_SVG_NODES_AND_PATHS {
        if bytes[cursor] != b'<' {
            cursor += 1;
            continue;
        }
        let Some(end) = find_tag_end(bytes, cursor + 1) else {
            break;
        };
        if let Some(tag_bytes) = bytes.get(cursor + 1..end) {
            let trimmed = trim_ascii(tag_bytes);
            let name = tag_name(trimmed);
            let text = std::str::from_utf8(trimmed).unwrap_or_default();
            if name.eq_ignore_ascii_case(b"path") {
                out.push(SvgPrimitive::Path { d: text.to_owned() });
            } else if name.eq_ignore_ascii_case(b"rect") {
                out.push(SvgPrimitive::Rect {
                    raw: text.to_owned(),
                });
            } else if name.eq_ignore_ascii_case(b"circle")
                || name.eq_ignore_ascii_case(b"ellipse")
            {
                out.push(SvgPrimitive::Circle {
                    raw: text.to_owned(),
                });
            } else if name.eq_ignore_ascii_case(b"line")
                || name.eq_ignore_ascii_case(b"polyline")
            {
                out.push(SvgPrimitive::Line {
                    raw: text.to_owned(),
                });
            }
        }
        cursor = end + 1;
    }
    Ok(out)
}

/// Finds a literal byte sequence starting at one checked offset.
fn find_sequence(bytes: &[u8], start: usize, needle: &[u8]) -> Option<usize> {
    bytes
        .get(start..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| start + offset)
}

/// Checks a byte prefix without slicing past the input.
fn starts_with_at(bytes: &[u8], offset: usize, needle: &[u8]) -> bool {
    bytes.get(offset..offset.saturating_add(needle.len())) == Some(needle)
}

/// Finds one ASCII case-insensitive byte substring without allocating a lowercase copy.
fn contains_ascii_case_insensitive(bytes: &[u8], needle: &[u8]) -> bool {
    bytes
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}
