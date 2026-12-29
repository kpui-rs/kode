// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded local image and SVG asset resolver/cache for inline Markdown preview rendering.

use std::collections::BTreeMap;
use std::path::Path;

use kode_preview::{
    DecodedLocalAsset, RichMarkdownBlock, RichMarkdownDoc, SvgValidation, decode_local_image_file,
    resolve_local_image_path,
};
use kpui::prelude::ImageUpdate;
use kpui::types::{AssetKey, BitmapFormat, ImageKey, ScopeId};

use super::helpers::straight_to_premul_rgba;

/// Maximum distinct local images decoded per Markdown preview document.
const MAX_CACHED_MARKDOWN_IMAGES: usize = 24;

/// Tracks decoded inline Markdown assets and pending `SpritePool` upload deltas.
#[derive(Debug, Default)]
pub(super) struct LocalMarkdownAssets {
    raster_keys: BTreeMap<String, ImageKey>,
    svg_meta: BTreeMap<String, SvgValidation>,
    pending_uploads: Vec<(ImageKey, u32, u32, Vec<u8>)>,
    uploaded_keys: Vec<ImageKey>,
    image_gen: u32,
}

impl LocalMarkdownAssets {
    /// Resolves and decodes relative PNG/JPEG/BMP/ICO/SVG images referenced in `doc`.
    pub(super) fn refresh_for_doc(&mut self, doc: &RichMarkdownDoc, markdown_path: Option<&Path>) {
        self.clear();
        let Some(md_path) = markdown_path else {
            return;
        };
        let Some(md_dir) = md_path.parent() else {
            return;
        };
        // Walk up to the nearest directory containing a marker or default to the Markdown dir.
        let workspace_root = md_path
            .ancestors()
            .find(|dir| dir.join(".git").exists() || dir.join("Cargo.toml").exists())
            .unwrap_or(md_dir);
        for block in &doc.blocks {
            if self.raster_keys.len() + self.svg_meta.len() >= MAX_CACHED_MARKDOWN_IMAGES {
                break;
            }
            let RichMarkdownBlock::Image { src, .. } = block else {
                continue;
            };
            if self.raster_keys.contains_key(src) || self.svg_meta.contains_key(src) {
                continue;
            }
            let Ok(resolved) = resolve_local_image_path(workspace_root, md_dir, src) else {
                continue;
            };
            let Ok(asset) = decode_local_image_file(&resolved) else {
                continue;
            };
            match asset {
                DecodedLocalAsset::Raster(decoded) => {
                    let premul = straight_to_premul_rgba(&decoded.rgba);
                    self.image_gen = self.image_gen.wrapping_add(1).max(1);
                    let key = ImageKey::new(
                        AssetKey::from_content(&premul),
                        ScopeId::from_raw(1),
                        decoded.width,
                        decoded.height,
                        BitmapFormat::Rgba8Premul,
                        self.image_gen,
                    );
                    self.raster_keys.insert(src.clone(), key);
                    self.pending_uploads
                        .push((key, decoded.width, decoded.height, premul));
                }
                DecodedLocalAsset::Svg { validation, .. } => {
                    self.svg_meta.insert(src.clone(), validation);
                }
            }
        }
    }

    /// Returns a cloned map of resolved raster sprite keys for snapshot emission.
    pub(super) fn raster_map(&self) -> BTreeMap<String, ImageKey> {
        self.raster_keys.clone()
    }

    /// Returns a cloned map of validated local SVG summaries for snapshot emission.
    pub(super) fn svg_map(&self) -> BTreeMap<String, SvgValidation> {
        self.svg_meta.clone()
    }

    /// Drains incremental `ImageUpdate` commands syncing Markdown sprites with KPUI.
    pub(super) fn drain_updates(&mut self) -> Vec<ImageUpdate> {
        let mut updates = Vec::new();
        let active: Vec<ImageKey> = self.raster_keys.values().copied().collect();
        self.uploaded_keys.retain(|old| {
            if active.contains(old) {
                true
            } else {
                updates.push(ImageUpdate::release(*old));
                false
            }
        });
        for (key, w, h, rgba) in self.pending_uploads.drain(..) {
            if !self.uploaded_keys.contains(&key) {
                updates.push(ImageUpdate::upsert(key, w, h, rgba));
                self.uploaded_keys.push(key);
            }
        }
        updates
    }

    /// Drops decoded image metadata and queues release of uploaded sprites on next drain.
    pub(super) fn clear(&mut self) {
        self.raster_keys.clear();
        self.svg_meta.clear();
        self.pending_uploads.clear();
    }
}
