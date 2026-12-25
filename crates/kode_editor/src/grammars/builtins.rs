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
            "line-comment",
            r"#[^\n]*",
            SemanticRole::Comment,
        );
    }
    if language.has_slash_line_comments() {
        add(
            definition,
            "line-comment",
            r"//[^\n]*",
            SemanticRole::Comment,
        );
    }
    if language == Language::Sql {
        add(
            definition,
            "line-comment",
            r"--[^\n]*",
            SemanticRole::Comment,
        );
    }
    if matches!(
        language,
        Language::Rust
            | Language::C
            | Language::Cpp
            | Language::CSharp
            | Language::Java
            | Language::Kotlin
            | Language::JavaScript
            | Language::TypeScript
            | Language::Jsx
            | Language::Tsx
            | Language::Go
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
        Language::JavaScript => {
            "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof let new null of return static super switch this throw true try typeof undefined var void while with yield"
        }
        Language::TypeScript => {
            "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof interface let namespace new null of private protected public readonly return static super switch this throw true try type typeof undefined var void while with yield"
        }
        Language::Jsx => {
            "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof let new null of return static super switch this throw true try typeof undefined var void while with yield"
        }
        Language::Tsx => {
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
    if words.is_empty() {
        return;
    }
    let insensitive = matches!(language, Language::Sql | Language::CMake);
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
