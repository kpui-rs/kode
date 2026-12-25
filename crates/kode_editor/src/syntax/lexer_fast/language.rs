// @author kongweiguang

//! Exact extension, special-file, and shebang lookup for built-in language lexers.

mod tables;

pub(crate) use self::tables::keyword_words;
pub(super) use self::tables::{is_keyword, is_shader_semantic_or_builtin, is_type};

/// Built-in source language selected by a stable extension or well-known file name.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    C,
    Cpp,
    CSharp,
    Hlsl,
    Glsl,
    Wgsl,
    JavaScript,
    TypeScript,
    Jsx,
    Tsx,
    Python,
    Go,
    Java,
    Kotlin,
    Lua,
    Ruby,
    Php,
    Swift,
    Zig,
    Json,
    Toml,
    Yaml,
    Ini,
    Markdown,
    Shell,
    PowerShell,
    Sql,
    Css,
    Html,
    Xml,
    GitIgnore,
    Dockerfile,
    Makefile,
    CMake,
}

impl Language {
    /// Stable built-in language inventory used to seed a grammar registry.
    pub const ALL: [Self; 35] = [
        Self::Rust,
        Self::C,
        Self::Cpp,
        Self::CSharp,
        Self::Hlsl,
        Self::Glsl,
        Self::Wgsl,
        Self::JavaScript,
        Self::TypeScript,
        Self::Jsx,
        Self::Tsx,
        Self::Python,
        Self::Go,
        Self::Java,
        Self::Kotlin,
        Self::Lua,
        Self::Ruby,
        Self::Php,
        Self::Swift,
        Self::Zig,
        Self::Json,
        Self::Toml,
        Self::Yaml,
        Self::Ini,
        Self::Markdown,
        Self::Shell,
        Self::PowerShell,
        Self::Sql,
        Self::Css,
        Self::Html,
        Self::Xml,
        Self::GitIgnore,
        Self::Dockerfile,
        Self::Makefile,
        Self::CMake,
    ];

    /// Selects a language from a path, matching exact special names before extensions.
    ///
    /// Returns `None` for unknown extensions so callers can fall back to plain text
    /// without syntax highlighting. Unknown files are never silently defaulted to Rust.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "dockerfile" => return Some(Self::Dockerfile),
            _ if lower.starts_with("dockerfile.") => return Some(Self::Dockerfile),
            "makefile" | "gnumakefile" | "bsdmakefile" => return Some(Self::Makefile),
            "gemfile" | "rakefile" => return Some(Self::Ruby),
            "cmakelists.txt" => return Some(Self::CMake),
            "pom.xml" => return Some(Self::Xml),
            ".bashrc" | ".zshrc" => return Some(Self::Shell),
            ".gitignore" | ".dockerignore" | ".editorconfig" => return Some(Self::GitIgnore),
            ".env" => return Some(Self::Ini),
            _ if lower.starts_with(".env.") => return Some(Self::Ini),
            _ => {}
        }
        let extension = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        match extension {
            "rs" => Some(Self::Rust),
            "c" | "h" => Some(Self::C),
            "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Some(Self::Cpp),
            "cs" => Some(Self::CSharp),
            "hlsl" | "hlsli" | "fx" | "fxh" => Some(Self::Hlsl),
            "glsl" | "vert" | "frag" | "comp" | "geom" | "tesc" | "tese" => Some(Self::Glsl),
            "wgsl" => Some(Self::Wgsl),
            "js" | "mjs" | "cjs" => Some(Self::JavaScript),
            "jsx" => Some(Self::Jsx),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "py" | "pyi" => Some(Self::Python),
            "go" => Some(Self::Go),
            "java" => Some(Self::Java),
            "kt" | "kts" => Some(Self::Kotlin),
            "lua" => Some(Self::Lua),
            "rb" | "rake" | "gemspec" => Some(Self::Ruby),
            "php" | "phtml" => Some(Self::Php),
            "swift" => Some(Self::Swift),
            "zig" | "zon" => Some(Self::Zig),
            "json" | "jsonc" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "yml" | "yaml" => Some(Self::Yaml),
            "ini" | "cfg" | "conf" | "env" => Some(Self::Ini),
            "md" | "markdown" | "mdx" => Some(Self::Markdown),
            "sh" | "bash" | "zsh" | "fish" => Some(Self::Shell),
            "ps1" | "psm1" | "psd1" => Some(Self::PowerShell),
            "sql" => Some(Self::Sql),
            "css" | "scss" | "less" => Some(Self::Css),
            "html" | "htm" | "xhtml" => Some(Self::Html),
            "xml" | "xsd" | "xsl" | "svg" | "pom" => Some(Self::Xml),
            "cmake" => Some(Self::CMake),
            _ => None,
        }
    }

    /// Resolves a language from a path, falling back to a leading `#!` shebang line.
    #[must_use]
    pub fn from_path_or_shebang(path: &str, first_line: Option<&str>) -> Option<Self> {
        Self::from_path(path).or_else(|| first_line.and_then(Self::from_shebang))
    }

    /// Detects common scripting languages from a Unix `#!` shebang line.
    #[must_use]
    pub fn from_shebang(first_line: &str) -> Option<Self> {
        let rest = first_line.trim_start().strip_prefix("#!")?.trim();
        let lower = rest.to_ascii_lowercase();
        let mut parts = lower.split_ascii_whitespace();
        let first = parts.next()?;
        let exe = first.rsplit('/').next().unwrap_or(first);
        let target = if exe == "env" {
            let next = parts.find(|tok| !tok.starts_with('-'))?;
            next.rsplit('/').next().unwrap_or(next)
        } else {
            exe
        };
        match target {
            "python" | "python3" | "python2" => Some(Self::Python),
            "sh" | "bash" | "zsh" | "dash" | "fish" | "ash" => Some(Self::Shell),
            "pwsh" | "powershell" => Some(Self::PowerShell),
            "node" | "nodejs" | "deno" | "bun" => Some(Self::JavaScript),
            "ts-node" => Some(Self::TypeScript),
            "rust-script" => Some(Self::Rust),
            "lua" | "luajit" => Some(Self::Lua),
            "ruby" => Some(Self::Ruby),
            "php" => Some(Self::Php),
            "swift" => Some(Self::Swift),
            _ => None,
        }
    }

    /// Returns the human-readable language display name for the status bar.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Hlsl => "HLSL",
            Self::Glsl => "GLSL",
            Self::Wgsl => "WGSL",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Jsx => "JSX",
            Self::Tsx => "TSX",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Lua => "Lua",
            Self::Ruby => "Ruby",
            Self::Php => "PHP",
            Self::Swift => "Swift",
            Self::Zig => "Zig",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Ini => "INI",
            Self::Markdown => "Markdown",
            Self::Shell => "Shell",
            Self::PowerShell => "PowerShell",
            Self::Sql => "SQL",
            Self::Css => "CSS",
            Self::Html => "HTML",
            Self::Xml => "XML",
            Self::GitIgnore => "GitIgnore",
            Self::Dockerfile => "Dockerfile",
            Self::Makefile => "Makefile",
            Self::CMake => "CMake",
        }
    }

    /// Returns the stable lowercase identifier used by syntax providers.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::CSharp => "csharp",
            Self::Hlsl => "hlsl",
            Self::Glsl => "glsl",
            Self::Wgsl => "wgsl",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Jsx => "jsx",
            Self::Tsx => "tsx",
            Self::Python => "python",
            Self::Go => "go",
            Self::Java => "java",
            Self::Kotlin => "kotlin",
            Self::Lua => "lua",
            Self::Ruby => "ruby",
            Self::Php => "php",
            Self::Swift => "swift",
            Self::Zig => "zig",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Ini => "ini",
            Self::Markdown => "markdown",
            Self::Shell => "shell",
            Self::PowerShell => "powershell",
            Self::Sql => "sql",
            Self::Css => "css",
            Self::Html => "html",
            Self::Xml => "xml",
            Self::GitIgnore => "gitignore",
            Self::Dockerfile => "dockerfile",
            Self::Makefile => "makefile",
            Self::CMake => "cmake",
        }
    }

    /// Reports whether this language nests block comments.
    pub(super) const fn nests_block_comments(self) -> bool {
        matches!(self, Self::Rust | Self::Kotlin | Self::Wgsl | Self::Swift)
    }

    /// Reports whether this language has C-style line comments.
    pub(crate) const fn has_slash_line_comments(self) -> bool {
        matches!(
            self,
            Self::Rust
                | Self::C
                | Self::Cpp
                | Self::CSharp
                | Self::Hlsl
                | Self::Glsl
                | Self::Wgsl
                | Self::Java
                | Self::Kotlin
                | Self::JavaScript
                | Self::TypeScript
                | Self::Jsx
                | Self::Tsx
                | Self::Go
                | Self::Php
                | Self::Swift
                | Self::Zig
                | Self::Json
        )
    }

    /// Reports whether this language has hash-prefixed line comments.
    pub(crate) const fn has_hash_line_comments(self) -> bool {
        matches!(
            self,
            Self::Python
                | Self::Ruby
                | Self::Php
                | Self::Toml
                | Self::Yaml
                | Self::Ini
                | Self::GitIgnore
                | Self::Shell
                | Self::PowerShell
                | Self::Dockerfile
                | Self::Makefile
                | Self::CMake
        )
    }
}

/// Language resolution result with an explicit plain-text fallback for unknown files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageResolution {
    /// A built-in syntax-highlighted language was matched.
    Highlighted(Language),
    /// No built-in language matched; render as plain text without highlighting.
    PlainText,
}

impl LanguageResolution {
    /// Resolves a path to a language or the plain-text fallback.
    #[must_use]
    pub fn from_path(path: &str) -> Self {
        Language::from_path(path).map_or(Self::PlainText, Self::Highlighted)
    }

    /// Returns `true` when this resolution should skip syntax highlighting entirely.
    #[must_use]
    pub const fn is_plain_text(self) -> bool {
        matches!(self, Self::PlainText)
    }

    /// Returns the matched language when highlighting applies.
    #[must_use]
    pub const fn language(self) -> Option<Language> {
        match self {
            Self::Highlighted(language) => Some(language),
            Self::PlainText => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Language, LanguageResolution};

    #[test]
    fn unknown_extensions_fall_back_to_plain_text() {
        assert_eq!(Language::from_path("file.xyz"), None);
        assert_eq!(Language::from_path("Makefile.custom"), None);
        assert_eq!(Language::from_path("README"), None);
        assert_eq!(Language::from_path("no_extension"), None);
        assert_eq!(
            LanguageResolution::from_path("file.xyz"),
            LanguageResolution::PlainText
        );
        assert!(LanguageResolution::from_path("file.xyz").is_plain_text());
        assert_eq!(
            LanguageResolution::from_path("main.rs"),
            LanguageResolution::Highlighted(Language::Rust)
        );
    }

    #[test]
    fn file_lookup_keeps_special_and_markup_languages_distinct() {
        assert_eq!(Language::from_path("src/main.RS"), Some(Language::Rust));
        assert_eq!(Language::from_path("Dockerfile"), Some(Language::Dockerfile));
        assert_eq!(Language::from_path("Dockerfile.dev"), Some(Language::Dockerfile));
        assert_eq!(Language::from_path("Makefile"), Some(Language::Makefile));
        assert_eq!(Language::from_path("CMakeLists.txt"), Some(Language::CMake));
        assert_eq!(Language::from_path("Gemfile"), Some(Language::Ruby));
        assert_eq!(Language::from_path(".env"), Some(Language::Ini));
        assert_eq!(Language::from_path(".env.local"), Some(Language::Ini));
        assert_eq!(Language::from_path("src/view.jsx"), Some(Language::Jsx));
        assert_eq!(Language::from_path("src/view.tsx"), Some(Language::Tsx));
        assert_eq!(Language::from_path("docs/ReadMe.MD"), Some(Language::Markdown));
    }

    #[test]
    fn required_and_shader_extensions_resolve_accurately() {
        let cases = [
            ("a.rs", Language::Rust),
            ("a.ts", Language::TypeScript),
            ("a.py", Language::Python),
            ("a.go", Language::Go),
            ("a.c", Language::C),
            ("a.cpp", Language::Cpp),
            ("a.toml", Language::Toml),
            ("a.json", Language::Json),
            ("a.md", Language::Markdown),
            ("quad.hlsl", Language::Hlsl),
            ("common.hlsli", Language::Hlsl),
            ("effect.fx", Language::Hlsl),
            ("main.glsl", Language::Glsl),
            ("quad.vert", Language::Glsl),
            ("quad.frag", Language::Glsl),
            ("pass.comp", Language::Glsl),
            ("shader.wgsl", Language::Wgsl),
            ("script.lua", Language::Lua),
            ("app.rb", Language::Ruby),
            ("index.php", Language::Php),
            ("main.swift", Language::Swift),
            ("build.zig", Language::Zig),
            ("config.ini", Language::Ini),
            ("app.cfg", Language::Ini),
            ("nginx.conf", Language::Ini),
            ("local.env", Language::Ini),
        ];
        for (path, expected) in cases {
            assert_eq!(Language::from_path(path), Some(expected), "failed on {path}");
        }
        assert_eq!(Language::from_shebang("#!/usr/bin/env lua"), Some(Language::Lua));
        assert_eq!(Language::from_shebang("#!/usr/bin/ruby"), Some(Language::Ruby));
        assert_eq!(Language::from_shebang("#!/usr/bin/env php"), Some(Language::Php));
        assert_eq!(Language::from_shebang("#!/usr/bin/env swift"), Some(Language::Swift));
    }
}
