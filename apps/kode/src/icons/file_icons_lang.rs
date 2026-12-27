// @author kongweiguang
#![deny(unsafe_code)]

//! Original multi-color layered vector icons for source languages and markup formats.

use kpui::render::{IconLayer, LayeredIconDescriptor};

use super::builder::{descriptor, fcircle, frect, poly, scircle, seg, sheet_base};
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

/// System-programming language emblems: Rust, C, C++, Go, JVM, Shell, SQL.
fn systems_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Rust => {
            let mut l = sheet_base(palette);
            l.push(fcircle(8.0, 9.2, 3.5, palette.rust));
            l.push(scircle(8.0, 9.2, 3.5, 0.8, palette.rust_hi));
            l.push(seg(6.6, 7.2, 6.6, 11.4, 1.1, palette.glyph_light));
            l.push(seg(6.6, 7.2, 8.8, 7.2, 1.0, palette.glyph_light));
            l.push(seg(8.8, 7.2, 8.8, 9.1, 1.0, palette.glyph_light));
            l.push(seg(6.6, 9.1, 8.8, 9.1, 1.0, palette.glyph_light));
            l.push(seg(7.6, 9.1, 9.2, 11.4, 1.0, palette.glyph_light));
            l
        }
        FileIconKind::C => {
            let mut l = sheet_base(palette);
            l.push(fcircle(8.0, 9.3, 3.5, palette.c_blue));
            l.push(seg(9.6, 7.6, 6.6, 7.6, 1.15, palette.glyph_light));
            l.push(seg(6.4, 7.8, 6.4, 10.8, 1.15, palette.glyph_light));
            l.push(seg(6.6, 11.0, 9.6, 11.0, 1.15, palette.glyph_light));
            l
        }
        FileIconKind::Cpp => {
            let mut l = sheet_base(palette);
            l.push(fcircle(7.2, 9.3, 3.2, palette.cpp_indigo));
            l.push(seg(8.2, 7.7, 5.9, 7.7, 1.05, palette.glyph_light));
            l.push(seg(5.9, 7.9, 5.9, 10.7, 1.05, palette.glyph_light));
            l.push(seg(5.9, 10.9, 8.2, 10.9, 1.05, palette.glyph_light));
            l.push(seg(10.6, 8.9, 13.0, 8.9, 1.05, palette.glyph_light));
            l.push(seg(11.8, 7.7, 11.8, 10.1, 1.05, palette.glyph_light));
            l
        }
        FileIconKind::Go => {
            let mut l = sheet_base(palette);
            l.push(seg(3.2, 7.2, 5.8, 7.2, 1.0, palette.go));
            l.push(seg(2.8, 9.2, 5.4, 9.2, 1.0, palette.go));
            l.push(seg(3.2, 11.2, 5.8, 11.2, 1.0, palette.go));
            l.push(fcircle(9.6, 9.2, 2.7, palette.go));
            l.push(fcircle(9.6, 9.2, 1.35, palette.sheet));
            l.push(fcircle(10.6, 9.2, 0.75, palette.go));
            l
        }
        FileIconKind::Jvm => {
            let mut l = sheet_base(palette);
            l.push(frect(4.8, 8.0, 6.4, 4.4, 1.4, palette.jvm));
            l.push(frect(4.6, 7.3, 6.8, 1.5, 0.72, palette.kotlin));
            l.push(seg(5.8, 6.2, 5.4, 4.8, 0.95, palette.kotlin));
            l.push(seg(8.0, 6.2, 8.4, 4.4, 0.95, palette.kotlin));
            l.push(seg(10.2, 6.2, 9.8, 4.9, 0.95, palette.kotlin));
            l
        }
        FileIconKind::Shell => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 6.6, 8.4, 5.8, 1.4, palette.shell));
            l.push(seg(5.8, 8.5, 7.4, 9.7, 1.1, palette.glyph_dark));
            l.push(seg(7.4, 9.7, 5.8, 10.9, 1.1, palette.glyph_dark));
            l.push(seg(8.2, 10.9, 10.6, 10.9, 1.1, palette.glyph_dark));
            l
        }
        FileIconKind::Sql => {
            let mut l = sheet_base(palette);
            l.push(frect(4.2, 6.6, 7.6, 1.8, 0.9, palette.sql));
            l.push(frect(4.2, 8.8, 7.6, 1.8, 0.9, palette.sql));
            l.push(frect(4.2, 11.0, 7.6, 1.5, 0.75, palette.sql));
            l.push(frect(5.4, 7.05, 3.2, 0.45, 0.22, palette.glyph_light));
            l.push(frect(5.4, 11.35, 2.0, 0.4, 0.2, palette.glyph_light));
            l
        }
        _ => return None,
    };
    Some(layers)
}

/// Data and documentation emblems: TOML, JSON, YAML, Markdown.
fn data_doc_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Toml => {
            let mut l = sheet_base(palette);
            l.push(seg(6.0, 4.8, 4.8, 4.8, 1.1, palette.toml_slate));
            l.push(seg(4.8, 4.8, 4.8, 11.2, 1.1, palette.toml_slate));
            l.push(seg(4.8, 11.2, 6.0, 11.2, 1.1, palette.toml_slate));
            l.push(seg(10.0, 4.8, 11.2, 4.8, 1.1, palette.toml_slate));
            l.push(seg(11.2, 4.8, 11.2, 11.2, 1.1, palette.toml_slate));
            l.push(seg(11.2, 11.2, 10.0, 11.2, 1.1, palette.toml_slate));
            l.push(seg(6.2, 7.4, 9.8, 7.4, 1.1, palette.toml_blue));
            l.push(seg(8.0, 7.4, 8.0, 10.6, 1.1, palette.toml_blue));
            l
        }
        FileIconKind::Json => {
            let mut l = sheet_base(palette);
            l.push(frect(4.2, 6.6, 7.6, 6.2, 1.6, palette.json));
            l.push(seg(6.6, 8.0, 5.9, 8.0, 1.0, palette.glyph_dark));
            l.push(seg(5.9, 8.0, 5.9, 11.4, 1.0, palette.glyph_dark));
            l.push(seg(5.9, 11.4, 6.6, 11.4, 1.0, palette.glyph_dark));
            l.push(seg(9.4, 8.0, 10.1, 8.0, 1.0, palette.glyph_dark));
            l.push(seg(10.1, 8.0, 10.1, 11.4, 1.0, palette.glyph_dark));
            l.push(seg(10.1, 11.4, 9.4, 11.4, 1.0, palette.glyph_dark));
            l.push(fcircle(8.0, 9.7, 0.55, palette.glyph_dark));
            l
        }
        FileIconKind::Yaml => {
            let mut l = sheet_base(palette);
            l.push(seg(4.2, 5.6, 11.8, 5.6, 1.1, palette.yaml));
            l.push(seg(5.2, 5.6, 5.2, 10.4, 1.0, palette.yaml));
            l.push(seg(5.2, 7.9, 10.8, 7.9, 1.0, palette.yaml));
            l.push(seg(10.8, 7.9, 10.8, 10.8, 1.0, palette.yaml));
            l.push(seg(5.2, 10.4, 8.8, 10.4, 1.0, palette.yaml));
            l.push(fcircle(5.2, 7.9, 0.55, palette.glyph_light));
            l
        }
        FileIconKind::Markdown => {
            let mut l = sheet_base(palette);
            l.push(frect(4.0, 7.0, 8.0, 5.2, 1.4, palette.markdown));
            l.push(seg(5.3, 10.9, 5.3, 8.3, 1.0, palette.glyph_dark));
            l.push(seg(5.3, 8.3, 6.5, 9.7, 0.95, palette.glyph_dark));
            l.push(seg(6.5, 9.7, 7.7, 8.3, 0.95, palette.glyph_dark));
            l.push(seg(7.7, 8.3, 7.7, 10.9, 1.0, palette.glyph_dark));
            l.push(seg(10.7, 8.2, 10.7, 11.0, 1.0, palette.glyph_dark));
            l.push(seg(9.8, 10.1, 10.7, 11.0, 0.95, palette.glyph_dark));
            l.push(seg(10.7, 11.0, 11.6, 10.1, 0.95, palette.glyph_dark));
            l
        }
        _ => return None,
    };
    Some(layers)
}

/// Scripting and web-language emblems: TS/TSX, JS/JSX, Python, Lua, Ruby, Vue.
fn scripting_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::TypeScript => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 7.2, 8.4, 5.2, 1.3, palette.typescript));
            l.push(seg(5.2, 8.5, 7.6, 8.5, 1.05, palette.glyph_light));
            l.push(seg(6.4, 8.5, 6.4, 11.4, 1.05, palette.glyph_light));
            l.push(seg(8.6, 8.5, 10.2, 8.5, 1.0, palette.glyph_light));
            l.push(seg(8.6, 8.5, 8.6, 9.4, 1.0, palette.glyph_light));
            l.push(seg(8.6, 9.4, 10.2, 9.4, 1.0, palette.glyph_light));
            l.push(seg(10.2, 9.4, 10.2, 11.2, 1.0, palette.glyph_light));
            l.push(seg(10.2, 11.2, 8.5, 11.2, 1.0, palette.glyph_light));
            l
        }
        FileIconKind::TypeScriptReact => {
            let mut l = sheet_base(palette);
            l.push(fcircle(8.0, 9.4, 3.4, palette.tsx));
            l.push(scircle(8.0, 9.4, 2.2, 0.8, palette.glyph_dark));
            l.push(seg(4.8, 9.4, 11.2, 9.4, 0.85, palette.glyph_dark));
            l.push(seg(6.1, 6.2, 9.9, 12.6, 0.85, palette.glyph_dark));
            l.push(seg(9.9, 6.2, 6.1, 12.6, 0.85, palette.glyph_dark));
            l.push(fcircle(8.0, 9.4, 0.9, palette.glyph_dark));
            l
        }
        FileIconKind::JavaScript => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 7.2, 8.4, 5.2, 1.3, palette.javascript));
            l.push(seg(5.8, 8.5, 5.8, 10.8, 1.1, palette.glyph_dark));
            l.push(seg(5.8, 10.8, 5.0, 11.1, 0.95, palette.glyph_dark));
            l.push(seg(8.6, 8.6, 10.4, 8.6, 1.0, palette.glyph_dark));
            l.push(seg(8.6, 8.6, 8.6, 9.4, 1.0, palette.glyph_dark));
            l.push(seg(8.6, 9.4, 10.3, 9.4, 1.0, palette.glyph_dark));
            l.push(seg(10.3, 9.4, 10.3, 11.0, 1.0, palette.glyph_dark));
            l.push(seg(10.3, 11.0, 8.5, 11.2, 1.0, palette.glyph_dark));
            l
        }
        FileIconKind::JavaScriptReact => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 7.2, 8.4, 5.2, 1.3, palette.jsx));
            l.push(seg(6.2, 8.4, 5.0, 9.8, 1.05, palette.glyph_dark));
            l.push(seg(5.0, 9.8, 6.2, 11.2, 1.05, palette.glyph_dark));
            l.push(seg(9.8, 8.4, 11.0, 9.8, 1.05, palette.glyph_dark));
            l.push(seg(11.0, 9.8, 9.8, 11.2, 1.05, palette.glyph_dark));
            l.push(seg(8.6, 8.2, 7.4, 11.4, 1.0, palette.glyph_dark));
            l
        }
        FileIconKind::Python => {
            let mut l = sheet_base(palette);
            l.push(frect(5.4, 4.4, 5.4, 3.8, 1.7, palette.python_blue));
            l.push(fcircle(6.8, 6.3, 0.62, palette.glyph_light));
            l.push(frect(5.2, 7.8, 5.4, 3.8, 1.7, palette.python_yellow));
            l.push(fcircle(9.2, 9.7, 0.62, palette.glyph_dark));
            l
        }
        _ => return None,
    };
    Some(layers)
}

/// Markup emblems: HTML, CSS/SCSS, XML.
fn markup_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Html => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 6.8, 8.4, 5.6, 1.4, palette.html));
            l.push(seg(6.2, 8.4, 5.0, 9.6, 1.0, palette.glyph_dark));
            l.push(seg(5.0, 9.6, 6.2, 10.9, 1.0, palette.glyph_dark));
            l.push(seg(9.8, 8.4, 11.0, 9.6, 1.0, palette.glyph_dark));
            l.push(seg(11.0, 9.6, 9.8, 10.9, 1.0, palette.glyph_dark));
            l.push(seg(8.6, 8.2, 7.4, 11.1, 0.95, palette.glyph_dark));
            l
        }
        FileIconKind::Css => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 6.8, 8.4, 5.6, 1.4, palette.css));
            l.push(seg(6.6, 8.2, 5.8, 11.4, 1.0, palette.scss));
            l.push(seg(10.0, 8.2, 9.2, 11.4, 1.0, palette.scss));
            l.push(seg(5.4, 9.2, 10.6, 9.2, 1.0, palette.scss));
            l.push(seg(5.0, 10.5, 10.2, 10.5, 1.0, palette.scss));
            l
        }
        FileIconKind::Xml => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 6.8, 8.4, 5.6, 1.4, palette.xml));
            l.push(seg(6.4, 8.4, 5.2, 9.6, 1.0, palette.glyph_dark));
            l.push(seg(5.2, 9.6, 6.4, 10.8, 1.0, palette.glyph_dark));
            l.push(seg(9.6, 8.4, 10.8, 9.6, 1.0, palette.glyph_dark));
            l.push(seg(10.8, 9.6, 9.6, 10.8, 1.0, palette.glyph_dark));
            l.push(seg(8.6, 8.3, 7.6, 10.9, 0.95, palette.glyph_dark));
            l
        }
        FileIconKind::Text => {
            let mut l = sheet_base(palette);
            l.push(seg(4.4, 6.2, 11.6, 6.2, 1.05, palette.text));
            l.push(seg(4.4, 8.4, 11.6, 8.4, 1.05, palette.text));
            l.push(seg(4.4, 10.6, 9.4, 10.6, 1.05, palette.text));
            l
        }
        FileIconKind::Proto => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 6.6, 8.4, 5.8, 1.5, palette.proto));
            l.push(seg(5.8, 8.5, 10.4, 8.5, 1.05, palette.glyph_dark));
            l.push(seg(5.8, 9.7, 9.4, 9.7, 1.05, palette.glyph_dark));
            l.push(seg(5.8, 10.9, 7.4, 10.9, 1.05, palette.glyph_dark));
            l.push(fcircle(10.1, 10.9, 0.55, palette.glyph_dark));
            l
        }
        FileIconKind::Graphql => {
            let mut l = sheet_base(palette);
            l.push(poly(
                &[
                    [11.4, 9.2],
                    [9.7, 12.14],
                    [6.3, 12.14],
                    [4.6, 9.2],
                    [6.3, 6.26],
                    [9.7, 6.26],
                ],
                palette.graphql,
            ));
            l.push(fcircle(8.0, 9.2, 1.9, palette.sheet));
            l.push(scircle(8.0, 9.2, 1.05, 0.75, palette.graphql));
            l.push(fcircle(8.0, 9.2, 0.55, palette.graphql));
            l
        }
        _ => return None,
    };
    Some(layers)
}

/// Auxiliary language emblems: Lua, Ruby, Vue.
fn misc_language_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Lua => {
            let mut l = sheet_base(palette);
            l.push(fcircle(8.0, 9.2, 3.4, palette.lua));
            l.push(seg(6.8, 7.3, 6.8, 11.0, 1.15, palette.glyph_light));
            l.push(seg(6.8, 11.0, 9.8, 11.0, 1.15, palette.glyph_light));
            l.push(fcircle(10.3, 7.4, 0.85, palette.glyph_light));
            l
        }
        FileIconKind::Ruby => {
            let mut l = sheet_base(palette);
            l.push(poly(
                &[[8.0, 4.4], [12.6, 8.0], [8.0, 13.0], [3.4, 8.0]],
                palette.ruby,
            ));
            l.push(seg(8.0, 4.4, 6.0, 8.0, 0.9, palette.glyph_light));
            l.push(seg(8.0, 4.4, 10.0, 8.0, 0.9, palette.glyph_light));
            l.push(seg(6.0, 8.0, 10.0, 8.0, 0.9, palette.glyph_light));
            l
        }
        FileIconKind::Vue => {
            let mut l = sheet_base(palette);
            l.push(seg(4.4, 5.8, 8.0, 12.2, 1.6, palette.vue));
            l.push(seg(8.0, 12.2, 11.6, 5.8, 1.6, palette.vue));
            l.push(seg(6.2, 5.8, 8.0, 9.4, 1.2, palette.lua));
            l.push(seg(8.0, 9.4, 9.8, 5.8, 1.2, palette.lua));
            l
        }
        _ => return None,
    };
    Some(layers)
}
