// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar picker lifecycle and EOL/encoding file-metadata integration coverage.

/// Verifies applying the EOL and encoding pickers rewrites active-buffer metadata and reports
/// unsupported choices honestly without mutating the buffer.
#[test]
fn wp_p6_set_eol_and_encoding_update_active_buffer_and_statusbar_readout() {
    use super::super::actions::StatusbarMsg;
    use crate::workbench_app::messages::WorkbenchMsg;
    use kode_buffer::{LineEnding, TextEncoding};
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    let dir = std::env::temp_dir().join(format!("kode-p6-eol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let _ = std::fs::write(dir.join("sample.rs"), "fn main() {}\n");
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session =
        crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("init failed: {e}"));
    {
        let st = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"));
        let _ =
            st.0.controller
                .borrow_mut()
                .open_file("sample.rs")
                .unwrap_or_else(|e| panic!("open: {e}"));
        assert_eq!(st.0.controller.borrow_mut().view().eol, "LF");
    }

    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEol(1)));
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEncoding(1)));
    {
        let st = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let (eol, enc) = {
            let buf = c
                .active_buffer()
                .unwrap_or_else(|| panic!("missing active buffer"));
            (buf.metadata().line_ending(), buf.metadata().encoding())
        };
        assert_eq!(eol, LineEnding::CrLf);
        assert_eq!(enc, TextEncoding::Utf16Le);
        let view = c.view();
        assert_eq!((view.eol, view.encoding), ("CRLF", "UTF-16 LE"));
    }

    // Unsupported encoding index must emit an honest notice without mutating the buffer.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEncoding(99)));
    {
        let st = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.controller.borrow_mut().view().encoding, "UTF-16 LE");
        let expected = crate::workbench_app::i18n::tr_args(
            "statusbar-encoding-switch-unsupported",
            &[("label", kode_core::i18n::ArgValue::Str("unknown"))],
        );
        assert_eq!(st.0.shell.notice.as_deref(), Some(expected.as_str()));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// B4 / E0-022: every statusbar picker opens, applies, and cancels, and the font-size pill opens
/// the picker instead of silently incrementing the size.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single end-to-end picker lifecycle scenario for the whole statusbar picker set"
)]
fn statusbar_pickers_open_apply_and_cancel_without_font_auto_increment() {
    use super::super::actions::StatusbarMsg;
    use super::super::pickers::StatusbarPickerKind;
    use crate::workbench_app::messages::WorkbenchMsg;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    let dir = std::env::temp_dir().join(format!("kode-b4-picker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session =
        crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("init failed: {e}"));

    let open_kind = |session: &crate::fixture::WorkbenchSession<HeadlessHost>| {
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .statusbar_picker
            .open
    };

    // E0-022 regression: opening the font-size picker must not step 13 -> 14.
    let before = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell
        .settings
        .font_size;
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
        StatusbarPickerKind::CodeFontSize,
    )));
    assert_eq!(open_kind(&session), Some(StatusbarPickerKind::CodeFontSize));
    let after = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell
        .settings
        .font_size;
    assert_eq!(
        after, before,
        "opening the picker must not change font size"
    );
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ClosePicker));
    assert_eq!(open_kind(&session), None, "cancel must close the picker");

    // Every picker opens and cancels cleanly.
    for kind in [
        StatusbarPickerKind::CodeFontSize,
        StatusbarPickerKind::Language,
        StatusbarPickerKind::Encoding,
        StatusbarPickerKind::Eol,
        StatusbarPickerKind::Indent,
        StatusbarPickerKind::LspStatus,
        StatusbarPickerKind::VisibilityMenu,
    ] {
        let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(kind)));
        assert_eq!(open_kind(&session), Some(kind), "{kind:?} must open");
        let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::ClosePicker));
        assert_eq!(open_kind(&session), None, "{kind:?} must cancel");
    }

    // Applying a picker option updates state and closes the picker.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
        StatusbarPickerKind::CodeFontSize,
    )));
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetFontSize(20)));
    {
        let st = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.shell.settings.font_size, 20);
        assert_eq!(st.0.shell.statusbar_picker.open, None);
    }

    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::TogglePicker(
        StatusbarPickerKind::Indent,
    )));
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetTabSize(2)));
    {
        let st = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.shell.settings.tab_size, 2);
        assert_eq!(st.0.shell.statusbar_picker.open, None);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies the dynamic language picker covers Plain Text + all 35 built-in languages and
/// applies a real per-tab override that updates both the statusbar readout and lexer spans.
#[test]
fn dynamic_language_picker_overrides_active_tab_and_syntax_highlighting() {
    use super::super::actions::StatusbarMsg;
    use super::super::pickers::language_options;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::model::SyntaxKind;
    use kode_editor::{Language, LanguageResolution};
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    let options = language_options();
    assert_all_builtin_languages_listed(&options);

    let dir = std::env::temp_dir().join(format!("kode-u1-lang-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let _ = std::fs::write(dir.join("notes.txt"), "fn main() { let x = 1; }\n");
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session =
        crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("init failed: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        c.open_file("notes.txt").unwrap_or_else(|e| panic!("open: {e}"));
        let view = c.view();
        assert_eq!(view.language, "Plain Text");
        assert!(view.editor_lines[0].spans.iter().all(|span| span.kind == SyntaxKind::Body));
    }
    let rust_idx = options
        .iter()
        .position(|opt| opt.resolution == LanguageResolution::Highlighted(Language::Rust))
        .unwrap_or_else(|| panic!("missing Rust index"));
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetLanguage(rust_idx as u8)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let view = c.view();
        assert_eq!(view.language, "Rust");
        assert!(view.editor_lines[0].spans.iter().any(|span| span.kind == SyntaxKind::Keyword));
    }
    // Switching back to Plain Text clears highlighting immediately.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetLanguage(0)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let view = c.view();
        assert_eq!(view.language, "Plain Text");
        assert!(view.editor_lines[0].spans.iter().all(|span| span.kind == SyntaxKind::Body));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_all_builtin_languages_listed(
    options: &[super::super::language_picker::LanguageOption],
) {
    use kode_editor::{Language, LanguageResolution};
    assert_eq!(options.len(), 1 + Language::ALL.len());
    assert_eq!(options[0].resolution, LanguageResolution::PlainText);
    assert_eq!(options[0].label, "Plain Text");
    for lang in Language::ALL {
        assert!(
            options
                .iter()
                .any(|opt| opt.resolution == LanguageResolution::Highlighted(lang)),
            "missing language {lang:?} in dynamic picker"
        );
    }
}

/// Verifies the cursor-selection readout formats bilingually and keeps the full breadcrumb tail.
#[test]
fn cursor_selection_count_formats_bilingually_and_preserves_full_breadcrumb() {
    use crate::workbench_app::emit::statusbar::breadcrumbs::parse_breadcrumb_segments;
    use kode_core::i18n::{ArgValue, EvalContext, LocaleId, format_message, load_embedded_locale};
    let en = load_embedded_locale(LocaleId::EnUs).unwrap_or_else(|e| panic!("en-US: {e:?}"));
    let zh = load_embedded_locale(LocaleId::ZhCn).unwrap_or_else(|e| panic!("zh-CN: {e:?}"));
    let args = [
        ("line", ArgValue::Int(4)),
        ("col", ArgValue::Int(12)),
        ("count", ArgValue::Int(7)),
    ];
    let ctx_en = EvalContext {
        locale: LocaleId::EnUs,
        args: &args,
        platform: "windows",
        primary: &en,
        fallback: &en,
        debug_missing: false,
    };
    let ctx_zh = EvalContext {
        locale: LocaleId::ZhCn,
        args: &args,
        platform: "windows",
        primary: &zh,
        fallback: &en,
        debug_missing: false,
    };
    assert_eq!(
        format_message(&ctx_en, "statusbar-cursor-pos-selected"),
        "Ln 4, Col 12 (7 selected)"
    );
    assert_eq!(
        format_message(&ctx_zh, "statusbar-cursor-pos-selected"),
        "行 4, 列 12 (已选 7 个字符)"
    );

    let full = "crates/very_long_pkg_name/src/sub_a/sub_b/sub_c/extremely_nested_file.rs";
    let segs = parse_breadcrumb_segments(full, &[]);
    assert_eq!(segs.len(), 7);
    assert_eq!(segs[0].label, "crates");
    assert_eq!(segs[6].label, "extremely_nested_file.rs");
}
