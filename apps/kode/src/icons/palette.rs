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

    /// Flagship dark palette tuned for `#2B2D30` cards and `#1E1F22` frames.
    ///
    /// Folder tokens are deliberately calm cool slate (`#8E939C` stroke over `#3E424A`
    /// interior) so the Explorer reads like an architectural tree instead of a rainbow.
    pub(crate) const fn dark() -> Self {
        Self {
            sheet: rgb(0x34, 0x38, 0x40),
            sheet_edge: rgb(0x5A, 0x62, 0x72),
            sheet_fold: rgb(0x49, 0x50, 0x5E),
            glyph_light: rgb(0xF4, 0xF7, 0xFB),
            glyph_dark: rgb(0x10, 0x14, 0x1F),
            folder_tab: rgb(0x8E, 0x93, 0x9C),
            folder_body: rgb(0x3E, 0x42, 0x4A),
            folder_front: rgb(0x47, 0x4C, 0x56),
            folder_hi: rgb(0xA8, 0xAF, 0xBA),
            src: rgb(0x7B, 0x96, 0xC4),
            tests: rgb(0x7B, 0xA8, 0x8E),
            github: rgb(0x9B, 0x8C, 0xC4),
            docs: rgb(0x7F, 0xA3, 0xC4),
            crates: rgb(0xC4, 0x8F, 0x7B),
            apps: rgb(0x8A, 0x93, 0xC4),
            scripts: rgb(0x7B, 0xA8, 0xA8),
            config: rgb(0xB0, 0x9B, 0xC4),
            assets: rgb(0xC4, 0x9B, 0xB0),
            components: rgb(0x7F, 0xA8, 0xB0),
            build: rgb(0x90, 0x99, 0xA8),
            deps: rgb(0xC4, 0xA4, 0x7B),
            rust: rgb(0xC4, 0x8F, 0x7B),
            rust_hi: rgb(0xD9, 0xB0, 0xA0),
            typescript: rgb(0x7F, 0x9B, 0xC4),
            tsx: rgb(0x7F, 0xA8, 0xC4),
            javascript: rgb(0xC4, 0xB4, 0x7B),
            jsx: rgb(0xC4, 0xA4, 0x7B),
            python_blue: rgb(0x7F, 0x97, 0xC4),
            python_yellow: rgb(0xC4, 0xB4, 0x7B),
            go: rgb(0x7F, 0xAE, 0xB4),
            jvm: rgb(0xC4, 0x8F, 0x9B),
            kotlin: rgb(0x9B, 0x8C, 0xC4),
            c_blue: rgb(0x7B, 0x96, 0xC4),
            cpp_indigo: rgb(0x8A, 0x93, 0xC4),
            html: rgb(0xC4, 0x9B, 0x7F),
            css: rgb(0x7F, 0xA8, 0xC4),
            scss: rgb(0xC4, 0x9B, 0xB4),
            json: rgb(0xC4, 0xB0, 0x7B),
            yaml: rgb(0x9B, 0x8C, 0xC4),
            toml_slate: rgb(0x9A, 0xA3, 0xB0),
            toml_blue: rgb(0x7F, 0xA3, 0xC4),
            markdown: rgb(0x7B, 0x96, 0xC4),
            sql: rgb(0x7B, 0xA8, 0x8E),
            shell: rgb(0x7B, 0xA8, 0x9B),
            git: rgb(0xC4, 0x8F, 0x7B),
            docker: rgb(0x7F, 0xA0, 0xC4),
            lock: rgb(0xC4, 0xA4, 0x7B),
            license: rgb(0x7B, 0xA8, 0x96),
            env: rgb(0x9B, 0x8C, 0xC4),
            xml: rgb(0xC4, 0x9B, 0xB4),
            proto: rgb(0x7B, 0xA8, 0xA8),
            graphql: rgb(0xB4, 0x9B, 0xC4),
            image: rgb(0xC4, 0x9B, 0xB0),
            archive: rgb(0xC4, 0xA4, 0x7B),
            binary: rgb(0x7F, 0x89, 0x9A),
            generic: rgb(0x8E, 0x93, 0x9C),
            ruby: rgb(0xC4, 0x8F, 0x97),
            lua: rgb(0x8F, 0x9B, 0xC4),
            vue: rgb(0x7B, 0xA8, 0x96),
            text: rgb(0xB4, 0xBC, 0xC9),
        }
    }

    /// Light palette tuned for `#F7F8FA` cards and `#FFFFFF` sheets.
    ///
    /// Folder tokens use darker slate strokes (`#6C707E`) over a soft `#E6E8EE`
    /// interior; warm accents deepen slightly to keep contrast on white surfaces.
    pub(crate) const fn light() -> Self {
        let mut palette = Self::dark();
        palette.sheet = rgb(0xFF, 0xFF, 0xFF);
        palette.sheet_edge = rgb(0xC7, 0xD2, 0xE0);
        palette.sheet_fold = rgb(0xE2, 0xE8, 0xF0);
        palette.folder_tab = rgb(0x6C, 0x70, 0x7E);
        palette.folder_body = rgb(0xE6, 0xE8, 0xEE);
        palette.folder_front = rgb(0xDD, 0xE0, 0xE8);
        palette.folder_hi = rgb(0x9A, 0x9F, 0xAD);
        palette.src = rgb(0x4F, 0x6C, 0x9A);
        palette.tests = rgb(0x4F, 0x7C, 0x62);
        palette.github = rgb(0x6F, 0x60, 0x9A);
        palette.docs = rgb(0x53, 0x79, 0x9A);
        palette.crates = rgb(0x9A, 0x65, 0x51);
        palette.apps = rgb(0x5E, 0x67, 0x9A);
        palette.scripts = rgb(0x4F, 0x7C, 0x7C);
        palette.config = rgb(0x86, 0x71, 0x9A);
        palette.assets = rgb(0x9A, 0x71, 0x86);
        palette.components = rgb(0x53, 0x7C, 0x84);
        palette.build = rgb(0x64, 0x6D, 0x7C);
        palette.deps = rgb(0x9A, 0x78, 0x51);
        palette.rust = rgb(0x9A, 0x65, 0x51);
        palette.rust_hi = rgb(0xB3, 0x82, 0x70);
        palette.typescript = rgb(0x53, 0x6F, 0x9A);
        palette.tsx = rgb(0x53, 0x7C, 0x9A);
        palette.javascript = rgb(0x9A, 0x88, 0x51);
        palette.jsx = rgb(0x9A, 0x78, 0x51);
        palette.python_blue = rgb(0x53, 0x6B, 0x9A);
        palette.python_yellow = rgb(0x9A, 0x88, 0x51);
        palette.go = rgb(0x53, 0x82, 0x88);
        palette.jvm = rgb(0x9A, 0x65, 0x71);
        palette.kotlin = rgb(0x6F, 0x60, 0x9A);
        palette.c_blue = rgb(0x4F, 0x6C, 0x9A);
        palette.cpp_indigo = rgb(0x5E, 0x67, 0x9A);
        palette.html = rgb(0x9A, 0x71, 0x55);
        palette.css = rgb(0x53, 0x7C, 0x9A);
        palette.scss = rgb(0x9A, 0x71, 0x8A);
        palette.json = rgb(0x9A, 0x84, 0x51);
        palette.yaml = rgb(0x6F, 0x60, 0x9A);
        palette.toml_slate = rgb(0x6E, 0x77, 0x84);
        palette.toml_blue = rgb(0x53, 0x79, 0x9A);
        palette.markdown = rgb(0x4F, 0x6C, 0x9A);
        palette.sql = rgb(0x4F, 0x7C, 0x62);
        palette.shell = rgb(0x4F, 0x7C, 0x6F);
        palette.git = rgb(0x9A, 0x65, 0x51);
        palette.docker = rgb(0x53, 0x74, 0x9A);
        palette.lock = rgb(0x9A, 0x78, 0x51);
        palette.license = rgb(0x4F, 0x7C, 0x6A);
        palette.env = rgb(0x6F, 0x60, 0x9A);
        palette.xml = rgb(0x9A, 0x71, 0x8A);
        palette.proto = rgb(0x4F, 0x7C, 0x7C);
        palette.graphql = rgb(0x88, 0x6F, 0x9A);
        palette.image = rgb(0x9A, 0x71, 0x86);
        palette.archive = rgb(0x9A, 0x78, 0x51);
        palette.binary = rgb(0x5B, 0x65, 0x76);
        palette.generic = rgb(0x6C, 0x74, 0x82);
        palette.ruby = rgb(0x9A, 0x65, 0x6D);
        palette.lua = rgb(0x65, 0x71, 0x9A);
        palette.vue = rgb(0x4F, 0x7C, 0x6A);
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
