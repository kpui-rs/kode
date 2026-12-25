// @author kongweiguang

//! Compact built-in language definitions for the bounded hybrid-DFA engine.

use crate::syntax::Language;

use super::model::{LanguageDefinition, MatcherDefinition, SemanticRole};

impl LanguageDefinition {
    /// Builds distinct grammars with language-specific matcher precedence before generic keywords.
    #[must_use]
    pub fn builtin(language: Language) -> Self {
        let mut definition = Self::new(language.id());
        add_comments(&mut definition, language);
        add_strings(&mut definition, language);
        add_numbers(&mut definition, language);
        add_language_rules(&mut definition, language);
        add_keywords(&mut definition, language);
        definition
    }
}

/// Adds comment patterns only for the selected language's actual comment syntax.
fn add_comments(definition: &mut LanguageDefinition, language: Language) {
    if language.has_hash_line_comments() {
        add(
            definition,
            "hash-comment",
            r"#[^\n]*",
            SemanticRole::Comment,
        );
    }
    if language.has_slash_line_comments() {
        add(
            definition,
            "slash-comment",
            r"//[^\n]*",
            SemanticRole::Comment,
        );
    }
    if matches!(language, Language::Sql | Language::Lua) {
        add(
            definition,
            "dash-comment",
            r"--[^\n]*",
            SemanticRole::Comment,
        );
    }
    if language == Language::Ini {
        add(
            definition,
            "semi-comment",
            r";[^\n]*",
            SemanticRole::Comment,
        );
    }
    if matches!(
        language,
        Language::Rust
            | Language::C
            | Language::Cpp
            | Language::CSharp
            | Language::Hlsl
            | Language::Glsl
            | Language::Wgsl
            | Language::Java
            | Language::Kotlin
            | Language::JavaScript
            | Language::TypeScript
            | Language::Jsx
            | Language::Tsx
            | Language::Go
            | Language::Php
            | Language::Swift
            | Language::Zig
            | Language::Json
            | Language::Css
    ) {
        add(
            definition,
            "block-comment",
            r"/\*[\s\S]*?(?:\*/|\z)",
            SemanticRole::Comment,
        );
    }
    if matches!(language, Language::Html | Language::Xml) {
        add(
            definition,
            "html-comment",
            r"<!--[\s\S]*?(?:-->|\z)",
            SemanticRole::Comment,
        );
    }
}

/// Adds escaped string patterns without assigning theme-specific style identifiers.
fn add_strings(definition: &mut LanguageDefinition, language: Language) {
    if matches!(
        language,
        Language::Markdown | Language::Html | Language::Xml | Language::GitIgnore
    ) {
        return;
    }
    add(
        definition,
        "double-string",
        r#""(?:\\.|[^"\\])*"?"#,
        SemanticRole::String,
    );
    add(
        definition,
        "single-string",
        r"'(?:\\.|[^'\\])*'?",
        SemanticRole::String,
    );
    if matches!(
        language,
        Language::JavaScript | Language::TypeScript | Language::Jsx | Language::Tsx | Language::Go
    ) {
        add(
            definition,
            "template-string",
            r#"`(?:\\.|[^`\\])*`?"#,
            SemanticRole::String,
        );
    }
}

/// Adds a numeric-literal matcher shared by source and configuration grammars.
fn add_numbers(definition: &mut LanguageDefinition, language: Language) {
    if language == Language::GitIgnore {
        return;
    }
    add(
        definition,
        "number",
        r"\b[0-9]+(?:\.[0-9]+)?\b",
        SemanticRole::Number,
    );
}

/// Adds boundary-matched keyword alternatives while keeping JSX and TSX grammars separate.
fn add_keywords(definition: &mut LanguageDefinition, language: Language) {
    let words = crate::syntax::lexer_fast::language::keyword_words(language);
    if words.is_empty() {
        return;
    }
    let insensitive = matches!(language, Language::Sql | Language::CMake | Language::Ini);
    let alternatives = words.split_ascii_whitespace().collect::<Vec<_>>().join("|");
    let pattern = if insensitive {
        format!(r"(?i)\b(?:{alternatives})\b")
    } else {
        format!(r"\b(?:{alternatives})\b")
    };
    add(definition, "keyword", pattern, SemanticRole::Keyword);
}

/// Adds the language-specific markup, JVM, and build-file rules that prevent generic fallback.
fn add_language_rules(definition: &mut LanguageDefinition, language: Language) {
    if add_markup_and_config_rules(definition, language) {
        return;
    }
    match language {
        Language::Java => {
            add(
                definition,
                "java-annotation",
                r"@[A-Za-z_][A-Za-z0-9_.]*",
                SemanticRole::Attribute,
            );
            add(
                definition,
                "java-type",
                r"\b(?:Boolean|Double|Integer|List|Long|Map|Object|Optional|Set|String)\b",
                SemanticRole::Type,
            );
        }
        Language::Kotlin => {
            add(
                definition,
                "kotlin-annotation",
                r"@[A-Za-z_][A-Za-z0-9_.]*",
                SemanticRole::Attribute,
            );
            add(
                definition,
                "kotlin-type",
                r"\b(?:Any|Boolean|Byte|Char|Double|Float|Int|List|Long|Map|MutableList|MutableMap|MutableSet|Nothing|Set|Short|String|Unit)\b",
                SemanticRole::Type,
            );
        }
        Language::Dockerfile => add(
            definition,
            "docker-instruction",
            r"(?im)^\s*(?:ADD|ARG|CMD|COPY|ENTRYPOINT|ENV|EXPOSE|FROM|HEALTHCHECK|LABEL|ONBUILD|RUN|SHELL|STOPSIGNAL|USER|VOLUME|WORKDIR)\b",
            SemanticRole::Keyword,
        ),
        Language::Makefile => add(
            definition,
            "make-target",
            r"(?m)^[^\s#:=]+\s*:",
            SemanticRole::Label,
        ),
        Language::CMake => add(
            definition,
            "cmake-command",
            r"(?i)\b(?:add_custom_command|add_custom_target|add_dependencies|add_executable|add_library|add_subdirectory|cmake_minimum_required|configure_file|find_package|include|install|message|project|set|target_link_libraries)\s*\(",
            SemanticRole::Function,
        ),
        Language::Markdown => add(
            definition,
            "markdown-fence",
            r"(?m)^\s*(?:```|~~~)[^\n]*",
            SemanticRole::MarkdownCode,
        ),
        _ => {}
    }
}

/// Adds rules for markup and configuration formats, returning `true` when matched.
fn add_markup_and_config_rules(definition: &mut LanguageDefinition, language: Language) -> bool {
    match language {
        Language::Jsx => add(
            definition,
            "jsx-tag",
            r"</?[A-Za-z][A-Za-z0-9_.:-]*",
            SemanticRole::Tag,
        ),
        Language::Tsx => {
            add(
                definition,
                "tsx-tag",
                r"</?[A-Za-z][A-Za-z0-9_.:-]*",
                SemanticRole::Tag,
            );
            add(
                definition,
                "tsx-generic-type",
                r"<[A-Z][A-Za-z0-9_]*",
                SemanticRole::Type,
            );
        }
        Language::Html => {
            add(
                definition,
                "html-tag",
                r"</?[A-Za-z][A-Za-z0-9_.:-]*",
                SemanticRole::Tag,
            );
            add(
                definition,
                "html-attribute",
                r"\b[A-Za-z_:][A-Za-z0-9_.:-]*\b",
                SemanticRole::Attribute,
            );
        }
        Language::Xml => {
            add(
                definition,
                "xml-tag",
                r"</?[?!]?[A-Za-z][A-Za-z0-9_.:-]*",
                SemanticRole::Tag,
            );
            add(
                definition,
                "xml-string",
                r#""(?:\\.|[^"\\])*"?"#,
                SemanticRole::String,
            );
            add(
                definition,
                "xml-attribute",
                r"\b[A-Za-z_:][A-Za-z0-9_.:-]*\b",
                SemanticRole::Attribute,
            );
        }
        Language::Yaml => add(
            definition,
            "yaml-key",
            r"(?m)^[ \t]*(?:-[ \t]+)?[A-Za-z0-9_.-]+:",
            SemanticRole::Property,
        ),
        Language::GitIgnore => {
            add(
                definition,
                "gitignore-negation",
                r"(?m)^![^\n]+",
                SemanticRole::Keyword,
            );
            add(
                definition,
                "gitignore-pattern",
                r"(?m)^[^\s#!\n][^\n]*",
                SemanticRole::Tag,
            );
        }
        _ => return false,
    }
    true
}

/// Appends one named matcher in the default mode.
fn add(
    definition: &mut LanguageDefinition,
    name: &str,
    pattern: impl Into<String>,
    role: SemanticRole,
) {
    definition.push_matcher(MatcherDefinition::new(name, pattern, role));
}
