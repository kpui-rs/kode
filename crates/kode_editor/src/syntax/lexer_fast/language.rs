// @author kongweiguang

//! Deterministic extension and file-name lookup for the built-in fast lexers.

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
    /// `JavaScript` source files.
    JavaScript,
    /// `TypeScript` source files.
    TypeScript,
    /// Python source files.
    Python,
    /// Go source files.
    Go,
    /// JSON and JSON-with-comments files.
    Json,
    /// TOML configuration files.
    Toml,
    /// Markdown documents.
    Markdown,
    /// POSIX and common interactive shell scripts.
    Shell,
    /// SQL source files.
    Sql,
    /// CSS stylesheets.
    Css,
    /// HTML and XML documents.
    Html,
}

impl Language {
    /// Selects a language from a path, matching common names before file extensions.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "dockerfile" | "makefile" | ".bashrc" | ".zshrc" => return Some(Self::Shell),
            "cmakelists.txt" => return Some(Self::Cpp),
            _ => {}
        }
        let extension = lower.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        match extension {
            "rs" => Some(Self::Rust),
            "c" | "h" => Some(Self::C),
            "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Some(Self::Cpp),
            "js" | "mjs" | "cjs" | "jsx" => Some(Self::JavaScript),
            "ts" | "mts" | "cts" | "tsx" => Some(Self::TypeScript),
            "py" | "pyi" => Some(Self::Python),
            "go" => Some(Self::Go),
            "json" | "jsonc" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "md" | "markdown" | "mdx" => Some(Self::Markdown),
            "sh" | "bash" | "zsh" | "fish" => Some(Self::Shell),
            "sql" => Some(Self::Sql),
            "css" | "scss" | "less" => Some(Self::Css),
            "html" | "htm" | "xml" | "xhtml" | "svg" => Some(Self::Html),
            _ => None,
        }
    }

    /// Returns the stable lowercase identifier used by `SyntaxBackend`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Python => "python",
            Self::Go => "go",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Markdown => "markdown",
            Self::Shell => "shell",
            Self::Sql => "sql",
            Self::Css => "css",
            Self::Html => "html",
        }
    }

    /// Reports whether this language nests block comments.
    pub(super) const fn nests_block_comments(self) -> bool {
        matches!(self, Self::Rust)
    }

    /// Reports whether this language has C-style line comments.
    pub(super) const fn has_slash_line_comments(self) -> bool {
        matches!(
            self,
            Self::Rust
                | Self::C
                | Self::Cpp
                | Self::JavaScript
                | Self::TypeScript
                | Self::Go
                | Self::Json
        )
    }

    /// Reports whether this language has hash-prefixed line comments.
    pub(super) const fn has_hash_line_comments(self) -> bool {
        matches!(self, Self::Python | Self::Toml | Self::Shell)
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
            "alignas auto bool break case catch char class const constexpr continue decltype delete do double else enum explicit export extern false float for friend if inline int long namespace new noexcept nullptr operator private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while"
        }
        Language::JavaScript | Language::TypeScript => {
            "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof let new null of return static super switch this throw true try typeof undefined var void while with yield interface type enum implements public private protected readonly declare namespace"
        }
        Language::Python => {
            "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda nonlocal not or pass raise return True try while with yield None"
        }
        Language::Go => {
            "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var nil true false"
        }
        Language::Json => "true false null",
        Language::Toml => "true false",
        Language::Markdown => "",
        Language::Shell => {
            "case do done elif else esac fi for function if in select then time until while"
        }
        Language::Sql => {
            "all alter and as asc begin between by case cast check column commit constraint create cross current_date current_time database default delete desc distinct drop else end except exists false fetch for foreign from full grant group having in index inner insert intersect into is join left like limit not null offset on or order outer primary references right rollback select set table then true union unique update using values view when where with"
        }
        Language::Css | Language::Html => "",
    };
    words.split_ascii_whitespace().any(|candidate| {
        candidate == word || (language == Language::Sql && candidate.eq_ignore_ascii_case(word))
    })
}

/// Returns whether an identifier is a built-in type name in the selected language.
pub(super) fn is_type(language: Language, word: &str) -> bool {
    match language {
        Language::Rust => matches!(
            word,
            "bool"
                | "char"
                | "str"
                | "String"
                | "Option"
                | "Result"
                | "Vec"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "isize"
                | "f32"
                | "f64"
        ),
        Language::C | Language::Cpp => matches!(
            word,
            "bool"
                | "char"
                | "double"
                | "float"
                | "int"
                | "long"
                | "short"
                | "size_t"
                | "void"
                | "wchar_t"
        ),
        Language::JavaScript | Language::TypeScript => matches!(
            word,
            "Array"
                | "BigInt"
                | "Boolean"
                | "Date"
                | "Map"
                | "Number"
                | "Object"
                | "Promise"
                | "Set"
                | "String"
                | "Symbol"
                | "unknown"
                | "never"
        ),
        Language::Python => matches!(
            word,
            "bool" | "dict" | "float" | "int" | "list" | "object" | "set" | "str" | "tuple"
        ),
        Language::Go => matches!(
            word,
            "bool"
                | "byte"
                | "complex128"
                | "error"
                | "float32"
                | "float64"
                | "int"
                | "int64"
                | "rune"
                | "string"
                | "uint"
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    /// Locks extension and special-file lookup to deterministic language choices.
    #[test]
    fn file_lookup_is_case_insensitive_and_handles_special_names() {
        assert_eq!(Language::from_path("src/main.RS"), Some(Language::Rust));
        assert_eq!(Language::from_path("Dockerfile"), Some(Language::Shell));
        assert_eq!(
            Language::from_path("docs/ReadMe.MD"),
            Some(Language::Markdown)
        );
        assert_eq!(Language::from_path("unknown.bin"), None);
    }
}
