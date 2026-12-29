// @author kongweiguang
#![deny(unsafe_code)]

//! Theme-aware palette for Kode's first-party multi-color layered vector icon system.
//!
//! Every accent is a soft jewel tone calibrated to read clearly on Kode's Dark
//! (`#2B2D30` / `#1E1F22`) and Light (`#F7F8FA` / `#FFFFFF`) surfaces. Bright badge
//! fills pair with deep ink glyphs so small 16px icons keep crisp internal contrast.

use kpui::prelude::Color;

/// Packs opaque `sRGB` bytes into a premultiplied `Color`.
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgba8_unpremultiplied(r, g, b, 255)
}

/// Visual polarity/contrast variant used to select a descriptor palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum IconVariant {
    #[default]
    Dark,
    Light,
    HighContrastDark,
    HighContrastLight,
}

impl IconVariant {
    /// Complete ordered list for coverage tests and key decoding.
    pub(crate) const ALL: [Self; 4] = [
        Self::Dark,
        Self::Light,
        Self::HighContrastDark,
        Self::HighContrastLight,
    ];

    /// Returns whether this variant targets a dark surface polarity.
    pub(crate) const fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::HighContrastDark)
    }

    /// Encodes the variant as a compact stable key byte.
    pub(crate) const fn id(self) -> u8 {
        match self {
            Self::Dark => 0,
            Self::Light => 1,
            Self::HighContrastDark => 2,
            Self::HighContrastLight => 3,
        }
    }

    /// Decodes a key byte back into a variant.
    pub(crate) const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Dark),
            1 => Some(Self::Light),
            2 => Some(Self::HighContrastDark),
            3 => Some(Self::HighContrastLight),
            _ => None,
        }
    }
}

/// Complete icon color tokens shared by document sheets, folders, badges, and language glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IconPalette {
    pub(crate) sheet: Color,
    pub(crate) sheet_edge: Color,
    pub(crate) sheet_fold: Color,
    pub(crate) glyph_light: Color,
    pub(crate) glyph_dark: Color,
    pub(crate) folder_tab: Color,
    pub(crate) folder_body: Color,
    pub(crate) folder_front: Color,
    pub(crate) folder_hi: Color,
    pub(crate) src: Color,
    pub(crate) tests: Color,
    pub(crate) github: Color,
    pub(crate) docs: Color,
    pub(crate) crates: Color,
    pub(crate) apps: Color,
    pub(crate) scripts: Color,
    pub(crate) config: Color,
    pub(crate) assets: Color,
    pub(crate) components: Color,
    pub(crate) build: Color,
    pub(crate) deps: Color,
    pub(crate) rust: Color,
    pub(crate) rust_hi: Color,
    pub(crate) typescript: Color,
    pub(crate) tsx: Color,
    pub(crate) javascript: Color,
    pub(crate) jsx: Color,
    pub(crate) python_blue: Color,
    pub(crate) python_yellow: Color,
    pub(crate) go: Color,
    pub(crate) jvm: Color,
    pub(crate) kotlin: Color,
    pub(crate) c_blue: Color,
    pub(crate) cpp_indigo: Color,
    pub(crate) html: Color,
    pub(crate) css: Color,
    pub(crate) scss: Color,
    pub(crate) json: Color,
    pub(crate) yaml: Color,
    pub(crate) toml_slate: Color,
    pub(crate) toml_blue: Color,
    pub(crate) markdown: Color,
    pub(crate) sql: Color,
    pub(crate) shell: Color,
    pub(crate) git: Color,
    pub(crate) docker: Color,
    pub(crate) lock: Color,
    pub(crate) license: Color,
    pub(crate) env: Color,
    pub(crate) xml: Color,
    pub(crate) proto: Color,
    pub(crate) graphql: Color,
    pub(crate) image: Color,
    pub(crate) archive: Color,
    pub(crate) binary: Color,
    pub(crate) generic: Color,
    pub(crate) ruby: Color,
    pub(crate) lua: Color,
    pub(crate) vue: Color,
    pub(crate) text: Color,
}

impl IconPalette {
    /// Returns the palette for a decoded variant.
    pub(crate) const fn for_variant(variant: IconVariant) -> Self {
        match variant {
            IconVariant::Dark => Self::dark(),
            IconVariant::Light => Self::light(),
            IconVariant::HighContrastDark => Self::high_contrast_dark(),
            IconVariant::HighContrastLight => Self::high_contrast_light(),
        }
    }

    /// Flagship `ExpUI` dark palette tuned for `#2B2D30` cards and `#1E1F22` frames.
    ///
    /// Every accent stays within calm low saturation while folders render as crisp
    /// cool-slate stroke silhouettes (`#9AA1AC` outline) with no heavy fill slabs.
    pub(crate) const fn dark() -> Self {
        Self {
            sheet: rgb(0x2B, 0x2D, 0x30),
            sheet_edge: rgb(0x6F, 0x76, 0x84),
            sheet_fold: rgb(0x43, 0x48, 0x52),
            glyph_light: rgb(0xF2, 0xF5, 0xFA),
            glyph_dark: rgb(0x14, 0x17, 0x1E),
            folder_tab: rgb(0x9A, 0xA1, 0xAC),
            folder_body: rgb(0x3E, 0x42, 0x4A),
            folder_front: rgb(0x47, 0x4C, 0x56),
            folder_hi: rgb(0xB4, 0xBC, 0xC8),
            src: rgb(0x74, 0x99, 0xC4),
            tests: rgb(0x74, 0xAD, 0x88),
            github: rgb(0x98, 0x8B, 0xC4),
            docs: rgb(0x7A, 0xA2, 0xC6),
            crates: rgb(0xC6, 0x8E, 0x78),
            apps: rgb(0x83, 0x93, 0xC6),
            scripts: rgb(0x72, 0xAA, 0xA2),
            config: rgb(0xAC, 0x96, 0xC2),
            assets: rgb(0xC2, 0x92, 0xAA),
            components: rgb(0x76, 0xA8, 0xB4),
            build: rgb(0x90, 0x99, 0xA8),
            deps: rgb(0xC4, 0xA4, 0x78),
            rust: rgb(0xC6, 0x8A, 0x76),
            rust_hi: rgb(0xD6, 0xA8, 0x96),
            typescript: rgb(0x72, 0x98, 0xC2),
            tsx: rgb(0x72, 0xA6, 0xC2),
            javascript: rgb(0xC8, 0xB6, 0x78),
            jsx: rgb(0xC6, 0xA8, 0x76),
            python_blue: rgb(0x74, 0x96, 0xC4),
            python_yellow: rgb(0xC8, 0xB2, 0x78),
            go: rgb(0x72, 0xAD, 0xB6),
            jvm: rgb(0xC6, 0x8B, 0x76),
            kotlin: rgb(0x95, 0x8C, 0xC4),
            c_blue: rgb(0x76, 0x95, 0xC4),
            cpp_indigo: rgb(0x84, 0x90, 0xC4),
            html: rgb(0xC8, 0x8F, 0x78),
            css: rgb(0x74, 0x9E, 0xC4),
            scss: rgb(0xC4, 0x93, 0xAE),
            json: rgb(0xC8, 0xAC, 0x78),
            yaml: rgb(0xA4, 0x8E, 0xC4),
            toml_slate: rgb(0x9A, 0xA3, 0xB0),
            toml_blue: rgb(0x76, 0x9F, 0xC4),
            markdown: rgb(0x7A, 0xA0, 0xC8),
            sql: rgb(0x76, 0xAA, 0x8E),
            shell: rgb(0x74, 0xAA, 0x96),
            git: rgb(0xC6, 0x89, 0x76),
            docker: rgb(0x72, 0x9F, 0xC2),
            lock: rgb(0xC4, 0xA2, 0x78),
            license: rgb(0x78, 0xA8, 0x90),
            env: rgb(0xA2, 0x92, 0xC2),
            xml: rgb(0xC4, 0x96, 0x78),
            proto: rgb(0x74, 0xA8, 0xA8),
            graphql: rgb(0xBA, 0x92, 0xC4),
            image: rgb(0xC2, 0x96, 0xAE),
            archive: rgb(0xC4, 0xA4, 0x78),
            binary: rgb(0x84, 0x8E, 0x9E),
            generic: rgb(0x94, 0x9B, 0xA6),
            ruby: rgb(0xC4, 0x86, 0x8E),
            lua: rgb(0x84, 0x96, 0xC4),
            vue: rgb(0x72, 0xAA, 0x92),
            text: rgb(0xAE, 0xB6, 0xC4),
        }
    }

    /// `ExpUI` light palette tuned for `#F7F8FA` docks and `#FFFFFF` editor surfaces.
    ///
    /// Folder strokes deepen to calm slate (`#636875`) while accents step down in lightness
    /// to hold crisp figure-ground contrast on white backgrounds.
    pub(crate) const fn light() -> Self {
        let mut palette = Self::dark();
        palette.sheet = rgb(0xFF, 0xFF, 0xFF);
        palette.sheet_edge = rgb(0x98, 0xA2, 0xB3);
        palette.sheet_fold = rgb(0xD8, 0xDE, 0xE8);
        palette.folder_tab = rgb(0x63, 0x68, 0x75);
        palette.folder_body = rgb(0xE6, 0xE8, 0xEE);
        palette.folder_front = rgb(0xDD, 0xE0, 0xE8);
        palette.folder_hi = rgb(0x8B, 0x92, 0xA0);
        palette.src = rgb(0x47, 0x6A, 0x97);
        palette.tests = rgb(0x44, 0x7A, 0x5A);
        palette.github = rgb(0x6A, 0x5C, 0x96);
        palette.docs = rgb(0x49, 0x73, 0x99);
        palette.crates = rgb(0x9A, 0x61, 0x4C);
        palette.apps = rgb(0x55, 0x63, 0x96);
        palette.scripts = rgb(0x44, 0x78, 0x72);
        palette.config = rgb(0x7E, 0x68, 0x96);
        palette.assets = rgb(0x96, 0x66, 0x7E);
        palette.components = rgb(0x48, 0x78, 0x84);
        palette.build = rgb(0x60, 0x68, 0x76);
        palette.deps = rgb(0x96, 0x74, 0x4C);
        palette.rust = rgb(0x9A, 0x5C, 0x4A);
        palette.rust_hi = rgb(0xB4, 0x7A, 0x66);
        palette.typescript = rgb(0x46, 0x6A, 0x96);
        palette.tsx = rgb(0x44, 0x76, 0x94);
        palette.javascript = rgb(0x9C, 0x86, 0x4C);
        palette.jsx = rgb(0x98, 0x76, 0x4C);
        palette.python_blue = rgb(0x47, 0x68, 0x97);
        palette.python_yellow = rgb(0x9A, 0x80, 0x4C);
        palette.go = rgb(0x44, 0x7E, 0x86);
        palette.jvm = rgb(0x9A, 0x5F, 0x4C);
        palette.kotlin = rgb(0x68, 0x5C, 0x96);
        palette.c_blue = rgb(0x47, 0x68, 0x96);
        palette.cpp_indigo = rgb(0x55, 0x62, 0x96);
        palette.html = rgb(0x9A, 0x63, 0x4C);
        palette.css = rgb(0x48, 0x72, 0x96);
        palette.scss = rgb(0x94, 0x63, 0x80);
        palette.json = rgb(0x9A, 0x7A, 0x4C);
        palette.yaml = rgb(0x6E, 0x58, 0x96);
        palette.toml_slate = rgb(0x66, 0x70, 0x7E);
        palette.toml_blue = rgb(0x48, 0x72, 0x96);
        palette.markdown = rgb(0x47, 0x6B, 0x96);
        palette.sql = rgb(0x46, 0x78, 0x5E);
        palette.shell = rgb(0x44, 0x7A, 0x66);
        palette.git = rgb(0x9A, 0x5E, 0x4C);
        palette.docker = rgb(0x46, 0x70, 0x94);
        palette.lock = rgb(0x96, 0x72, 0x4C);
        palette.license = rgb(0x46, 0x78, 0x62);
        palette.env = rgb(0x6E, 0x5E, 0x94);
        palette.xml = rgb(0x9A, 0x68, 0x4C);
        palette.proto = rgb(0x44, 0x78, 0x78);
        palette.graphql = rgb(0x84, 0x5E, 0x94);
        palette.image = rgb(0x94, 0x68, 0x80);
        palette.archive = rgb(0x96, 0x76, 0x4C);
        palette.binary = rgb(0x55, 0x5F, 0x70);
        palette.generic = rgb(0x64, 0x6C, 0x7A);
        palette.ruby = rgb(0x96, 0x5A, 0x62);
        palette.lua = rgb(0x58, 0x6A, 0x96);
        palette.vue = rgb(0x44, 0x78, 0x62);
        palette.text = rgb(0x47, 0x55, 0x69);
        palette
    }

    /// High-contrast dark palette with stronger sheet outlines and folder contrast.
    pub(crate) const fn high_contrast_dark() -> Self {
        let mut palette = Self::dark();
        palette.sheet = rgb(0x1E, 0x22, 0x2A);
        palette.sheet_edge = rgb(0x8A, 0x94, 0xA6);
        palette.sheet_fold = rgb(0x2E, 0x34, 0x40);
        palette.folder_tab = rgb(0xC9, 0xCE, 0xD8);
        palette.folder_body = rgb(0x3A, 0x3E, 0x47);
        palette.folder_front = rgb(0x4B, 0x50, 0x5C);
        palette.folder_hi = rgb(0xE5, 0xE9, 0xF0);
        palette.text = Color::WHITE;
        palette
    }

    /// High-contrast light palette with deep slate outlines and crisp interior contrast.
    pub(crate) const fn high_contrast_light() -> Self {
        let mut palette = Self::light();
        palette.sheet_edge = rgb(0x64, 0x74, 0x8B);
        palette.sheet_fold = rgb(0xCB, 0xD5, 0xE1);
        palette.folder_tab = rgb(0x3F, 0x43, 0x4D);
        palette.folder_body = rgb(0xE9, 0xEB, 0xF1);
        palette.folder_front = rgb(0xDC, 0xDF, 0xE7);
        palette.folder_hi = rgb(0x73, 0x79, 0x87);
        palette.text = rgb(0x1E, 0x29, 0x3B);
        palette
    }
}
