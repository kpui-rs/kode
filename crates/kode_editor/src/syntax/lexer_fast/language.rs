// @author kongweiguang

//! Exact extension and special-file lookup for built-in language lexers.

/// Built-in source language selected by a stable extension or well-known file name.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    /// Rust source and macro files.
    Rust,
    /// C source files.
    C,
    /// C and C++ header or source files.
    Cpp,
    /// C# source files.
    CSharp,
    /// `JavaScript` source files.
    JavaScript,
    /// `TypeScript` source files.
    TypeScript,
    /// `JavaScript` with JSX markup.
    Jsx,
    /// `TypeScript` with JSX markup and type syntax.
    Tsx,
    /// Python source files.
    Python,
    /// Go source files.
    Go,
    /// Java source files.
    Java,
    /// Kotlin source and script files.
    Kotlin,
    /// JSON and JSON-with-comments files.
    Json,
    /// TOML configuration files.
    Toml,
    /// YAML configuration files.
    Yaml,
    /// Markdown documents.
    Markdown,
    /// POSIX and common interactive shell scripts.
    Shell,
    /// `PowerShell` scripts and module manifests.
    PowerShell,
    /// SQL source files.
    Sql,
    /// CSS and compatible stylesheet files.
    Css,
    /// HTML documents.
    Html,
    /// XML documents and schema/stylesheet/vector variants.
    Xml,
    /// Ignore and editor configuration files using hash comments.
    GitIgnore,
    /// Docker build instructions.
    Dockerfile,
    /// Make and GNU Make build descriptions.
    Makefile,
    /// `CMake` build descriptions.
    CMake,
}

impl Language {
    /// Stable built-in language inventory used to seed a grammar registry.
    pub const ALL: [Self; 26] = [
        Self::Rust,
        Self::C,
        Self::Cpp,
        Self::CSharp,
        Self::JavaScript,
        Self::TypeScript,
        Self::Jsx,
        Self::Tsx,
        Self::Python,
        Self::Go,
        Self::Java,
        Self::Kotlin,
        Self::Json,
        Self::Toml,
        Self::Yaml,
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
            "cmakelists.txt" => return Some(Self::CMake),
            "pom.xml" => return Some(Self::Xml),
            ".bashrc" | ".zshrc" => return Some(Self::Shell),
            ".gitignore" | ".dockerignore" | ".editorconfig" => return Some(Self::GitIgnore),
            _ => {}
        }
        let extension = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        match extension {
            "rs" => Some(Self::Rust),
            "c" | "h" => Some(Self::C),
            "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Some(Self::Cpp),
            "cs" => Some(Self::CSharp),
            "js" | "mjs" | "cjs" => Some(Self::JavaScript),
            "jsx" => Some(Self::Jsx),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "py" | "pyi" => Some(Self::Python),
            "go" => Some(Self::Go),
            "java" => Some(Self::Java),
            "kt" | "kts" => Some(Self::Kotlin),
            "json" | "jsonc" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "yml" | "yaml" => Some(Self::Yaml),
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
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Jsx => "JSX",
            Self::Tsx => "TSX",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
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
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Jsx => "jsx",
            Self::Tsx => "tsx",
            Self::Python => "python",
            Self::Go => "go",
            Self::Java => "java",
            Self::Kotlin => "kotlin",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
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
        matches!(self, Self::Rust | Self::Kotlin)
    }

    /// Reports whether this language has C-style line comments.
    pub(crate) const fn has_slash_line_comments(self) -> bool {
        matches!(
            self,
            Self::Rust
                | Self::C
                | Self::Cpp
                | Self::CSharp
                | Self::Java
                | Self::Kotlin
                | Self::JavaScript
                | Self::TypeScript
                | Self::Jsx
                | Self::Tsx
                | Self::Go
                | Self::Json
        )
    }

    /// Reports whether this language has hash-prefixed line comments.
    pub(crate) const fn has_hash_line_comments(self) -> bool {
        matches!(
            self,
            Self::Python
                | Self::Toml
                | Self::Yaml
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
    ///
    /// Unknown extensions (`.xyz`, `Makefile.custom`, extensionless names) resolve to
    /// [`LanguageResolution::PlainText`], never to Rust or any other default language.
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

/// Returns whether an identifier is a reserved keyword in the selected language.
pub(super) fn is_keyword(language: Language, word: &str) -> bool {
    let words = match language {
        Language::Rust => {
            "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true type unsafe use where while"
        }
        Language::C => {
            "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while _Bool _Complex"
        }
        Language::Cpp => {
            "alignas auto bool break case catch char class const constexpr continue decltype delete do double else enum explicit export extern false float for friend if inline int long namespace new noexcept nullptr operator private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union using virtual void volatile while"
        }
        Language::CSharp => {
            "abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach goto if implicit in int interface internal is lock long namespace new null object operator out override params private protected public readonly ref return sbyte sealed short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile while"
        }
        Language::JavaScript | Language::Jsx => {
            "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof let new null of return static super switch this throw true try typeof undefined var void while with yield"
        }
        Language::TypeScript | Language::Tsx => {
            "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof interface let namespace new null of private protected public readonly return static super switch this throw true try type typeof undefined var void while with yield"
        }
        Language::Python => {
            "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda nonlocal not or pass raise return True try while with yield None"
        }
        Language::Go => {
            "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var nil true false"
        }
        Language::Java => {
            "abstract assert boolean break byte case catch char class const continue default do double else enum extends false final finally float for goto if implements import instanceof int interface long native new null package permits private protected public record return sealed short static strictfp super switch synchronized this throw throws transient true try var void volatile while"
        }
        Language::Kotlin => {
            "abstract actual annotation as break by catch class companion const constructor continue crossinline data delegate do dynamic else enum expect external false final finally for fun get if import in infix init inline inner interface internal is lateinit noinline null object open operator out override package private protected public reified return sealed set super suspend tailrec this throw true try typealias typeof val var vararg when where while"
        }
        Language::Json => "true false null",
        Language::Toml => "true false",
        Language::Yaml => "true false null yes no on off",
        Language::Markdown
        | Language::Css
        | Language::Html
        | Language::Xml
        | Language::GitIgnore => "",
        Language::Shell => {
            "case do done elif else esac fi for function if in select then time until while"
        }
        Language::PowerShell => {
            "begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for foreach from function if in param process return switch throw trap try until using var while"
        }
        Language::Dockerfile => {
            "add arg cmd copy entrypoint env expose from healthcheck label maintainer onbuild run shell stop_signal user volume workdir"
        }
        Language::Makefile => {
            "define endef else endif export ifdef ifeq ifndef ifneq include override private sinclude undefine unexport vpath"
        }
        Language::CMake => {
            "add_compile_definitions add_executable add_library add_subdirectory cmake_minimum_required configure_file find_package include install message project set target_compile_definitions target_include_directories target_link_libraries"
        }
        Language::Sql => {
            "all alter and as asc begin between by case cast check column commit constraint create cross current_date current_time database default delete desc distinct drop else end except exists false fetch for foreign from full grant group having in index inner insert intersect into is join left like limit not null offset on or order outer primary references right rollback select set table then true union unique update using values view when where with"
        }
    };
    words.split_ascii_whitespace().any(|candidate| {
        candidate == word || (language == Language::Sql && candidate.eq_ignore_ascii_case(word))
    })
}

/// Returns whether an identifier is a built-in type name in the selected language.
pub(super) fn is_type(language: Language, word: &str) -> bool {
    let types = match language {
        Language::Rust => {
            "bool char str String Option Result Vec u8 u16 u32 u64 usize i8 i16 i32 i64 isize f32 f64"
        }
        Language::C | Language::Cpp | Language::CSharp => {
            "bool char double float int long short size_t void wchar_t string object"
        }
        Language::JavaScript | Language::TypeScript | Language::Jsx | Language::Tsx => {
            "Array BigInt Boolean Date Map Number Object Promise Set String Symbol unknown never"
        }
        Language::Python => "bool dict float int list object set str tuple",
        Language::Go => "bool byte complex128 error float32 float64 int int64 rune string uint",
        Language::Java => {
            "boolean byte char double float int long short void Boolean Double Integer List Long Map Object Optional Set String"
        }
        Language::Kotlin => {
            "Any Boolean Byte Char Double Float Int List Long Map MutableList MutableMap MutableSet Nothing Set Short String Unit"
        }
        _ => return false,
    };
    types
        .split_ascii_whitespace()
        .any(|candidate| candidate == word)
}

#[cfg(test)]
mod tests {
    use super::{Language, LanguageResolution};

    /// Unknown extensions and special-file variants resolve to plain text, never Rust.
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
        assert_eq!(
            LanguageResolution::from_path("Makefile.custom"),
            LanguageResolution::PlainText
        );
        assert_eq!(
            LanguageResolution::from_path("main.rs"),
            LanguageResolution::Highlighted(Language::Rust)
        );
        assert!(LanguageResolution::from_path("file.xyz").is_plain_text());
        assert_eq!(LanguageResolution::from_path("file.xyz").language(), None);
        assert_eq!(
            LanguageResolution::from_path("main.rs").language(),
            Some(Language::Rust)
        );
    }

    /// Locks extension lookup and special names to distinct grammar identities.
    #[test]
    fn file_lookup_keeps_special_and_markup_languages_distinct() {
        assert_eq!(Language::from_path("src/main.RS"), Some(Language::Rust));
        assert_eq!(
            Language::from_path("Dockerfile"),
            Some(Language::Dockerfile)
        );
        assert_eq!(
            Language::from_path("Dockerfile.dev"),
            Some(Language::Dockerfile)
        );
        assert_eq!(Language::from_path("Makefile"), Some(Language::Makefile));
        assert_eq!(Language::from_path("CMakeLists.txt"), Some(Language::CMake));
        assert_eq!(Language::from_path("src/view.jsx"), Some(Language::Jsx));
        assert_eq!(Language::from_path("src/view.tsx"), Some(Language::Tsx));
        assert_eq!(
            Language::from_path("src/view.js"),
            Some(Language::JavaScript)
        );
        assert_eq!(
            Language::from_path("src/view.ts"),
            Some(Language::TypeScript)
        );
        assert_eq!(
            Language::from_path("docs/ReadMe.MD"),
            Some(Language::Markdown)
        );
        assert_eq!(Language::from_path("unknown.bin"), None);
    }

    /// Checks the full required extension sample stays mapped to stable language identifiers.
    #[test]
    fn required_extensions_resolve_without_generic_fallbacks() {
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
        ];
        for (path, expected) in cases {
            assert_eq!(Language::from_path(path), Some(expected));
        }
        assert_ne!(Language::from_path("a.jsx"), Language::from_path("a.js"));
        assert_ne!(Language::from_path("a.tsx"), Language::from_path("a.ts"));
    }
}
