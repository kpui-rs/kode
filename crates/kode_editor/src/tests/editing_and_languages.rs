// @author kongweiguang

//! Focused unit tests for the expanded built-in languages and pure editing ergonomics helpers.

use crate::editing_helpers::{map_block_offsets, toggle_line_comments_with_deltas};
use crate::{
    FastLexer, Language, LexerState, MAX_ACTIVE_SCOPE_SCAN_LINES, SyntaxBackend, TOKEN_COMMENT,
    TOKEN_KEYWORD, TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE, auto_indent_after_newline,
    closing_pair_for, comment_prefix_for, comment_prefix_for_path, compute_active_scope_guide,
    compute_indent_guides_with_active_scope, find_matching_bracket, toggle_line_comments,
    word_bounds_at,
};

/// Verifies every new language resolves via `from_path` and keeps XML/SVG separate from HTML.
#[test]
fn new_languages_resolve_expected_paths_and_ids() {
    let cases = [
        ("Main.java", Language::Java, "java"),
        ("App.kt", Language::Kotlin, "kotlin"),
        ("build.gradle.kts", Language::Kotlin, "kotlin"),
        ("config.xml", Language::Xml, "xml"),
        ("schema.xsd", Language::Xml, "xml"),
        ("transform.xsl", Language::Xml, "xml"),
        ("icon.svg", Language::Xml, "xml"),
        ("project.pom", Language::Xml, "xml"),
        ("pom.xml", Language::Xml, "xml"),
        ("ci.yml", Language::Yaml, "yaml"),
        ("docker-compose.yaml", Language::Yaml, "yaml"),
        (".gitignore", Language::GitIgnore, "gitignore"),
        (".dockerignore", Language::GitIgnore, "gitignore"),
        (".editorconfig", Language::GitIgnore, "gitignore"),
        ("index.html", Language::Html, "html"),
        ("page.htm", Language::Html, "html"),
        ("doc.xhtml", Language::Html, "html"),
        ("Program.cs", Language::CSharp, "csharp"),
        ("build.ps1", Language::PowerShell, "powershell"),
    ];
    for (path, expected, expected_id) in cases {
        let resolved = Language::from_path(path);
        assert_eq!(resolved, Some(expected), "{path}");
        assert_eq!(resolved.map(Language::id), Some(expected_id), "{path}");
    }
    assert_eq!(Language::ALL.len(), 35);
}

/// Checks distinct token roles produced by `FastLexer` for each of the five new languages.
#[test]
fn fast_lexer_emits_distinct_roles_for_new_languages() {
    let java_spans = lex_all(
        Language::Java,
        "// line\n/* block */\npublic class Demo {\n  String s = \"hi\";\n  int n = 42;\n}",
    );
    assert!(has_kind(&java_spans, TOKEN_COMMENT));
    assert!(has_kind(&java_spans, TOKEN_KEYWORD));
    assert!(has_kind(&java_spans, TOKEN_TYPE));
    assert!(has_kind(&java_spans, TOKEN_STRING));
    assert!(has_kind(&java_spans, TOKEN_NUMBER));

    let kotlin_spans = lex_all(
        Language::Kotlin,
        "// note\n/* outer /* nested */ still */\nfun greet(name: String) = \"\"\"hi\"\"\" + 7",
    );
    assert!(has_kind(&kotlin_spans, TOKEN_COMMENT));
    assert!(has_kind(&kotlin_spans, TOKEN_KEYWORD));
    assert!(has_kind(&kotlin_spans, TOKEN_TYPE));
    assert!(has_kind(&kotlin_spans, TOKEN_STRING));
    assert!(has_kind(&kotlin_spans, TOKEN_NUMBER));

    let xml_spans = lex_all(
        Language::Xml,
        "<!-- note\nstill comment -->\n<item id=\"42\">body</item>",
    );
    assert!(has_kind(&xml_spans, TOKEN_COMMENT));
    assert!(has_kind(&xml_spans, TOKEN_TAG));
    assert!(has_kind(&xml_spans, TOKEN_STRING));

    let yaml_spans = lex_all(
        Language::Yaml,
        "# header\nname: \"kode\"\nretries: 3\nenabled: true\n- key: false",
    );
    assert!(has_kind(&yaml_spans, TOKEN_COMMENT));
    assert!(has_kind(&yaml_spans, TOKEN_TAG));
    assert!(has_kind(&yaml_spans, TOKEN_STRING));
    assert!(has_kind(&yaml_spans, TOKEN_NUMBER));
    assert!(has_kind(&yaml_spans, TOKEN_KEYWORD));

    let ignore_spans = lex_all(Language::GitIgnore, "# build output\ntarget/\n!keep.log");
    assert!(has_kind(&ignore_spans, TOKEN_COMMENT));
    assert!(has_kind(&ignore_spans, TOKEN_TAG));
    assert!(has_kind(&ignore_spans, TOKEN_KEYWORD));
}

/// Validates ASCII, CJK, whitespace, punctuation, mid-char clamping, and EOF word bounds.
#[test]
fn word_bounds_handles_ascii_cjk_punctuation_and_eof() {
    assert_eq!(word_bounds_at("", 0), (0, 0));

    let ascii = "let foo_bar = 42;";
    assert_eq!(slice_bounds(ascii, 4), "foo_bar");
    assert_eq!(slice_bounds(ascii, 7), "foo_bar");
    assert_eq!(slice_bounds(ascii, 11), " ");
    assert_eq!(slice_bounds(ascii, 16), ";");
    assert_eq!(slice_bounds(ascii, ascii.len()), ";");
    assert_eq!(slice_bounds("hello_world", 99), "hello_world");

    let cjk = "你好，世界abc";
    let world_start = "你好，".len();
    assert_eq!(slice_bounds(cjk, 1), "你好");
    assert_eq!(slice_bounds(cjk, "你好".len()), "，");
    assert_eq!(slice_bounds(cjk, world_start + 1), "世界");
    assert_eq!(slice_bounds(cjk, cjk.len()), "abc");

    let punct = "a===b";
    assert_eq!(slice_bounds(punct, 1), "===");
}

/// Checks bracket matching for adjacent carets, nesting, strings, comments, and mismatches.
#[test]
fn find_matching_bracket_handles_nesting_trivia_and_bounds() {
    let nested = "fn f(a: [i32; 2]) { let s = \"}\"; /* ) */ }";
    let open_brace = nested.find('{').unwrap();
    let close_brace = nested.rfind('}').unwrap();
    assert_eq!(
        find_matching_bracket(nested, open_brace),
        Some((open_brace, close_brace))
    );
    assert_eq!(
        find_matching_bracket(nested, open_brace + 1),
        Some((open_brace, close_brace))
    );
    assert_eq!(
        find_matching_bracket(nested, close_brace + 1),
        Some((open_brace, close_brace))
    );

    let open_paren = nested.find('(').unwrap();
    let close_paren = nested.find(')').unwrap();
    let open_sq = nested.find('[').unwrap();
    let close_sq = nested.find(']').unwrap();
    assert_eq!(
        find_matching_bracket(nested, open_paren),
        Some((open_paren, close_paren))
    );
    // Caret immediately before `)` follows `]` so char-before-caret wins.
    assert_eq!(
        find_matching_bracket(nested, close_paren),
        Some((open_sq, close_sq))
    );
    assert_eq!(
        find_matching_bracket(nested, close_paren + 1),
        Some((open_paren, close_paren))
    );
    assert_eq!(
        find_matching_bracket(nested, open_sq),
        Some((open_sq, close_sq))
    );

    let in_string = "let s = \"(hi)\";";
    let str_open = in_string.find('(').unwrap();
    let str_close = in_string.find(')').unwrap();
    assert_eq!(
        find_matching_bracket(in_string, str_open),
        Some((str_open, str_close))
    );
    assert_eq!(
        find_matching_bracket(in_string, str_close + 1),
        Some((str_open, str_close))
    );

    let lifetime = "fn g<'a>(x: &'a str) { }";
    assert_eq!(
        find_matching_bracket(lifetime, lifetime.find('(').unwrap()),
        Some((lifetime.find('(').unwrap(), lifetime.find(')').unwrap()))
    );

    assert_eq!(find_matching_bracket("([)]", 0), None);
    assert_eq!(find_matching_bracket("plain text", 3), None);
    assert_eq!(find_matching_bracket("(", 0), None);
}

/// Checks indentation preservation and block-opener indents for spaces and tabs.
#[test]
fn auto_indent_after_newline_preserves_and_indents_blocks() {
    assert_eq!(auto_indent_after_newline("", 4), "");
    assert_eq!(auto_indent_after_newline("    let x = 1;", 4), "    ");
    assert_eq!(auto_indent_after_newline("    fn f() {   ", 4), "        ");
    assert_eq!(auto_indent_after_newline("  items = [", 2), "    ");
    assert_eq!(auto_indent_after_newline("  call(", 2), "    ");
    assert_eq!(auto_indent_after_newline("    if ready:", 4), "        ");
    assert_eq!(auto_indent_after_newline("\tservice:", 4), "\t\t");
}

/// Verifies comment delimiters, uniform comment/uncomment rules, and blank-line handling.
#[test]
fn comment_prefix_and_toggle_line_comments_round_trip() {
    assert_eq!(comment_prefix_for(None), None);
    assert_eq!(comment_prefix_for(Some(Language::Rust)), Some(("// ", "")));
    assert_eq!(comment_prefix_for(Some(Language::Java)), Some(("// ", "")));
    assert_eq!(
        comment_prefix_for(Some(Language::Kotlin)),
        Some(("// ", ""))
    );
    assert_eq!(comment_prefix_for(Some(Language::Yaml)), Some(("# ", "")));
    assert_eq!(
        comment_prefix_for(Some(Language::GitIgnore)),
        Some(("# ", ""))
    );
    assert_eq!(comment_prefix_for(Some(Language::Sql)), Some(("-- ", "")));
    assert_eq!(
        comment_prefix_for(Some(Language::Xml)),
        Some(("<!-- ", " -->"))
    );
    assert_eq!(
        comment_prefix_for(Some(Language::Markdown)),
        Some(("<!-- ", " -->"))
    );
    assert_eq!(comment_prefix_for_path("main.hs"), Some(("-- ", "")));
    assert_eq!(comment_prefix_for_path("Lib.LHS"), Some(("-- ", "")));
    assert_eq!(comment_prefix_for_path("config.jsonc"), Some(("// ", "")));
    assert_eq!(comment_prefix_for_path("notes.md"), Some(("<!-- ", " -->")));
    assert_eq!(comment_prefix_for_path("notes.txt"), None);

    let mixed = ["    let a = 1;", "", "        // already"];
    let commented = toggle_line_comments(&mixed, "// ", "");
    assert_eq!(
        commented,
        vec!["    // let a = 1;", "", "    //     // already"]
    );
    let refs: Vec<&str> = commented.iter().map(String::as_str).collect();
    assert_eq!(
        toggle_line_comments(&refs, "// ", ""),
        vec!["    let a = 1;", "", "        // already"]
    );

    let xml = ["  <a>", "    <b/>", "  </a>"];
    let xml_commented = toggle_line_comments(&xml, "<!-- ", " -->");
    assert_eq!(
        xml_commented,
        vec!["  <!-- <a> -->", "  <!--   <b/> -->", "  <!-- </a> -->"]
    );
    let xml_refs: Vec<&str> = xml_commented.iter().map(String::as_str).collect();
    assert_eq!(
        toggle_line_comments(&xml_refs, "<!-- ", " -->"),
        vec!["  <a>", "    <b/>", "  </a>"]
    );

    assert_eq!(
        toggle_line_comments(&["", "   "], "// ", ""),
        vec!["", "   "]
    );
}

/// Verifies path-based comment delimiter coverage and caret/selection offset mapping.
#[test]
fn comment_prefix_for_path_and_offset_mapping() {
    for path in [
        "a.rs", "a.js", "a.ts", "a.jsx", "a.tsx", "a.java", "a.c", "a.cpp", "a.cs", "a.go",
        "a.jsonc", "a.kt", "a.swift",
    ] {
        assert_eq!(comment_prefix_for_path(path), Some(("// ", "")), "{path}");
    }
    for path in [
        "a.py", "a.sh", "a.bash", "a.ps1", "a.toml", "a.yaml", "Dockerfile", "a.rb", "Makefile",
    ] {
        assert_eq!(comment_prefix_for_path(path), Some(("# ", "")), "{path}");
    }
    for path in ["a.sql", "a.lua", "a.hs", "a.lhs"] {
        assert_eq!(comment_prefix_for_path(path), Some(("-- ", "")), "{path}");
    }
    for path in ["a.html", "a.xml", "a.md"] {
        assert_eq!(
            comment_prefix_for_path(path),
            Some(("<!-- ", " -->")),
            "{path}"
        );
    }

    // Offset mapping keeps collapsed carets and col-0-pinned multi-line selections aligned.
    let block = "    let a = 1;\n  let b = 2;";
    let (lines, deltas) = toggle_line_comments_with_deltas(&["    let a = 1;", "  let b = 2;"], "// ", "");
    let rebuilt = lines.join("\n");
    assert_eq!(rebuilt, "  //   let a = 1;\n  // let b = 2;");
    // Selection covering full block plus trailing newline (0..block.len()+1) stays full block.
    assert_eq!(
        map_block_offsets(block, &rebuilt, 0, block.len() + 1, &deltas),
        (0, rebuilt.len() + 1)
    );
    // Collapsed caret at col 4 (before 'l') shifts to col 7 (still before 'l').
    assert_eq!(map_block_offsets(block, &rebuilt, 4, 4, &deltas), (7, 7));
}

/// Confirms auto-closing pairs for brackets and quotes only.
#[test]
fn closing_pair_maps_supported_delimiters() {
    assert_eq!(closing_pair_for('('), Some(')'));
    assert_eq!(closing_pair_for('['), Some(']'));
    assert_eq!(closing_pair_for('{'), Some('}'));
    assert_eq!(closing_pair_for('"'), Some('"'));
    assert_eq!(closing_pair_for('\''), Some('\''));
    assert_eq!(closing_pair_for('a'), None);
    assert_eq!(closing_pair_for(')'), None);
}

fn slice_bounds(line: &str, offset: usize) -> &str {
    let (start, end) = word_bounds_at(line, offset);
    &line[start..end]
}

fn lex_all(language: Language, text: &str) -> Vec<u16> {
    let lexer = FastLexer::new(language);
    let mut state = LexerState::INITIAL;
    let mut kinds = Vec::new();
    for line in text.lines() {
        let mut spans = Vec::new();
        state = lexer.tokenize_line(line, state, &mut spans);
        kinds.extend(spans.into_iter().map(|span| span.token_kind));
    }
    kinds
}

fn has_kind(kinds: &[u16], expected: u16) -> bool {
    kinds.contains(&expected)
}

/// Ensures brackets inside strings, raw strings, and comments never pair with real code brackets.
#[test]
fn matching_bracket_skips_trivia_and_stays_symmetric_with_round_trip() {
    let tricky = "fn call(a: &str) { let s = \")\"; let r = r#\"\\\"}\"#; /* } */ // )\n    let _ = a; }";
    let open_paren = tricky.find('(').unwrap();
    let close_paren = tricky.find("a: &str)").unwrap() + "a: &str".len();
    assert_eq!(
        find_matching_bracket(tricky, open_paren),
        Some((open_paren, close_paren))
    );
    assert_eq!(
        find_matching_bracket(tricky, close_paren + 1),
        Some((open_paren, close_paren))
    );

    let open_brace = tricky.find('{').unwrap();
    let close_brace = tricky.rfind('}').unwrap();
    assert_eq!(
        find_matching_bracket(tricky, open_brace),
        Some((open_brace, close_brace))
    );
    assert_eq!(
        find_matching_bracket(tricky, close_brace + 1),
        Some((open_brace, close_brace))
    );

    // Lone closing bracket inside a string must not escape to match a real opening paren.
    let call_with_str = "call(\")\");";
    let str_close = call_with_str.find(')').unwrap();
    let real_open = call_with_str.find('(').unwrap();
    let real_close = call_with_str.rfind(')').unwrap();
    assert_eq!(find_matching_bracket(call_with_str, str_close), None);
    assert_eq!(find_matching_bracket(call_with_str, str_close + 1), None);
    assert_eq!(
        find_matching_bracket(call_with_str, real_open),
        Some((real_open, real_close))
    );
    assert_eq!(
        find_matching_bracket(call_with_str, real_close + 1),
        Some((real_open, real_close))
    );

    // Lone opening bracket inside a string must not escape to match a later closing bracket.
    let stray_open = "let s = \"(\"; call(\")\");";
    assert_eq!(find_matching_bracket(stray_open, stray_open.find('(').unwrap()), None);

    // Jump-to-matching-bracket round-trip flips open -> close -> open cleanly.
    let pair = find_matching_bracket(call_with_str, real_open).unwrap();
    let jump_from = |pos: usize| {
        if pos == pair.0 || pos == pair.0 + 1 {
            pair.1
        } else {
            pair.0
        }
    };
    let after_forward = jump_from(real_open);
    assert_eq!(after_forward, real_close);
    assert_eq!(jump_from(after_forward), real_open);
}

/// Validates active scope indent guide column, range isolation, blank lines, and 20k-line bound.
#[test]
fn active_scope_indent_guide_handles_nesting_siblings_blanks_and_large_files() {
    let sample = [
        "impl Worker {",          // 0: depth 0
        "    fn run(&self) {",    // 1: depth 1
        "        if self.ok {",   // 2: depth 2
        "            step_a();",  // 3: depth 3
        "",                       // 4: blank -> depth 3
        "            step_b();",  // 5: depth 3
        "        }",              // 6: depth 2
        "        step_c();",      // 7: depth 2
        "    }",                  // 8: depth 1
        "    fn other(&self) {",  // 9: depth 1
        "        other_work();",  // 10: depth 2
        "    }",                  // 11: depth 1
        "}",                      // 12: depth 0
    ];

    assert_eq!(compute_active_scope_guide(&sample, 0, 4), None);

    let inner = compute_active_scope_guide(&sample, 3, 4).unwrap();
    assert_eq!((inner.column, inner.start_line, inner.end_line), (8, 3, 5));

    let blank_in_inner = compute_active_scope_guide(&sample, 4, 4).unwrap();
    assert_eq!(blank_in_inner, inner);

    let outer = compute_active_scope_guide(&sample, 7, 4).unwrap();
    assert_eq!((outer.column, outer.start_line, outer.end_line), (4, 2, 7));

    let guides = compute_indent_guides_with_active_scope(&sample, 7, 4);
    assert!(guides[2].iter().any(|g| g.column == 4 && g.active));
    assert!(guides[7].iter().any(|g| g.column == 4 && g.active));
    // Sibling method at the same column stays strictly inactive.
    assert!(guides[10].iter().all(|g| !g.active));
    // Outer guide column remains inactive while focused on the inner method body.
    assert!(guides[7].iter().any(|g| g.column == 0 && !g.active));

    // Bounded performance check on a 20,000-line file with a very tall indented region.
    let mut big = Vec::with_capacity(20_000);
    big.push("fn huge() {");
    big.extend(std::iter::repeat_n("    work();", 19_998));
    big.push("}");
    let caret = 10_000;
    let t0 = std::time::Instant::now();
    let scope = compute_active_scope_guide(&big, caret, 4).unwrap();
    assert!(t0.elapsed() < std::time::Duration::from_millis(50));
    assert_eq!(scope.column, 0);
    assert_eq!(scope.start_line, caret - MAX_ACTIVE_SCOPE_SCAN_LINES);
    assert_eq!(scope.end_line, caret + MAX_ACTIVE_SCOPE_SCAN_LINES);
}
