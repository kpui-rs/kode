// @author kongweiguang

//! Zero-LSP declaration outlines and code-only candidate reference indexing.

use std::collections::BTreeSet;

use crate::grammars::{GrammarError, SemanticToken, SyntaxProvider};
use crate::navigation::{
    ByteSpan, NavigationIndex, NavigationTarget, ReferenceCandidate, SymbolKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LexemeKind<'a> {
    Word(&'a str),
    Other,
    Excluded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lexeme<'a> {
    kind: LexemeKind<'a>,
    range: ByteSpan,
    line: u64,
}

/// Local declaration outline and best-effort code reference candidates without an LSP server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalSymbolIndex {
    language_id: String,
    navigation: NavigationIndex,
}

impl LocalSymbolIndex {
    /// Builds a local outline from a syntax provider's comment and string token ranges.
    pub fn build(provider: &dyn SyntaxProvider, source: &str) -> Result<Self, GrammarError> {
        let tokens = provider.tokenize(source)?;
        Self::from_tokens(provider.language_id(), source, &tokens)
    }

    /// Builds declarations and candidate references from pre-tokenized semantic ranges.
    pub fn from_tokens(
        language_id: &str,
        source: &str,
        tokens: &[SemanticToken],
    ) -> Result<Self, GrammarError> {
        let lexemes = collect_code_lexemes(source, tokens)?;
        let mut index = NavigationIndex::new();
        let mut declarations: BTreeSet<&str> = BTreeSet::new();
        let mut declaration_ranges = BTreeSet::new();
        for position in 0..lexemes.len() {
            let LexemeKind::Word(word) = lexemes[position].kind else {
                continue;
            };
            let Some(kind) = declaration_kind(word) else {
                continue;
            };
            let Some(name_lexeme) = declaration_name(&lexemes, position, kind) else {
                continue;
            };
            let LexemeKind::Word(name) = name_lexeme.kind else {
                continue;
            };
            let target =
                NavigationTarget::new(name.to_owned(), kind, name_lexeme.range, name_lexeme.line);
            declarations.insert(name);
            declaration_ranges.insert(name_lexeme.range);
            index.push_target(target);
        }
        for lexeme in &lexemes {
            if let LexemeKind::Word(name) = lexeme.kind
                && declarations.contains(name)
                && !declaration_ranges.contains(&lexeme.range)
            {
                index.push_reference(name, lexeme.range);
            }
        }
        Ok(Self {
            language_id: language_id.to_owned(),
            navigation: index,
        })
    }

    /// Returns the provider language identifier associated with the index.
    #[must_use]
    pub fn language_id(&self) -> &str {
        &self.language_id
    }

    /// Returns declaration targets in source order for an outline view.
    #[must_use]
    pub fn declarations(&self) -> &[NavigationTarget] {
        self.navigation.targets()
    }

    /// Returns code-only candidate references for a locally declared symbol.
    #[must_use]
    pub fn candidate_references(&self, name: &str) -> &[ReferenceCandidate] {
        self.navigation.references(name)
    }

    /// Resolves an identifier byte to its narrowest local declaration target.
    #[must_use]
    pub fn declaration_at(&self, byte_offset: u64) -> Option<&NavigationTarget> {
        self.navigation.target_at(byte_offset)
    }

    /// Returns the first source-order declaration for a local name.
    #[must_use]
    pub fn first_declaration(&self, name: &str) -> Option<&NavigationTarget> {
        self.navigation
            .targets()
            .iter()
            .find(|target| target.name() == name)
    }
}

/// Collects borrowed identifiers and barriers while skipping strings, comments, and code spans.
fn collect_code_lexemes<'a>(
    source: &'a str,
    tokens: &[SemanticToken],
) -> Result<Vec<Lexeme<'a>>, GrammarError> {
    let mut lexemes = Vec::new();
    let mut token_index = 0_usize;
    let mut line = 0_u64;
    let mut cursor = 0_usize;
    while cursor < source.len() {
        let byte_offset = u64::try_from(cursor).map_err(|_| GrammarError::OffsetOverflow)?;
        while tokens
            .get(token_index)
            .is_some_and(|token| token.range().end <= byte_offset)
        {
            token_index = token_index.saturating_add(1);
        }
        if let Some(token) = tokens.get(token_index)
            && token.range().start <= byte_offset
            && token.role().hides_structure()
        {
            let range = token.range();
            let end = usize::try_from(range.end).map_err(|_| GrammarError::OffsetOverflow)?;
            if end <= cursor || end > source.len() || !source.is_char_boundary(end) {
                return Err(GrammarError::InvalidState);
            }
            lexemes.push(Lexeme {
                kind: LexemeKind::Excluded,
                range: ByteSpan::new(range.start, range.end).ok_or(GrammarError::InvalidState)?,
                line,
            });
            let newline_count = source[cursor..end]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count();
            line = line.saturating_add(
                u64::try_from(newline_count).map_err(|_| GrammarError::OffsetOverflow)?,
            );
            cursor = end;
            continue;
        }
        let character = source
            .get(cursor..)
            .and_then(|tail| tail.chars().next())
            .ok_or(GrammarError::InvalidState)?;
        let width = character.len_utf8();
        if character == '\n' {
            line = line.saturating_add(1);
            cursor = cursor.saturating_add(width);
            continue;
        }
        if character.is_whitespace() {
            cursor = cursor.saturating_add(width);
            continue;
        }
        let start = cursor;
        if is_identifier_start(character) {
            cursor = cursor.saturating_add(width);
            while let Some(next) = source.get(cursor..).and_then(|tail| tail.chars().next()) {
                if !is_identifier_continue(next) {
                    break;
                }
                cursor = cursor.saturating_add(next.len_utf8());
            }
            let name = source
                .get(start..cursor)
                .ok_or(GrammarError::InvalidState)?;
            lexemes.push(Lexeme {
                kind: LexemeKind::Word(name),
                range: span(start, cursor)?,
                line,
            });
        } else {
            cursor = cursor.saturating_add(width);
            lexemes.push(Lexeme {
                kind: LexemeKind::Other,
                range: span(start, cursor)?,
                line,
            });
        }
    }
    Ok(lexemes)
}

/// Finds a declaration's immediate identifier while respecting punctuation barriers.
fn declaration_name<'a>(
    lexemes: &'a [Lexeme<'a>],
    keyword_index: usize,
    kind: SymbolKind,
) -> Option<&'a Lexeme<'a>> {
    if kind == SymbolKind::Impl {
        let mut cursor = keyword_index.saturating_add(1);
        while let Some(lexeme) = lexemes.get(cursor) {
            if lexeme.kind == LexemeKind::Other {
                if let Some(Lexeme {
                    kind: LexemeKind::Word(_),
                    ..
                }) = lexemes.get(cursor.saturating_add(1))
                {
                    cursor = cursor.saturating_add(1);
                    continue;
                }
                return None;
            }
            return matches!(&lexeme.kind, LexemeKind::Word(_)).then_some(lexeme);
        }
        return None;
    }
    let next = lexemes.get(keyword_index.saturating_add(1))?;
    matches!(&next.kind, LexemeKind::Word(_)).then_some(next)
}

/// Maps declaration introducers shared by the built-in language families.
fn declaration_kind(word: &str) -> Option<SymbolKind> {
    match word {
        "fn" | "func" | "function" | "def" => Some(SymbolKind::Function),
        "struct" => Some(SymbolKind::Struct),
        "enum" => Some(SymbolKind::Enum),
        "trait" => Some(SymbolKind::Trait),
        "impl" => Some(SymbolKind::Impl),
        "class" => Some(SymbolKind::Class),
        "interface" => Some(SymbolKind::Interface),
        "type" => Some(SymbolKind::TypeAlias),
        "const" => Some(SymbolKind::Constant),
        _ => None,
    }
}

/// Returns whether a Unicode scalar may begin a source identifier.
fn is_identifier_start(character: char) -> bool {
    character == '_' || character.is_alphabetic()
}

/// Returns whether a Unicode scalar may continue a source identifier.
fn is_identifier_continue(character: char) -> bool {
    is_identifier_start(character) || character.is_numeric()
}

/// Converts host-sized source offsets to a checked 64-bit byte span.
fn span(start: usize, end: usize) -> Result<ByteSpan, GrammarError> {
    let start = u64::try_from(start).map_err(|_| GrammarError::OffsetOverflow)?;
    let end = u64::try_from(end).map_err(|_| GrammarError::OffsetOverflow)?;
    ByteSpan::new(start, end).ok_or(GrammarError::InvalidState)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::LocalSymbolIndex;
    use crate::grammars::{GrammarError, GrammarRegistry, LanguageDefinition};

    /// Retries only transient compile-slot pressure in parallel test execution.
    fn install_rust_provider(registry: &GrammarRegistry) {
        for _ in 0..10_000 {
            match registry.hot_reload(LanguageDefinition::builtin(crate::Language::Rust)) {
                Err(GrammarError::CompilationConcurrencyLimit { .. }) => thread::yield_now(),
                result => {
                    assert!(result.is_ok());
                    return;
                }
            }
        }
        panic!("grammar compile permit did not become available");
    }

    /// Verifies local declarations and candidate references exclude string and comment contents.
    #[test]
    fn local_outline_skips_identifiers_in_strings_and_comments() {
        let registry = GrammarRegistry::new();
        install_rust_provider(&registry);
        let provider = registry.get("rust").unwrap();
        let source = concat!(
            "fn real_name() {\n",
            "    let text = \"fn fake_string() {}\";\n",
            "    // fn fake_line_comment() {}\n",
            "    /* struct FakeBlock {} */\n",
            "    real_name();\n",
            "}\n",
        );
        let index = LocalSymbolIndex::build(provider.as_ref(), source).unwrap();
        let names = index
            .declarations()
            .iter()
            .map(|target| target.name())
            .collect::<Vec<_>>();
        assert!(names.contains(&"real_name"));
        assert!(!names.contains(&"fake_string"));
        assert!(!names.contains(&"fake_line_comment"));
        assert!(!names.contains(&"FakeBlock"));
        assert_eq!(index.candidate_references("real_name").len(), 2);
    }
}
