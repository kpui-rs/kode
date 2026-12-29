// @author kongweiguang
#![deny(unsafe_code)]

//! Flat-vector `ExpUI`-style icons for source languages and markup formats.
//!
//! Each emblem sits centered inside a `16x16` viewBox with ~2px optical margin and no
//! bulky background document sheet rectangle, keeping Explorer and Tab strips crisp.

use kpui::render::{IconLayer, LayeredIconDescriptor};

use super::builder::{descriptor, fcircle, frect, poly, scircle, seg, srect};
use super::file_icons::FileIconKind;
use super::palette::IconPalette;

/// Resolves a language/markup descriptor, returning `None` for non-language kinds.
pub(super) fn language_descriptor(
    palette: &IconPalette,
    kind: FileIconKind,
) -> Option<LayeredIconDescriptor> {
    let layers = systems_layers(palette, kind)
        .or_else(|| data_doc_layers(palette, kind))
        .or_else(|| scripting_layers(palette, kind))
        .or_else(|| markup_layers(palette, kind))
        .or_else(|| misc_language_layers(palette, kind))?;
    Some(descriptor(layers))
}

/// System-programming language emblems: Rust, C, C++, Go, JVM/Java, Shell, SQL.
fn systems_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Rust => vec![
            // Clean copper cog ring with four cardinal teeth around a sharp `R` emblem.
            scircle(8.0, 8.0, 5.1, 1.45, palette.rust),
            seg(8.0, 1.8, 8.0, 3.1, 1.7, palette.rust_hi),
            seg(8.0, 12.9, 8.0, 14.2, 1.7, palette.rust_hi),
            seg(1.8, 8.0, 3.1, 8.0, 1.7, palette.rust_hi),
            seg(12.9, 8.0, 14.2, 8.0, 1.7, palette.rust_hi),
            seg(6.1, 5.4, 6.1, 10.6, 1.35, palette.rust_hi),
            seg(6.1, 5.4, 9.0, 5.4, 1.25, palette.rust_hi),
            seg(9.0, 5.4, 9.8, 6.8, 1.2, palette.rust_hi),
            seg(9.8, 6.8, 9.0, 8.1, 1.2, palette.rust_hi),
            seg(6.1, 8.1, 9.0, 8.1, 1.2, palette.rust_hi),
            seg(7.8, 8.1, 10.0, 10.6, 1.3, palette.rust_hi),
        ],
        FileIconKind::C => vec![
            frect(2.1, 2.1, 11.8, 11.8, 3.0, palette.c_blue),
            seg(10.0, 5.4, 6.4, 5.4, 1.5, palette.glyph_light),
            seg(5.8, 6.0, 5.8, 10.0, 1.5, palette.glyph_light),
            seg(6.4, 10.6, 10.0, 10.6, 1.5, palette.glyph_light),
        ],
        FileIconKind::Cpp => vec![
            frect(2.0, 2.2, 12.0, 11.6, 3.0, palette.cpp_indigo),
            seg(7.4, 5.6, 4.9, 5.6, 1.35, palette.glyph_light),
            seg(4.4, 6.1, 4.4, 9.9, 1.35, palette.glyph_light),
            seg(4.9, 10.4, 7.4, 10.4, 1.35, palette.glyph_light),
            seg(8.7, 8.0, 10.5, 8.0, 1.15, palette.glyph_light),
            seg(9.6, 7.1, 9.6, 8.9, 1.15, palette.glyph_light),
            seg(11.1, 8.0, 12.9, 8.0, 1.15, palette.glyph_light),
            seg(12.0, 7.1, 12.0, 8.9, 1.15, palette.glyph_light),
        ],
        FileIconKind::Go => vec![
            // Minimal speed-lines + sleek rounded `G` / eye motif.
            seg(2.1, 5.6, 5.2, 5.6, 1.3, palette.go),
            seg(1.9, 8.0, 4.9, 8.0, 1.3, palette.go),
            seg(2.4, 10.4, 5.3, 10.4, 1.3, palette.go),
            scircle(10.0, 8.0, 3.7, 1.55, palette.go),
            seg(10.0, 8.0, 13.7, 8.0, 1.45, palette.go),
            fcircle(10.0, 8.0, 0.9, palette.go),
        ],
        FileIconKind::Jvm => vec![
            // Warm terracotta Java coffee cup + handle + saucer + two subtle steam strokes.
            seg(5.6, 4.4, 6.2, 2.3, 1.15, palette.docs),
            seg(8.8, 4.4, 9.4, 2.3, 1.15, palette.docs),
            frect(3.0, 6.2, 7.6, 5.4, 1.9, palette.jvm),
            srect(9.3, 7.0, 3.0, 3.4, 1.3, 1.15, palette.jvm),
            seg(2.5, 13.1, 12.4, 13.1, 1.35, palette.jvm),
            seg(4.4, 6.9, 9.2, 6.9, 0.85, palette.rust_hi),
        ],
        FileIconKind::Shell => vec![
            // Crisp teal `>_` terminal prompt with balanced optical height.
            seg(2.7, 3.3, 7.6, 8.0, 1.65, palette.shell),
            seg(7.6, 8.0, 2.7, 12.7, 1.65, palette.shell),
            seg(8.5, 12.7, 13.4, 12.7, 1.65, palette.shell),
        ],
        FileIconKind::Sql => vec![
            // Clean stacked database cylinder rings.
            srect(3.1, 2.4, 9.8, 3.3, 1.65, 1.3, palette.sql),
            seg(3.1, 4.1, 3.1, 11.8, 1.3, palette.sql),
            seg(12.9, 4.1, 12.9, 11.8, 1.3, palette.sql),
            seg(3.3, 7.9, 12.7, 7.9, 1.25, palette.sql),
            seg(3.3, 11.8, 12.7, 11.8, 1.3, palette.sql),
            frect(4.7, 3.4, 6.6, 1.2, 0.6, palette.sql),
        ],
        _ => return None,
    };
    Some(layers)
}

/// Data and documentation emblems: TOML, JSON, YAML, Markdown.
fn data_doc_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Toml => vec![
            seg(4.6, 3.0, 2.6, 3.0, 1.45, palette.toml_slate),
            seg(2.6, 3.0, 2.6, 13.0, 1.45, palette.toml_slate),
            seg(2.6, 13.0, 4.6, 13.0, 1.45, palette.toml_slate),
            seg(11.4, 3.0, 13.4, 3.0, 1.45, palette.toml_slate),
            seg(13.4, 3.0, 13.4, 13.0, 1.45, palette.toml_slate),
            seg(13.4, 13.0, 11.4, 13.0, 1.45, palette.toml_slate),
            seg(5.4, 5.4, 10.6, 5.4, 1.55, palette.toml_blue),
            seg(8.0, 5.4, 8.0, 11.0, 1.55, palette.toml_blue),
        ],
        FileIconKind::Json => vec![
            // Warm amber curly braces `{ }` centered cleanly with no box.
            seg(5.8, 2.8, 4.2, 3.6, 1.45, palette.json),
            seg(4.2, 3.6, 4.2, 6.9, 1.45, palette.json),
            seg(4.2, 6.9, 2.6, 8.0, 1.45, palette.json),
            seg(2.6, 8.0, 4.2, 9.1, 1.45, palette.json),
            seg(4.2, 9.1, 4.2, 12.4, 1.45, palette.json),
            seg(4.2, 12.4, 5.8, 13.2, 1.45, palette.json),
            seg(10.2, 2.8, 11.8, 3.6, 1.45, palette.json),
            seg(11.8, 3.6, 11.8, 6.9, 1.45, palette.json),
            seg(11.8, 6.9, 13.4, 8.0, 1.45, palette.json),
            seg(13.4, 8.0, 11.8, 9.1, 1.45, palette.json),
            seg(11.8, 9.1, 11.8, 12.4, 1.45, palette.json),
            seg(11.8, 12.4, 10.2, 13.2, 1.45, palette.json),
        ],
        FileIconKind::Yaml => vec![
            // Clean violet key-value indentation hierarchy marks.
            fcircle(3.1, 4.0, 1.15, palette.yaml),
            seg(5.8, 4.0, 13.2, 4.0, 1.45, palette.yaml),
            fcircle(5.5, 8.0, 1.05, palette.yaml),
            seg(8.2, 8.0, 13.2, 8.0, 1.45, palette.yaml),
            fcircle(5.5, 12.0, 1.05, palette.yaml),
            seg(8.2, 12.0, 11.4, 12.0, 1.45, palette.yaml),
        ],
        FileIconKind::Markdown => vec![
            // Crisp blue/slate `M↓` glyph balanced vertically with sibling icons.
            seg(2.2, 12.6, 2.2, 3.4, 1.45, palette.markdown),
            seg(2.2, 3.4, 5.1, 7.9, 1.35, palette.markdown),
            seg(5.1, 7.9, 8.0, 3.4, 1.35, palette.markdown),
            seg(8.0, 3.4, 8.0, 12.6, 1.45, palette.markdown),
            seg(12.1, 3.4, 12.1, 12.4, 1.45, palette.docs),
            seg(10.1, 10.1, 12.1, 12.6, 1.4, palette.docs),
            seg(12.1, 12.6, 14.1, 10.1, 1.4, palette.docs),
        ],
        _ => return None,
    };
    Some(layers)
}

/// Scripting and web-language emblems: TS, TSX, JS, JSX, Python.
fn scripting_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::TypeScript => vec![
            // Sharp ExpUI rounded `TS` badge with high-contrast letterforms.
            frect(2.0, 2.0, 12.0, 12.0, 2.6, palette.typescript),
            seg(3.7, 5.4, 7.5, 5.4, 1.35, palette.glyph_dark),
            seg(5.6, 5.4, 5.6, 11.2, 1.35, palette.glyph_dark),
            seg(12.1, 5.6, 9.6, 5.6, 1.25, palette.glyph_dark),
            seg(9.3, 5.8, 9.3, 8.0, 1.25, palette.glyph_dark),
            seg(9.3, 8.0, 12.0, 8.4, 1.25, palette.glyph_dark),
            seg(12.0, 8.4, 12.0, 10.9, 1.25, palette.glyph_dark),
            seg(12.0, 10.9, 9.2, 10.9, 1.25, palette.glyph_dark),
        ],
        FileIconKind::TypeScriptReact => vec![
            // Clean React-inspired crossed orbital rings + glowing center nucleus.
            scircle(8.0, 8.0, 5.2, 1.15, palette.tsx),
            seg(2.2, 8.0, 13.8, 8.0, 1.15, palette.tsx),
            seg(4.8, 2.8, 11.2, 13.2, 1.15, palette.tsx),
            seg(11.2, 2.8, 4.8, 13.2, 1.15, palette.tsx),
            fcircle(8.0, 8.0, 1.75, palette.glyph_light),
            fcircle(8.0, 8.0, 1.15, palette.tsx),
        ],
        FileIconKind::JavaScript => vec![
            // Sharp ExpUI rounded `JS` badge with deep dark ink letterforms.
            frect(2.0, 2.0, 12.0, 12.0, 2.6, palette.javascript),
            seg(6.4, 5.3, 6.4, 10.2, 1.35, palette.glyph_dark),
            seg(6.4, 10.2, 4.2, 10.9, 1.3, palette.glyph_dark),
            seg(12.1, 5.6, 9.6, 5.6, 1.25, palette.glyph_dark),
            seg(9.3, 5.8, 9.3, 8.0, 1.25, palette.glyph_dark),
            seg(9.3, 8.0, 12.0, 8.4, 1.25, palette.glyph_dark),
            seg(12.0, 8.4, 12.0, 10.9, 1.25, palette.glyph_dark),
            seg(12.0, 10.9, 9.2, 10.9, 1.25, palette.glyph_dark),
        ],
        FileIconKind::JavaScriptReact => vec![
            // Crisp amber orbital rings for JSX matching TSX silhouette.
            scircle(8.0, 8.0, 5.2, 1.15, palette.jsx),
            seg(2.2, 8.0, 13.8, 8.0, 1.15, palette.jsx),
            seg(4.8, 2.8, 11.2, 13.2, 1.15, palette.jsx),
            seg(11.2, 2.8, 4.8, 13.2, 1.15, palette.jsx),
            fcircle(8.0, 8.0, 1.75, palette.glyph_dark),
            fcircle(8.0, 8.0, 1.15, palette.jsx),
        ],
        FileIconKind::Python => vec![
            // Interlocking blue + amber rounded S-motif with subtle eyes.
            frect(4.6, 2.0, 6.2, 5.4, 2.0, palette.python_blue),
            frect(2.1, 5.2, 6.0, 4.2, 1.8, palette.python_blue),
            fcircle(6.2, 3.85, 0.72, palette.glyph_dark),
            frect(5.2, 8.6, 6.2, 5.4, 2.0, palette.python_yellow),
            frect(7.9, 6.6, 6.0, 4.2, 1.8, palette.python_yellow),
            fcircle(9.8, 12.15, 0.72, palette.glyph_dark),
        ],
        _ => return None,
    };
    Some(layers)
}

/// Markup and schema emblems: HTML, CSS, XML, Text, Proto, `GraphQL`.
fn markup_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Html => vec![
            // Clean coral/orange `</>` angle brackets with slash.
            seg(5.4, 4.4, 2.0, 8.0, 1.5, palette.html),
            seg(2.0, 8.0, 5.4, 11.6, 1.5, palette.html),
            seg(10.6, 4.4, 14.0, 8.0, 1.5, palette.html),
            seg(14.0, 8.0, 10.6, 11.6, 1.5, palette.html),
            seg(9.1, 3.1, 6.9, 12.9, 1.4, palette.html),
        ],
        FileIconKind::Css => vec![
            // Crisp blue/indigo `#` hash emblem.
            seg(6.4, 2.4, 4.8, 13.6, 1.55, palette.css),
            seg(11.2, 2.4, 9.6, 13.6, 1.55, palette.css),
            seg(2.6, 6.0, 13.8, 6.0, 1.45, palette.docs),
            seg(2.2, 10.0, 13.4, 10.0, 1.45, palette.docs),
        ],
        FileIconKind::Xml => vec![
            // Warm amber-coral `</>` brackets matching HTML family with tighter waist.
            seg(5.2, 4.6, 2.0, 8.0, 1.45, palette.xml),
            seg(2.0, 8.0, 5.2, 11.4, 1.45, palette.xml),
            seg(10.8, 4.6, 14.0, 8.0, 1.45, palette.xml),
            seg(14.0, 8.0, 10.8, 11.4, 1.45, palette.xml),
            seg(9.0, 3.4, 7.0, 12.6, 1.35, palette.scss),
        ],
        FileIconKind::Text => vec![
            // Clean stroke-only document lines without a filled box.
            seg(2.8, 3.5, 13.2, 3.5, 1.4, palette.text),
            seg(2.8, 8.0, 13.2, 8.0, 1.4, palette.text),
            seg(2.8, 12.5, 9.6, 12.5, 1.4, palette.text),
        ],
        FileIconKind::Proto => vec![
            // Structured teal message block with field ticks.
            srect(2.4, 2.6, 11.2, 10.8, 2.2, 1.35, palette.proto),
            seg(5.0, 5.8, 11.0, 5.8, 1.3, palette.proto),
            seg(5.0, 8.2, 9.8, 8.2, 1.3, palette.proto),
            seg(5.0, 10.6, 7.8, 10.6, 1.3, palette.proto),
            fcircle(10.6, 10.6, 0.8, palette.proto),
        ],
        FileIconKind::Graphql => vec![
            // Sharp hexagonal node graph emblem.
            poly(
                &[
                    [8.0, 2.0],
                    [13.2, 5.0],
                    [13.2, 11.0],
                    [8.0, 14.0],
                    [2.8, 11.0],
                    [2.8, 5.0],
                ],
                palette.graphql,
            ),
            fcircle(8.0, 8.0, 3.5, palette.sheet),
            scircle(8.0, 8.0, 2.0, 1.1, palette.graphql),
            fcircle(8.0, 8.0, 0.9, palette.graphql),
        ],
        _ => return None,
    };
    Some(layers)
}

/// Auxiliary language emblems: Lua, Ruby, Vue.
fn misc_language_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Lua => vec![
            fcircle(7.6, 8.4, 5.1, palette.lua),
            fcircle(12.8, 3.3, 1.5, palette.lua),
            fcircle(9.4, 6.5, 1.4, palette.glyph_dark),
        ],
        FileIconKind::Ruby => vec![
            poly(
                &[[8.0, 2.4], [13.8, 6.6], [8.0, 13.8], [2.2, 6.6]],
                palette.ruby,
            ),
            seg(8.0, 2.4, 5.2, 6.6, 1.0, palette.glyph_light),
            seg(8.0, 2.4, 10.8, 6.6, 1.0, palette.glyph_light),
            seg(2.5, 6.6, 13.5, 6.6, 1.0, palette.glyph_light),
        ],
        FileIconKind::Vue => vec![
            seg(2.0, 3.2, 8.0, 13.2, 1.9, palette.vue),
            seg(8.0, 13.2, 14.0, 3.2, 1.9, palette.vue),
            seg(4.8, 3.2, 8.0, 8.8, 1.45, palette.lua),
            seg(8.0, 8.8, 11.2, 3.2, 1.45, palette.lua),
        ],
        _ => return None,
    };
    Some(layers)
}
