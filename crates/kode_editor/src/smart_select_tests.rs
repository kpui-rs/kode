// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for progressive smart selection expansion and reversible shrink history.

use super::*;

fn expand_steps(text: &str, start_caret: usize) -> Vec<String> {
    let mut s = start_caret;
    let mut e = start_caret;
    let mut out = Vec::new();
    for _ in 0..20 {
        let (ns, ne) = compute_expanded_selection(text, s, e);
        if (ns, ne) == (s, e) {
            break;
        }
        out.push(text[ns..ne].to_owned());
        s = ns;
        e = ne;
    }
    out
}

#[test]
fn progressive_extend_covers_word_string_args_parens_block_line_and_doc() {
    let code = "fn demo() {\n    call(alpha, \"hi there\");\n}\n";
    let caret = code.find("alpha").unwrap() + 2;
    assert_eq!(
        expand_steps(code, caret),
        vec![
            "alpha",
            "alpha, \"hi there\"",
            "(alpha, \"hi there\")",
            "\n    call(alpha, \"hi there\");\n",
            "{\n    call(alpha, \"hi there\");\n}",
            "fn demo() {\n    call(alpha, \"hi there\");\n}",
            code,
        ]
    );

    let str_caret = code.find("hi").unwrap() + 1;
    assert_eq!(
        expand_steps(code, str_caret),
        vec![
            "hi",
            "hi there",
            "\"hi there\"",
            "alpha, \"hi there\"",
            "(alpha, \"hi there\")",
            "\n    call(alpha, \"hi there\");\n",
            "{\n    call(alpha, \"hi there\");\n}",
            "fn demo() {\n    call(alpha, \"hi there\");\n}",
            code,
        ]
    );
}

#[test]
fn handles_brackets_inside_strings_lifetimes_and_unicode_words() {
    let src = "let r: &'a str = foo(\"a)b\", 变量名);\n";
    let caret = src.find("变量名").unwrap() + "变".len();
    assert_eq!(
        expand_steps(src, caret),
        vec![
            "变量名",
            "\"a)b\", 变量名",
            "(\"a)b\", 变量名)",
            "let r: &'a str = foo(\"a)b\", 变量名);",
            src,
        ]
    );

    let in_str = src.find("b").unwrap();
    assert_eq!(
        expand_steps(src, in_str),
        vec![
            "b",
            "a)b",
            "\"a)b\"",
            "\"a)b\", 变量名",
            "(\"a)b\", 变量名)",
            "let r: &'a str = foo(\"a)b\", 变量名);",
            src,
        ]
    );
}

#[test]
fn shrink_history_unwinds_step_by_step_and_resets_on_manual_move_or_edit() {
    let code = "    call(alpha, beta);\n";
    let caret = code.find("alpha").unwrap() + 2;
    let mut history = ExtendSelectionHistory::new();
    let doc = (1, 1);

    let s1 = history.extend(doc, code, caret, caret);
    assert_eq!(&code[s1.0..s1.1], "alpha");
    let s2 = history.extend(doc, code, s1.0, s1.1);
    assert_eq!(&code[s2.0..s2.1], "alpha, beta");
    let s3 = history.extend(doc, code, s2.0, s2.1);
    assert_eq!(&code[s3.0..s3.1], "(alpha, beta)");
    assert_eq!(history.len(), 3);

    assert_eq!(history.shrink(doc, s3.0, s3.1), Some(s2));
    assert_eq!(history.shrink(doc, s2.0, s2.1), Some(s1));
    assert_eq!(history.shrink(doc, s1.0, s1.1), Some((caret, caret)));
    assert_eq!(history.shrink(doc, caret, caret), None);
    assert!(history.is_empty());

    // Manual move invalidates history immediately.
    let s1 = history.extend(doc, code, caret, caret);
    assert_eq!(history.shrink(doc, caret, caret), None);
    assert!(history.is_empty());

    // Document revision bump invalidates history immediately.
    let s2 = history.extend(doc, code, caret, caret);
    assert_eq!(s2, s1);
    assert_eq!(history.shrink((1, 2), s2.0, s2.1), None);
    assert!(history.is_empty());
}

#[test]
fn crlf_line_step_never_splits_crlf_and_empty_pairs_select_delimiters() {
    let crlf = "    let x = \"\";\r\nnext\r\n";
    let between_quotes = crlf.find("\"\"").unwrap() + 1;
    assert_eq!(
        expand_steps(crlf, between_quotes),
        vec![
            "\"\"",
            "let x = \"\";",
            "    let x = \"\";",
            "    let x = \"\";\r\n",
            crlf,
        ]
    );
}
