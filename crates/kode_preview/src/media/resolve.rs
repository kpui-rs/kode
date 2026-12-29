// @author kongweiguang

//! Workspace-rooted path resolution and traversal guards for local Markdown images and links.

use std::fs;
use std::path::{Component, Path, PathBuf};

use super::{DecodedImage, MediaError, SvgPrimitive, SvgValidation, decode_image, extract_svg_primitives, validate_svg};

/// Maximum local image file size loaded directly by Markdown preview (`16 MiB`).
pub const MAX_LOCAL_IMAGE_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum local SVG file size validated directly by Markdown preview (`2 MiB`).
pub const MAX_LOCAL_SVG_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Failure returned when resolving a relative Markdown image or document target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalPathError {
    /// Target was empty or contained invalid characters (such as NUL bytes).
    EmptyOrInvalid,
    /// Remote or non-file scheme (`http://`, `https://`, `data:`, `file://`) is rejected.
    RemoteOrUnsupportedScheme,
    /// Relative traversal (`..`) or absolute path attempted to escape the workspace root.
    EscapesWorkspace,
}

/// Decoded local asset ready for inline Markdown preview rendering.
#[derive(Clone, Debug, PartialEq)]
pub enum DecodedLocalAsset {
    /// Raster PNG/JPEG/BMP/ICO pixel buffer.
    Raster(DecodedImage),
    /// Validated offline SVG summary and extracted primitives.
    Svg {
        validation: SvgValidation,
        primitives: Vec<SvgPrimitive>,
    },
}

/// Resolves a relative image source strictly within `workspace_root`.
///
/// Both logical path normalization and (when the target exists on disk) filesystem
/// canonicalization enforce the workspace boundary so `..` segments or symlinks cannot leak
/// arbitrary host files into the preview pane.
pub fn resolve_local_image_path(
    workspace_root: &Path,
    markdown_dir: &Path,
    src: &str,
) -> Result<PathBuf, LocalPathError> {
    let trimmed = src.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(LocalPathError::EmptyOrInvalid);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:")
        || lower.starts_with("file:")
    {
        return Err(LocalPathError::RemoteOrUnsupportedScheme);
    }
    let clean = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let candidate = if Path::new(clean).is_absolute() {
        PathBuf::from(clean)
    } else {
        markdown_dir.join(clean)
    };
    let norm_root = normalize_lexical(workspace_root);
    let norm_cand = normalize_lexical(&candidate);
    if !norm_cand.starts_with(&norm_root) {
        return Err(LocalPathError::EscapesWorkspace);
    }
    if norm_cand.exists()
        && let (Ok(canon_root), Ok(canon_cand)) =
            (fs::canonicalize(workspace_root), fs::canonicalize(&norm_cand))
    {
        if !canon_cand.starts_with(&canon_root) {
            return Err(LocalPathError::EscapesWorkspace);
        }
        return Ok(canon_cand);
    }
    Ok(norm_cand)
}

/// Resolves a relative Markdown file link to `(workspace_relative_posix_path, optional_anchor)`.
///
/// Strips against the canonicalized workspace root when available so Windows verbatim `\\?\`
/// prefixes returned by [`fs::canonicalize`] never break relative path extraction on real files.
#[must_use]
pub fn resolve_local_markdown_link(
    workspace_root: &Path,
    markdown_dir: &Path,
    href: &str,
) -> Option<(String, Option<String>)> {
    let (path_part, anchor) = match href.trim().split_once('#') {
        Some((p, a)) if !a.is_empty() => (p, Some(a.to_owned())),
        Some((p, _)) => (p, None),
        None => (href.trim(), None),
    };
    if path_part.is_empty() {
        return None;
    }
    let resolved = resolve_local_image_path(workspace_root, markdown_dir, path_part).ok()?;
    let norm_root = normalize_lexical(workspace_root);
    let rel = fs::canonicalize(workspace_root)
        .ok()
        .and_then(|canon_root| resolved.strip_prefix(&canon_root).ok())
        .or_else(|| resolved.strip_prefix(&norm_root).ok())?;
    let posix = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    (!posix.is_empty()).then_some((posix, anchor))
}

/// Reads and decodes a bounded local raster image or SVG file from disk.
pub fn decode_local_image_file(path: &Path) -> Result<DecodedLocalAsset, MediaError> {
    let meta = fs::metadata(path).map_err(|_| MediaError::UnsupportedOrCorruptImage)?;
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        if meta.len() > MAX_LOCAL_SVG_FILE_BYTES {
            return Err(MediaError::SvgComplexityExceeded);
        }
        let text = fs::read_to_string(path).map_err(|_| MediaError::InvalidSvg)?;
        let validation = validate_svg(&text)?;
        let primitives = extract_svg_primitives(&text).unwrap_or_default();
        return Ok(DecodedLocalAsset::Svg {
            validation,
            primitives,
        });
    }
    if meta.len() > MAX_LOCAL_IMAGE_FILE_BYTES {
        return Err(MediaError::ImageBudgetExceeded);
    }
    let bytes = fs::read(path).map_err(|_| MediaError::UnsupportedOrCorruptImage)?;
    decode_image(&bytes).map(DecodedLocalAsset::Raster)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
