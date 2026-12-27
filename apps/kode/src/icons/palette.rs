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
    pub(crate) const fn dark() -> Self {
        Self {
            sheet: rgb(0x35, 0x3A, 0x43),
            sheet_edge: rgb(0x5B, 0x65, 0x77),
            sheet_fold: rgb(0x4A, 0x52, 0x61),
            glyph_light: rgb(0xF8, 0xFA, 0xFC),
            glyph_dark: rgb(0x0F, 0x17, 0x2A),
            folder_tab: rgb(0xC9, 0x96, 0x3B),
            folder_body: rgb(0xDB, 0xA7, 0x45),
            folder_front: rgb(0xE8, 0xBD, 0x5C),
            folder_hi: rgb(0xF4, 0xD2, 0x7D),
            src: rgb(0x60, 0xA5, 0xFA),
            tests: rgb(0x34, 0xD3, 0x99),
            github: rgb(0xA7, 0x8B, 0xFA),
            docs: rgb(0x38, 0xBD, 0xF8),
            crates: rgb(0xE5, 0x73, 0x47),
            apps: rgb(0x81, 0x8C, 0xF8),
            scripts: rgb(0x4A, 0xDE, 0x80),
            config: rgb(0xC0, 0x84, 0xFC),
            assets: rgb(0xFB, 0x71, 0x85),
            components: rgb(0x2D, 0xD4, 0xBF),
            build: rgb(0x94, 0xA3, 0xB8),
            deps: rgb(0xF5, 0x9E, 0x0B),
            rust: rgb(0xE5, 0x73, 0x47),
            rust_hi: rgb(0xF4, 0xA2, 0x61),
            typescript: rgb(0x3B, 0x82, 0xF6),
            tsx: rgb(0x38, 0xBD, 0xF8),
            javascript: rgb(0xFA, 0xCC, 0x15),
            jsx: rgb(0xF5, 0x9E, 0x0B),
            python_blue: rgb(0x3B, 0x82, 0xF6),
            python_yellow: rgb(0xFA, 0xCC, 0x15),
            go: rgb(0x22, 0xD3, 0xEE),
            jvm: rgb(0xFB, 0x71, 0x85),
            kotlin: rgb(0xA7, 0x8B, 0xFA),
            c_blue: rgb(0x60, 0xA5, 0xFA),
            cpp_indigo: rgb(0x81, 0x8C, 0xF8),
            html: rgb(0xF9, 0x73, 0x16),
            css: rgb(0x38, 0xBD, 0xF8),
            scss: rgb(0xEC, 0x48, 0x99),
            json: rgb(0xFB, 0xBF, 0x24),
            yaml: rgb(0xC0, 0x84, 0xFC),
            toml_slate: rgb(0x94, 0xA3, 0xB8),
            toml_blue: rgb(0x38, 0xBD, 0xF8),
            markdown: rgb(0x60, 0xA5, 0xFA),
            sql: rgb(0x34, 0xD3, 0x99),
            shell: rgb(0x4A, 0xDE, 0x80),
            git: rgb(0xF0, 0x50, 0x32),
            docker: rgb(0x24, 0x96, 0xED),
            lock: rgb(0xF5, 0x9E, 0x0B),
            license: rgb(0x10, 0xB9, 0x81),
            env: rgb(0xA7, 0x8B, 0xFA),
            xml: rgb(0xF4, 0x72, 0xB6),
            proto: rgb(0x2D, 0xD4, 0xBF),
            graphql: rgb(0xE5, 0x35, 0xAB),
            image: rgb(0xF4, 0x72, 0xB6),
            archive: rgb(0xF5, 0x9E, 0x0B),
            binary: rgb(0x64, 0x74, 0x8B),
            generic: rgb(0x94, 0xA3, 0xB8),
            ruby: rgb(0xF4, 0x3F, 0x5E),
            lua: rgb(0x81, 0x8C, 0xF8),
            vue: rgb(0x42, 0xB8, 0x83),
            text: rgb(0xCB, 0xD5, 0xE1),
        }
    }

    /// Light palette tuned for `#F7F8FA` cards and `#FFFFFF` sheets.
    pub(crate) const fn light() -> Self {
        let mut palette = Self::dark();
        palette.sheet = rgb(0xFF, 0xFF, 0xFF);
        palette.sheet_edge = rgb(0xC7, 0xD2, 0xE0);
        palette.sheet_fold = rgb(0xE2, 0xE8, 0xF0);
        palette.folder_tab = rgb(0xC7, 0x96, 0x3B);
        palette.folder_body = rgb(0xE3, 0xB4, 0x59);
        palette.folder_front = rgb(0xEF, 0xC6, 0x70);
        palette.folder_hi = rgb(0xF7, 0xD9, 0x8F);
        palette.text = rgb(0x47, 0x55, 0x69);
        palette
    }

    /// High-contrast dark palette with stronger sheet outlines and folder highlights.
    pub(crate) const fn high_contrast_dark() -> Self {
        let mut palette = Self::dark();
        palette.sheet = rgb(0x1E, 0x22, 0x2A);
        palette.sheet_edge = rgb(0x8A, 0x94, 0xA6);
        palette.sheet_fold = rgb(0x2E, 0x34, 0x40);
        palette.folder_tab = rgb(0xB9, 0x87, 0x2E);
        palette.folder_body = rgb(0xE0, 0xAC, 0x4A);
        palette.folder_front = rgb(0xF0, 0xC4, 0x65);
        palette.folder_hi = rgb(0xFF, 0xE0, 0x8A);
        palette.text = Color::WHITE;
        palette
    }

    /// High-contrast light palette with deep outlines and saturated folder edges.
    pub(crate) const fn high_contrast_light() -> Self {
        let mut palette = Self::light();
        palette.sheet_edge = rgb(0x64, 0x74, 0x8B);
        palette.sheet_fold = rgb(0xCB, 0xD5, 0xE1);
        palette.folder_tab = rgb(0x9A, 0x6C, 0x1E);
        palette.folder_body = rgb(0xD4, 0x9E, 0x3D);
        palette.folder_front = rgb(0xE6, 0xB6, 0x55);
        palette.folder_hi = rgb(0xF5, 0xCE, 0x72);
        palette.text = rgb(0x1E, 0x29, 0x3B);
        palette
    }
}
