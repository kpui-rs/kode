// @author kongweiguang
#![deny(unsafe_code)]

use super::*;

#[test]
fn detects_relative_unix_windows_and_dot_slash_paths() {
    let line = r"at src/main.rs:42 and src/main.rs:42:10 and apps\kode\src\main.rs:120:5 and ./crates/foo/lib.rs:8";
    let links = detect_terminal_links(line);
    assert_eq!(links.len(), 4);

    assert_eq!(links[0].kind(), TerminalLinkKind::FileLocation);
    assert_eq!(links[0].path(line), Some("src/main.rs"));
    assert_eq!((links[0].line(), links[0].col()), (Some(42), None));

    assert_eq!(links[1].path(line), Some("src/main.rs"));
    assert_eq!((links[1].line(), links[1].col()), (Some(42), Some(10)));

    assert_eq!(links[2].path(line), Some(r"apps\kode\src\main.rs"));
    assert_eq!((links[2].line(), links[2].col()), (Some(120), Some(5)));

    assert_eq!(links[3].path(line), Some("./crates/foo/lib.rs"));
    assert_eq!((links[3].line(), links[3].col()), (Some(8), None));
}

#[test]
fn detects_absolute_windows_drive_paths_with_both_separators() {
    let line = r"C:\kong\personal-projects\kpui\code\kode\Cargo.toml:12:3 C:/path/to/file.rs:99";
    let links = detect_terminal_links(line);
    assert_eq!(links.len(), 2);

    assert_eq!(
        links[0].path(line),
        Some(r"C:\kong\personal-projects\kpui\code\kode\Cargo.toml")
    );
    assert_eq!((links[0].line(), links[0].col()), (Some(12), Some(3)));

    assert_eq!(links[1].path(line), Some("C:/path/to/file.rs"));
    assert_eq!((links[1].line(), links[1].col()), (Some(99), None));
}

#[test]
fn detects_rust_arrow_and_panic_formats() {
    let line = "   --> src/app.rs:17:9";
    let links = detect_terminal_links(line);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].slice(line), Some("src/app.rs:17:9"));
    assert_eq!(links[0].path(line), Some("src/app.rs"));
    assert_eq!((links[0].line(), links[0].col()), (Some(17), Some(9)));

    let attached = "-->src/app.rs:17:9:";
    let attached_links = detect_terminal_links(attached);
    assert_eq!(attached_links.len(), 1);
    assert_eq!(attached_links[0].slice(attached), Some("src/app.rs:17:9"));

    let panic_line = "thread 'main' panicked at src/main.rs:5:5:";
    let panic_links = detect_terminal_links(panic_line);
    assert_eq!(panic_links.len(), 1);
    assert_eq!(panic_links[0].path(panic_line), Some("src/main.rs"));
    assert_eq!((panic_links[0].line(), panic_links[0].col()), (Some(5), Some(5)));
}

#[test]
fn detects_msvc_parenthesized_locations_and_outer_parens() {
    let line = r"file.rs(42,10) src\main.rs(42) (C:\proj\lib.rs(7,3)),";
    let links = detect_terminal_links(line);
    assert_eq!(links.len(), 3);

    assert_eq!(links[0].slice(line), Some("file.rs(42,10)"));
    assert_eq!(links[0].path(line), Some("file.rs"));
    assert_eq!((links[0].line(), links[0].col()), (Some(42), Some(10)));

    assert_eq!(links[1].slice(line), Some(r"src\main.rs(42)"));
    assert_eq!(links[1].path(line), Some(r"src\main.rs"));
    assert_eq!((links[1].line(), links[1].col()), (Some(42), None));

    assert_eq!(links[2].slice(line), Some(r"C:\proj\lib.rs(7,3)"));
    assert_eq!(links[2].path(line), Some(r"C:\proj\lib.rs"));
    assert_eq!((links[2].line(), links[2].col()), (Some(7), Some(3)));
}

#[test]
fn separates_urls_from_file_paths_and_rejects_invalid_tokens() {
    let line = concat!(
        "See (https://example.com/docs/page:12), ",
        "http://localhost:8080/api. ",
        "javascript:alert(1) data:text/html,hi file:///etc/passwd ",
        "12:30:45 C:10 .rs:10 foo.rs:0 foo.rs:10:0 foo.rs(0,1) foo.rs(1,0)"
    );
    let links = detect_terminal_links(line);
    assert_eq!(links.len(), 2, "unexpected links: {links:?}");
    assert_eq!(links[0].kind(), TerminalLinkKind::Url);
    assert_eq!(links[0].slice(line), Some("https://example.com/docs/page:12"));
    assert_eq!(links[0].path(line), None);
    assert_eq!(links[1].kind(), TerminalLinkKind::Url);
    assert_eq!(links[1].slice(line), Some("http://localhost:8080/api"));
}

#[test]
fn respects_scan_byte_bound_link_cap_and_utf8_offsets() {
    let utf8_line = "error: 中文路径 src/lib.rs:9:2 结束";
    let links = detect_terminal_links(utf8_line);
    assert_eq!(links.len(), 1);
    let hit_byte = utf8_line.find("src/lib.rs").unwrap_or(0) + 4;
    assert_eq!(terminal_link_at_byte(utf8_line, hit_byte), Some(links[0]));
    assert_eq!(terminal_link_at_byte(utf8_line, 0), None);

    // Link placed strictly beyond MAX_LINK_SCAN_BYTES must be ignored.
    let mut long_line = " ".repeat(MAX_LINK_SCAN_BYTES + 16);
    long_line.push_str("src/late.rs:1:1");
    assert!(detect_terminal_links(&long_line).is_empty());

    // Multi-byte padding near the boundary must never panic on slicing.
    let mut mb_line = "中".repeat(MAX_LINK_SCAN_BYTES / 3 + 5);
    mb_line.push_str(" src/after.rs:3");
    assert!(detect_terminal_links(&mb_line).is_empty());

    // Cap at MAX_LINKS_PER_LINE.
    let many = std::iter::repeat_n("a.rs:1", MAX_LINKS_PER_LINE + 20)
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(detect_terminal_links(&many).len(), MAX_LINKS_PER_LINE);
}
