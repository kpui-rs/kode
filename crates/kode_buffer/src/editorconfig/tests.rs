// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `.editorconfig` parsing, globs, and parent-directory inheritance.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-editorconfig-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn parses_core_fields_and_brace_globs() {
    let cfg = r"
root = true

[*]
end_of_line = lf
charset = utf-8
trim_trailing_whitespace = true
insert_final_newline = true

[*.{rs,toml}]
indent_style = space
indent_size = 4

[*.{js,ts}]
indent_style = space
indent_size = 2

[Makefile]
indent_style = tab
tab_width = 8
indent_size = tab
";
    let rs = parse_editorconfig_for_path(cfg, "src/lib.rs");
    assert_eq!(rs.indent_style, Some(IndentStyle::Space));
    assert_eq!(rs.indent_size, Some(4));
    assert_eq!(rs.tab_width, Some(4));
    assert_eq!(rs.end_of_line, Some(LineEnding::Lf));
    assert_eq!(rs.charset, Some(EditorConfigCharset::Utf8));
    assert_eq!(rs.trim_trailing_whitespace, Some(true));
    assert_eq!(rs.insert_final_newline, Some(true));

    let ts = parse_editorconfig_for_path(cfg, "web/app.ts");
    assert_eq!(ts.indent_size, Some(2));
    assert_eq!(ts.tab_width, Some(2));

    let mk = parse_editorconfig_for_path(cfg, "Makefile");
    assert_eq!(mk.indent_style, Some(IndentStyle::Tab));
    assert_eq!(mk.tab_width, Some(8));
    assert_eq!(mk.indent_size, Some(8));
}

#[test]
fn matches_double_star_char_class_and_numeric_range_globs() {
    let cfg = r"
[src/**/*.rs]
indent_size = 4

[lib/file_[0-9].txt]
end_of_line = crlf

[data/part{1..3}.csv]
charset = utf-8-bom

[notes/[!a].md]
trim_trailing_whitespace = false
";
    assert_eq!(
        parse_editorconfig_for_path(cfg, "src/a/b/main.rs").indent_size,
        Some(4)
    );
    assert_eq!(
        parse_editorconfig_for_path(cfg, "lib/file_7.txt").end_of_line,
        Some(LineEnding::CrLf)
    );
    assert_eq!(
        parse_editorconfig_for_path(cfg, "data/part2.csv").charset,
        Some(EditorConfigCharset::Utf8Bom)
    );
    assert_eq!(
        parse_editorconfig_for_path(cfg, "data/part9.csv").charset,
        None
    );
    assert_eq!(
        parse_editorconfig_for_path(cfg, "notes/b.md").trim_trailing_whitespace,
        Some(false)
    );
    assert_eq!(
        parse_editorconfig_for_path(cfg, "notes/a.md").trim_trailing_whitespace,
        None
    );
}

#[test]
fn inheritance_respects_root_true_and_child_override() {
    let tmp = TempDir::new("inherit");
    let root_dir = tmp.0.join("outer");
    let project_dir = root_dir.join("project");
    let sub_dir = project_dir.join("sub");
    fs::create_dir_all(&sub_dir).unwrap_or_else(|e| panic!("{e}"));

    fs::write(
        root_dir.join(".editorconfig"),
        "[*]\nend_of_line = cr\ncharset = latin1\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        project_dir.join(".editorconfig"),
        "root = true\n\n[*]\nend_of_line = lf\nindent_style = space\nindent_size = 4\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(sub_dir.join(".editorconfig"), "[*.rs]\nindent_size = 2\n")
        .unwrap_or_else(|e| panic!("{e}"));

    let file = sub_dir.join("main.rs");
    let resolved = resolve_editorconfig(&file);
    // Outer `.editorconfig` must NOT leak past `project/.editorconfig` (`root = true`).
    assert_eq!(resolved.charset, None);
    assert_eq!(resolved.end_of_line, Some(LineEnding::Lf));
    assert_eq!(resolved.indent_style, Some(IndentStyle::Space));
    assert_eq!(resolved.indent_size, Some(2));
}
