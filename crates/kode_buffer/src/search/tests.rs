// @author kongweiguang

//! Search kernel tests for literal streaming, exact regex, and zero-length advances.

use super::*;

#[test]
fn literal_search_uses_exact_byte_matching_and_unicode_case_folding() {
    let buffer =
        TextBuffer::new("Straße STRASSE Ωμέγα ωΜΈΓΑ").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let sharp_s = SearchQuery::Literal {
        needle: "straße".to_string(),
        case_sensitive: false,
    };
    let greek = SearchQuery::Literal {
        needle: "ωμέγα".to_string(),
        case_sensitive: false,
    };
    assert_eq!(
        sharp_s
            .find_all(&buffer, revision, &CancelToken::new())
            .unwrap_or_default()
            .len(),
        1
    );
    assert_eq!(
        greek
            .find_all(&buffer, revision, &CancelToken::new())
            .unwrap_or_default()
            .len(),
        2
    );
    let exact = SearchQuery::Literal {
        needle: "STRASSE".to_string(),
        case_sensitive: true,
    };
    assert_eq!(
        exact
            .find_all(&buffer, revision, &CancelToken::new())
            .unwrap_or_default()
            .len(),
        1
    );
}

#[test]
fn regular_expression_supports_quantifiers_classes_alternation_and_unicode_case() {
    let buffer =
        TextBuffer::new("abbb ax ab AXY Ελληνικά").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    for (pattern, expected) in [("ab*", 4), ("ab+", 2), ("[a-z]+", 4), ("ab|ax", 4)] {
        let query = SearchQuery::Regex {
            pattern: pattern.to_string(),
            case_sensitive: false,
        };
        assert_eq!(
            query
                .find_all(&buffer, revision, &CancelToken::new())
                .unwrap_or_default()
                .len(),
            expected,
            "{pattern}"
        );
    }
    let unicode = SearchQuery::Regex {
        pattern: "ελληνικά".to_string(),
        case_sensitive: false,
    };
    assert_eq!(
        unicode
            .find_all(&buffer, revision, &CancelToken::new())
            .unwrap_or_default()
            .len(),
        1
    );
}

#[test]
fn exact_regex_matches_across_lines_within_size_budget() {
    let text = "alpha\nbeta\ngamma\ndelta\n";
    let buffer = TextBuffer::new(text).unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let query = SearchQuery::Regex {
        pattern: "beta\\ngamma".to_string(),
        case_sensitive: true,
    };
    let matches = query
        .find_all(&buffer, revision, &CancelToken::new())
        .unwrap_or_else(|error| panic!("exact regex failed: {error}"));
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].start().0, 6);
    assert_eq!(matches[0].end().0, 16);
}

#[test]
fn zero_length_regex_matches_advance_without_infinite_loop() {
    let buffer = TextBuffer::new("abc").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let query = SearchQuery::Regex {
        pattern: "(?:)".to_string(),
        case_sensitive: true,
    };
    let matches = query
        .find_all(&buffer, revision, &CancelToken::new())
        .unwrap_or_else(|error| panic!("zero-length regex failed: {error}"));
    // Empty pattern matches at every UTF-8 scalar boundary: 0, 1, 2, 3.
    assert_eq!(matches.len(), 4);
    for (index, found) in matches.iter().enumerate() {
        assert_eq!(found.start().0, index as u64);
        assert_eq!(found.end().0, index as u64);
    }
}

#[test]
fn zero_length_regex_advances_past_multibyte_scalars() {
    let buffer = TextBuffer::new("aλb").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let query = SearchQuery::Regex {
        pattern: "(?:)".to_string(),
        case_sensitive: true,
    };
    let matches = query
        .find_all(&buffer, revision, &CancelToken::new())
        .unwrap_or_else(|error| panic!("zero-length regex failed: {error}"));
    // Boundaries: 0 (a), 1 (λ start), 3 (λ end / b start), 4 (b end).
    let starts: Vec<u64> = matches.iter().map(|found| found.start().0).collect();
    assert_eq!(starts, vec![0, 1, 3, 4]);
}

#[test]
fn replace_all_rejects_excessive_match_count() {
    let buffer = TextBuffer::new("x").unwrap_or_else(|error| panic!("{error}"));
    let revision = buffer.revision();
    let matches: Vec<SearchMatch> = (0..MAX_REPLACE_MATCHES + 1)
        .map(|_| SearchMatch {
            revision,
            start: ByteOffset(0),
            end: ByteOffset(1),
        })
        .collect();
    let query = SearchQuery::Literal {
        needle: "x".to_string(),
        case_sensitive: true,
    };
    let mut buffer = buffer;
    assert!(query.replace_all(&mut buffer, &matches, "y").is_err());
}

#[test]
fn regex_above_exact_budget_is_rejected() {
    let mut text = "x".repeat(MAX_EXACT_REGEX_BYTES as usize + 1);
    text.push_str("needle");
    let buffer = TextBuffer::new(&text).unwrap_or_else(|error| panic!("{error}"));
    let query = SearchQuery::Regex {
        pattern: "^needle".to_string(),
        case_sensitive: true,
    };
    let error = match query.find_all_checked(&buffer, buffer.revision(), &CancelToken::new()) {
        Ok(_) => panic!("oversized regex returned matches"),
        Err(error) => error,
    };
    assert!(
        matches!(
            error,
            SearchError::RegexSizeLimitExceeded { document_bytes, limit }
                if document_bytes > limit && limit == MAX_EXACT_REGEX_BYTES
        ),
        "expected an explicit size-limit error, got {error:?}"
    );
    assert!(
        query
            .find_all(&buffer, buffer.revision(), &CancelToken::new())
            .is_err(),
        "the compatibility API must reject oversized regex too"
    );
}

#[test]
fn case_insensitive_literal_streams_above_exact_budget() {
    let mut text = "x".repeat(MAX_EXACT_REGEX_BYTES as usize + 1);
    text.push_str("needle");
    let buffer = TextBuffer::new(&text).unwrap_or_else(|error| panic!("{error}"));
    let query = SearchQuery::Literal {
        needle: "NEEDLE".to_string(),
        case_sensitive: false,
    };
    let matches = query
        .find_all(&buffer, buffer.revision(), &CancelToken::new())
        .unwrap_or_else(|error| panic!("literal streaming failed: {error}"));
    assert_eq!(matches.len(), 1);
}
