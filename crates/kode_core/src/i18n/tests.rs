// @author kongweiguang
#![deny(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use super::{
    ArgValue, DOMAINS, EvalContext, I18nState, LocaleChoice, LocaleId, MAX_EXTERNAL_FTL_BYTES,
    domain_source, format_message, format_message_checked, load_embedded_locale,
    normalize_locale_tag, parse_ftl, resolve_locale_choice, validate_external_ftl,
};

#[test]
fn all_embedded_domains_parse_cleanly_without_cross_domain_duplicates() {
    for locale in LocaleId::ALL {
        let mut seen = BTreeMap::new();
        for domain in DOMAINS {
            let source = domain_source(locale, domain);
            assert!(source.is_some(), "missing domain '{domain}' for {locale:?}");
            let parsed = parse_ftl(source.unwrap_or(""));
            assert!(
                parsed.is_ok(),
                "failed to parse {}/{domain}.ftl: {:?}",
                locale.code(),
                parsed.err()
            );
            let catalog = parsed.unwrap_or_default();
            assert!(!catalog.is_empty(), "{}/{domain}.ftl is empty", locale.code());
            for key in catalog.keys() {
                let prev = seen.insert(key.to_owned(), domain);
                assert!(
                    prev.is_none(),
                    "duplicate key '{key}' in {} across {:?} and {domain}",
                    locale.code(),
                    prev
                );
            }
        }
    }
}

#[test]
fn en_us_and_zh_cn_have_full_key_param_and_ref_parity() {
    let en_all = load_embedded_locale(LocaleId::EnUs);
    let zh_all = load_embedded_locale(LocaleId::ZhCn);
    assert!(en_all.is_ok() && zh_all.is_ok());
    let en_merged = en_all.unwrap_or_default();
    let zh_merged = zh_all.unwrap_or_default();

    for domain in DOMAINS {
        let en = parse_ftl(domain_source(LocaleId::EnUs, domain).unwrap_or("")).unwrap_or_default();
        let zh = parse_ftl(domain_source(LocaleId::ZhCn, domain).unwrap_or("")).unwrap_or_default();

        let en_keys: BTreeSet<&str> = en.keys().collect();
        let zh_keys: BTreeSet<&str> = zh.keys().collect();
        assert_eq!(en_keys, zh_keys, "key mismatch in domain '{domain}'");

        for (key, en_pattern) in en.iter() {
            let zh_pattern = zh.get(key);
            assert!(zh_pattern.is_some(), "missing zh-CN key '{key}'");
            let mut en_params = BTreeSet::new();
            let mut zh_params = BTreeSet::new();
            en_pattern.collect_params(&mut en_params);
            if let Some(zp) = zh_pattern {
                zp.collect_params(&mut zh_params);
            }
            assert_eq!(
                en_params, zh_params,
                "parameter mismatch for key '{key}' in domain '{domain}'"
            );

            let mut en_refs = BTreeSet::new();
            let mut zh_refs = BTreeSet::new();
            en_pattern.collect_message_refs(&mut en_refs);
            if let Some(zp) = zh_pattern {
                zp.collect_message_refs(&mut zh_refs);
            }
            assert_eq!(en_refs, zh_refs, "message-ref mismatch for key '{key}'");
            for target in en_refs {
                assert!(en_merged.get(&target).is_some(), "dangling en-US ref '{target}'");
                assert!(zh_merged.get(&target).is_some(), "dangling zh-CN ref '{target}'");
            }
        }
    }
}

const SAMPLE_I18N_ARGS: [(&str, ArgValue<'_>); 102] = [
        ("count", ArgValue::Int(0)),
        ("limit", ArgValue::Int(65_536)),
        ("name", ArgValue::Str("main.rs")),
        ("errors", ArgValue::Int(2)),
        ("warnings", ArgValue::Int(1)),
        ("size", ArgValue::Int(14)),
        ("spaces", ArgValue::Int(4)),
        ("line", ArgValue::Int(42)),
        ("col", ArgValue::Int(8)),
        ("label", ArgValue::Str("Rust")),
        ("index", ArgValue::Int(1)),
        ("code", ArgValue::Int(0)),
        ("reason", ArgValue::Str("timeout")),
        ("query", ArgValue::Str("main")),
        ("matches", ArgValue::Str("1/3")),
        ("files", ArgValue::Int(2)),
        ("hits", ArgValue::Int(4)),
        ("skipped", ArgValue::Int(0)),
        ("failed", ArgValue::Int(0)),
        ("items", ArgValue::Int(3)),
        ("err", ArgValue::Str("io error")),
        ("bytes", ArgValue::Int(128)),
        ("caps", ArgValue::Str("UiPanel")),
        ("cmd", ArgValue::Str("foo")),
        ("detail", ArgValue::Str("parse error")),
        ("dir", ArgValue::Str("src")),
        ("edits", ArgValue::Int(2)),
        ("end", ArgValue::Int(13)),
        ("family", ArgValue::Str("Consolas")),
        ("id", ArgValue::Str("kode.reference")),
        ("key", ArgValue::Str("editor.fontSize")),
        ("ms", ArgValue::Str("1.2")),
        ("new_name", ArgValue::Str("renamed")),
        ("opacity", ArgValue::Str("0.60")),
        ("panel", ArgValue::Str("Project")),
        ("path", ArgValue::Str("src/main.rs")),
        ("start", ArgValue::Int(1)),
        ("symbol", ArgValue::Str("old_name")),
        ("action", ArgValue::Str("open")),
        ("backup", ArgValue::Str("bak")),
        ("branch", ArgValue::Str("main")),
        ("conflicts", ArgValue::Int(0)),
        ("current", ArgValue::Int(2)),
        ("expected", ArgValue::Int(1)),
        ("gen", ArgValue::Int(1)),
        ("list", ArgValue::Str("a.txt")),
        ("message", ArgValue::Str("msg")),
        ("new", ArgValue::Int(10)),
        ("old", ArgValue::Int(8)),
        ("op", ArgValue::Str("merge")),
        ("ref", ArgValue::Str("refs/kode-backup/1")),
        ("reloaded", ArgValue::Int(1)),
        ("remaining", ArgValue::Int(2)),
        ("remote", ArgValue::Str("origin")),
        ("repo", ArgValue::Str("kode")),
        ("resolved", ArgValue::Int(1)),
        ("short", ArgValue::Str("abc1234")),
        ("staged", ArgValue::Int(1)),
        ("stderr", ArgValue::Str("err")),
        ("subject", ArgValue::Str("fix")),
        ("suffix", ArgValue::Str("")),
        ("target", ArgValue::Str("a.rs")),
        ("title", ArgValue::Str("kode")),
        ("tracked", ArgValue::Int(2)),
        ("unstaged", ArgValue::Int(1)),
        ("untracked", ArgValue::Int(1)),
        ("alt", ArgValue::Str("diagram")),
        ("backdrop", ArgValue::Str("Dark")),
        ("format", ArgValue::Str("PNG")),
        ("height", ArgValue::Int(600)),
        ("nodes", ArgValue::Int(12)),
        ("paths", ArgValue::Int(4)),
        ("scope", ArgValue::Str("Workspace")),
        ("src", ArgValue::Str("a.png")),
        ("width", ArgValue::Int(800)),
        ("zoom", ArgValue::Int(100)),
        ("total", ArgValue::Int(37)),
        ("other", ArgValue::Str("Ctrl+S")),
        ("dest", ArgValue::Str("src/lib.rs")),
        ("chord", ArgValue::Str("Ctrl+K")),
        ("msg", ArgValue::Str("ok")),
        ("pct", ArgValue::Int(110)),
        ("base", ArgValue::Str("main")),
        ("lines", ArgValue::Int(4)),
        ("upstream", ArgValue::Str("origin/main")),
        ("changes", ArgValue::Str("2 changes")),
        ("repos", ArgValue::Str("2 repos")),
        ("checked", ArgValue::Int(2)),
        ("kind", ArgValue::Str("branch")),
        ("modified", ArgValue::Int(1)),
        ("refs", ArgValue::Str("main, origin/main")),
        ("selector", ArgValue::Str("stash@{0}")),
        ("branches", ArgValue::Str("HEAD, main")),
        ("added", ArgValue::Int(12)),
        ("removed", ArgValue::Int(3)),
        ("mode", ArgValue::Str("All")),
        ("reference", ArgValue::Str("src/main.rs:42")),
        ("author", ArgValue::Str("Alice")),
        ("summary", ArgValue::Str("initial commit")),
        ("cap", ArgValue::Int(200)),
        ("anchor", ArgValue::Str("overview")),
        ("url", ArgValue::Str("https://example.com")),
    ];

#[test]
fn all_embedded_messages_format_across_counts_and_platforms() {
    let en = load_embedded_locale(LocaleId::EnUs).unwrap_or_default();
    let zh = load_embedded_locale(LocaleId::ZhCn).unwrap_or_default();
    let sample_args = SAMPLE_I18N_ARGS;

    for (locale, catalog) in [(LocaleId::EnUs, &en), (LocaleId::ZhCn, &zh)] {
        for count in [0_i64, 1, 2, 5] {
            let mut args = sample_args;
            args[0] = ("count", ArgValue::Int(count));
            for platform in ["windows", "macos", "linux"] {
                let ctx = EvalContext {
                    locale,
                    args: &args,
                    platform,
                    primary: catalog,
                    fallback: &en,
                    debug_missing: true,
                };
                for key in catalog.keys() {
                    let (rendered, missing) = format_message_checked(&ctx, key);
                    assert!(!missing, "unexpected missing for {key} in {locale:?}");
                    assert!(!rendered.trim().is_empty(), "empty output for {key} in {locale:?}");
                    assert!(!rendered.contains("[[MISSING:"), "missing marker for {key}");
                    assert!(!rendered.contains("[[CYCLE:"), "cycle marker for {key}");
                    assert!(!rendered.contains("[[DEPTH:"), "depth marker for {key}");
                    assert!(!rendered.contains("{$"), "unresolved var in {key}: {rendered}");
                }
            }
        }
    }
}

#[test]
fn plural_and_exact_numeric_selectors_work_for_both_locales() {
    let state = I18nState::from_embedded();

    state.set_locale(LocaleId::EnUs);
    assert_eq!(state.format("common-items-count", "windows", &[("count", ArgValue::Int(0))]), "No items");
    assert_eq!(state.format("common-items-count", "windows", &[("count", ArgValue::Int(1))]), "1 item");
    assert_eq!(state.format("common-items-count", "windows", &[("count", ArgValue::Int(5))]), "5 items");
    assert_eq!(state.format("explorer-file-count", "windows", &[("count", ArgValue::Int(1))]), "1 file");
    assert_eq!(state.format("explorer-file-count", "windows", &[("count", ArgValue::Int(2))]), "2 files");

    state.set_locale(LocaleId::ZhCn);
    assert_eq!(state.format("common-items-count", "windows", &[("count", ArgValue::Int(0))]), "无项目");
    assert_eq!(state.format("common-items-count", "windows", &[("count", ArgValue::Int(1))]), "1 项");
    assert_eq!(state.format("common-items-count", "windows", &[("count", ArgValue::Int(5))]), "5 项");
    assert_eq!(state.format("explorer-file-count", "windows", &[("count", ArgValue::Int(2))]), "2 个文件");
}

#[test]
fn platform_selectors_and_named_interpolation_match_expected_text() {
    let state = I18nState::from_embedded();

    assert_eq!(state.format("common-reveal-in-file-manager", "windows", &[]), "Reveal in File Explorer");
    assert_eq!(state.format("common-reveal-in-file-manager", "macos", &[]), "Reveal in Finder");
    assert_eq!(state.format("common-reveal-in-file-manager", "linux", &[]), "Open Containing Folder");
    assert_eq!(
        state.format("editor-tab-close", "windows", &[("name", ArgValue::Str("lib.rs"))]),
        "Close lib.rs"
    );
    assert_eq!(
        state.format(
            "statusbar-cursor-pos",
            "windows",
            &[("line", ArgValue::Int(10)), ("col", ArgValue::Int(3))]
        ),
        "Ln 10, Col 3"
    );

    state.set_locale(LocaleId::ZhCn);
    assert_eq!(state.format("common-reveal-in-file-manager", "windows", &[]), "在文件资源管理器中显示");
    assert_eq!(state.format("common-reveal-in-file-manager", "macos", &[]), "在 Finder 中显示");
    assert_eq!(state.format("common-reveal-in-file-manager", "freebsd", &[]), "打开所在文件夹");
}

#[test]
fn multiline_continuation_comments_and_escapes_parse_correctly() {
    let src = "\
### Resource comment
## Section comment
# Line comment
welcome-body = Hello { $name }
    Line two with \\{braces\\} and \\\\ slash
";
    let catalog = parse_ftl(src).unwrap_or_default();
    let ctx = EvalContext {
        locale: LocaleId::EnUs,
        args: &[("name", ArgValue::Str("Kode"))],
        platform: "windows",
        primary: &catalog,
        fallback: &catalog,
        debug_missing: false,
    };
    assert_eq!(
        format_message(&ctx, "welcome-body"),
        "Hello Kode\nLine two with {braces} and \\ slash"
    );
}

#[test]
fn message_references_cycle_guard_and_depth_limit_terminate_safely() {
    let src = "\
brand = Kode
title = Welcome to { brand }
loop-a = A:{ loop-b }
loop-b = B:{ loop-a }
d0 = { d1 }
d1 = { d2 }
d2 = { d3 }
d3 = { d4 }
d4 = { d5 }
d5 = { d6 }
d6 = { d7 }
d7 = { d8 }
d8 = { d9 }
d9 = end
";
    let catalog = parse_ftl(src).unwrap_or_default();
    let ctx = EvalContext {
        locale: LocaleId::EnUs,
        args: &[],
        platform: "windows",
        primary: &catalog,
        fallback: &catalog,
        debug_missing: false,
    };
    assert_eq!(format_message(&ctx, "title"), "Welcome to Kode");
    assert_eq!(format_message(&ctx, "loop-a"), "A:B:[[CYCLE:loop-a]]");
    assert!(format_message(&ctx, "d0").contains("[[DEPTH:"));
}

#[test]
fn fallback_to_en_us_and_debug_missing_highlight_behave_as_specified() {
    let en = parse_ftl("only-en = English fallback\nshared = EN\n").unwrap_or_default();
    let zh = parse_ftl("shared = 中文\n").unwrap_or_default();
    let state = I18nState::new(LocaleId::ZhCn, en, zh);

    assert_eq!(state.format("shared", "windows", &[]), "中文");
    assert_eq!(state.format("only-en", "windows", &[]), "English fallback");
    assert_eq!(state.format("no-such-key", "windows", &[]), "no-such-key");

    let rev_before = state.revision();
    state.set_debug_missing(true);
    assert!(state.revision() > rev_before);
    assert_eq!(state.format("no-such-key", "windows", &[]), "[[MISSING:no-such-key]]");
}

#[test]
fn locale_swap_overrides_and_normalization_track_atomic_revisions() {
    assert_eq!(normalize_locale_tag("zh_CN"), Some(LocaleId::ZhCn));
    assert_eq!(normalize_locale_tag("zh-Hans"), Some(LocaleId::ZhCn));
    assert_eq!(normalize_locale_tag("en-US"), Some(LocaleId::EnUs));
    assert_eq!(normalize_locale_tag("fr-FR"), None);
    assert_eq!(resolve_locale_choice(LocaleChoice::Auto, Some("fr-FR")), LocaleId::EnUs);
    assert_eq!(resolve_locale_choice(LocaleChoice::Auto, Some("zh-CN")), LocaleId::ZhCn);
    assert_eq!(resolve_locale_choice(LocaleChoice::Fixed(LocaleId::EnUs), Some("zh-CN")), LocaleId::EnUs);

    let state = I18nState::from_embedded();
    let r1 = state.revision();
    state.set_locale(LocaleId::EnUs);
    assert_eq!(state.revision(), r1, "setting identical locale should not churn revision");

    state.set_locale(LocaleId::ZhCn);
    let r2 = state.revision();
    assert!(r2 > r1);
    assert_eq!(state.format("common-save", "windows", &[]), "保存");

    let custom = validate_external_ftl("common-save = 立即保存\n").unwrap_or_default();
    state.apply_override(LocaleId::ZhCn, &custom);
    assert!(state.revision() > r2);
    assert_eq!(state.format("common-save", "windows", &[]), "立即保存");
}

#[test]
fn official_fluent_examples_terms_string_escapes_and_multiline_work() {
    let src = "\
-brand-name = Kode
-shortcut-prefix = Ctrl
brand = Never clashes with term
welcome = Welcome to { -brand-name }, { $user }!
    Press { -shortcut-prefix }+S to save { \"\\\"file\\\"\" } { \"\\\\\" } { \"\\u0041\" } { \"\\U01F600\" } { \"{\" }ok{ \"}\" }
shared-emails = { $count ->
    [0] No new emails in { -brand-name }
    [one] One new email in { -brand-name }
   *[other] { $count } new emails in { -brand-name }
}
term-loop-a = { -term-loop-b }
-term-loop-b = { term-loop-a }
";
    let catalog = parse_ftl(src).unwrap_or_default();
    let ctx_one = EvalContext {
        locale: LocaleId::EnUs,
        args: &[("user", ArgValue::Str("Ada")), ("count", ArgValue::Int(1))],
        platform: "windows",
        primary: &catalog,
        fallback: &catalog,
        debug_missing: true,
    };
    assert_eq!(format_message(&ctx_one, "brand"), "Never clashes with term");
    assert_eq!(
        format_message(&ctx_one, "welcome"),
        "Welcome to Kode, Ada!\nPress Ctrl+S to save \"file\" \\ A \u{1F600} {ok}"
    );
    assert_eq!(format_message(&ctx_one, "shared-emails"), "One new email in Kode");
    assert_eq!(format_message(&ctx_one, "term-loop-a"), "[[CYCLE:term-loop-a]]");

    let bad_escape = parse_ftl("bad = { \"\\x41\" }\n");
    assert_eq!(bad_escape.err().map(|e| e.line), Some(1));

    let bad_unicode = parse_ftl("bad = { \"\\uD800\" }\n");
    assert_eq!(bad_unicode.err().map(|e| e.line), Some(1));

    let dup_term = parse_ftl("-brand = A\n-brand = B\n");
    assert_eq!(dup_term.err().map(|e| e.line), Some(2));
}

#[test]
fn parser_rejects_malformed_resources_with_line_numbers() {
    let missing_eq = parse_ftl("hello world");
    assert_eq!(missing_eq.err().map(|e| e.line), Some(1));

    let dup_key = parse_ftl("a = 1\na = 2\n");
    assert_eq!(dup_key.err().map(|e| e.line), Some(2));

    let unclosed = parse_ftl("a = { $count");
    assert_eq!(unclosed.err().map(|e| e.line), Some(1));

    let no_default = parse_ftl("a = { $count ->\n    [one] One\n}\n");
    assert_eq!(no_default.err().map(|e| e.line), Some(1));

    let two_defaults = parse_ftl("a = { $count ->\n   *[one] One\n   *[other] Other\n}\n");
    assert_eq!(two_defaults.err().map(|e| e.line), Some(1));

    let oversized = "a = x\n".repeat((MAX_EXTERNAL_FTL_BYTES / 6) + 4);
    assert!(validate_external_ftl(&oversized).is_err());
}

#[test]
fn git_file_history_loaded_pluralizes_en_and_matches_zh_key_parity() {
    let en = load_embedded_locale(LocaleId::EnUs).unwrap_or_else(|e| panic!("en load: {e:?}"));
    let zh = load_embedded_locale(LocaleId::ZhCn).unwrap_or_else(|e| panic!("zh load: {e:?}"));
    let args_one = [("count", ArgValue::Int(1))];
    let args_two = [("count", ArgValue::Int(2))];
    let ctx_en_one = EvalContext {
        locale: LocaleId::EnUs,
        args: &args_one,
        platform: "windows",
        primary: &en,
        fallback: &en,
        debug_missing: true,
    };
    let ctx_en_two = EvalContext {
        args: &args_two,
        ..ctx_en_one
    };
    assert_eq!(
        format_message(&ctx_en_one, "git-file-history-loaded"),
        "Loaded 1 commit for active file"
    );
    assert_eq!(
        format_message(&ctx_en_two, "git-file-history-loaded"),
        "Loaded 2 commits for active file"
    );

    let ctx_zh_one = EvalContext {
        locale: LocaleId::ZhCn,
        args: &args_one,
        platform: "windows",
        primary: &zh,
        fallback: &en,
        debug_missing: true,
    };
    assert!(format_message(&ctx_zh_one, "git-file-history-loaded").contains('1'));
}
