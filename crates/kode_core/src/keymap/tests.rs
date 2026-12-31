// @author kongweiguang
#![deny(unsafe_code)]

//! WP-F3 verification tests: presets, zero hard conflicts, scoped Ctrl+D, chords,
//! user delta persistence, JetBrains/VS Code importers, and fuzzy scorer.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::commands::{ActionRegistry, WhenContext};

static TMP_KEYMAP_SEQ: AtomicU64 = AtomicU64::new(1);

#[test]
fn default_preset_is_intellij_idea_and_all_three_presets_have_zero_hard_conflicts() {
    let default_engine = KeymapEngine::default();
    assert_eq!(default_engine.preset(), KeymapPresetId::IntelliJIdea);
    assert_eq!(default_engine.preset().as_str(), "intellij-idea");

    let reg = ActionRegistry::new();
    for preset in [
        KeymapPresetId::IntelliJIdea,
        KeymapPresetId::VsCode,
        KeymapPresetId::Eclipse,
    ] {
        let engine = KeymapEngine::with_preset(preset);
        let conflicts = engine.detect_conflicts();
        assert!(
            conflicts.is_empty(),
            "preset {preset:?} has hard conflicts: {conflicts:?}"
        );
        for binding in engine.bindings() {
            assert!(
                reg.contains(&binding.action),
                "preset {preset:?} references unknown action {}",
                binding.action
            );
        }
    }
}

#[test]
fn ctrl_d_alt_arrows_and_shift_f6_scope_isolation() {
    let mut engine = KeymapEngine::default();
    let ctrl_d = KeyStroke::parse("Ctrl+D").unwrap_or_else(|| panic!("bad Ctrl+D"));
    let ctrl_f4 = KeyStroke::parse("Ctrl+F4").unwrap_or_else(|| panic!("bad Ctrl+F4"));
    let ctrl_w = KeyStroke::parse("Ctrl+W").unwrap_or_else(|| panic!("bad Ctrl+W"));
    let ctrl_alt_s = KeyStroke::parse("Ctrl+Alt+S").unwrap_or_else(|| panic!("bad Ctrl+Alt+S"));
    let alt_left = KeyStroke::parse("Alt+Left").unwrap_or_else(|| panic!("bad Alt+Left"));
    let shift_f6 = KeyStroke::parse("Shift+F6").unwrap_or_else(|| panic!("bad Shift+F6"));
    let double_shift = KeyStroke::parse("Double Shift").unwrap_or_else(|| panic!("bad Double Shift"));

    assert_eq!(
        engine.resolve_stroke(&ctrl_d, 10, &WhenContext::flags(&["editorTextFocus"])),
        ResolveOutcome::Matched("editor.duplicateLine")
    );
    assert_eq!(
        engine.resolve_stroke(&ctrl_d, 20, &WhenContext::flags(&["gitLogFocus"])),
        ResolveOutcome::Matched("git.showDiff")
    );
    assert_eq!(
        engine.resolve_stroke(&ctrl_d, 30, &WhenContext::flags(&["commitPanelFocus"])),
        ResolveOutcome::Matched("git.showDiff")
    );
    assert_eq!(
        engine.resolve_stroke(&ctrl_f4, 40, &WhenContext::default()),
        ResolveOutcome::Matched("view.closeTab")
    );
    assert_eq!(
        engine.resolve_stroke(&ctrl_w, 50, &WhenContext::flags(&["editorTextFocus"])),
        ResolveOutcome::Matched("editor.extendSelection")
    );
    assert_eq!(
        engine.resolve_stroke(&ctrl_alt_s, 60, &WhenContext::default()),
        ResolveOutcome::Matched("settings.open")
    );
    assert_eq!(
        engine.resolve_stroke(&alt_left, 70, &WhenContext::flags(&["inDiffView"])),
        ResolveOutcome::Matched("git.prevChangedFile")
    );
    assert_eq!(
        engine.resolve_stroke(&alt_left, 80, &WhenContext::default()),
        ResolveOutcome::Matched("view.prevTab")
    );
    assert_eq!(
        engine.resolve_stroke(&shift_f6, 90, &WhenContext::flags(&["editorTextFocus"])),
        ResolveOutcome::Matched("lsp.rename")
    );
    assert_eq!(
        engine.resolve_stroke(&shift_f6, 100, &WhenContext::flags(&["projectFocus"])),
        ResolveOutcome::Matched("file.rename")
    );
    assert_eq!(
        engine.resolve_stroke(&double_shift, 110, &WhenContext::default()),
        ResolveOutcome::Matched("workbench.searchEverywhere")
    );
}

#[test]
fn two_step_chord_and_1500ms_timeout_expiry() {
    let mut engine = KeymapEngine::with_preset(KeymapPresetId::VsCode);
    engine.push_override(KeyBinding {
        chord: parse_chord("Ctrl+X Ctrl+S").unwrap_or_default(),
        action: "file.save".to_owned(),
        when: None,
        source: BindingSource::User,
        negated: false,
    });
    let first = KeyStroke::parse("Ctrl+X").unwrap_or_else(|| panic!("bad first"));
    let second = KeyStroke::parse("Ctrl+S").unwrap_or_else(|| panic!("bad second"));
    let ctx = WhenContext::default();

    assert_eq!(engine.resolve_stroke(&first, 1_000, &ctx), ResolveOutcome::PrefixPending);
    assert_eq!(engine.resolve_stroke(&second, 1_800, &ctx), ResolveOutcome::Matched("file.save"));

    // After > 1500ms timeout, the pending prefix expires and falls back to standalone Ctrl+S.
    assert_eq!(engine.resolve_stroke(&first, 5_000, &ctx), ResolveOutcome::PrefixPending);
    assert_eq!(
        engine.resolve_stroke(&second, 5_000 + CHORD_TIMEOUT_MS + 1, &ctx),
        ResolveOutcome::Matched("file.save")
    );
    engine.push_override(KeyBinding {
        chord: parse_chord("Ctrl+X Ctrl+Z").unwrap_or_default(),
        action: "editor.undo".to_owned(),
        when: None,
        source: BindingSource::User,
        negated: false,
    });
    let z = KeyStroke::parse("Ctrl+Z").unwrap_or_else(|| panic!("bad z"));
    assert_eq!(engine.resolve_stroke(&first, 9_000, &ctx), ResolveOutcome::PrefixPending);
    assert_eq!(
        engine.resolve_stroke(&z, 9_000 + CHORD_TIMEOUT_MS + 1, &ctx),
        ResolveOutcome::Unmatched
    );
}

#[test]
fn user_keymap_json_override_negate_and_atomic_roundtrip() {
    let seq = TMP_KEYMAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("kode-wp-f3-keymap-{}-{seq}.json", std::process::id()));
    let cfg = UserKeymapConfig {
        preset: KeymapPresetId::IntelliJIdea,
        bindings: vec![
            UserBindingDelta {
                chord: "Ctrl+G".to_owned(),
                action: "editor.gotoLine".to_owned(),
                when: None,
                negated: true,
            },
            UserBindingDelta {
                chord: "Ctrl+Shift+G".to_owned(),
                action: "editor.gotoLine".to_owned(),
                when: Some("editorTextFocus".to_owned()),
                negated: false,
            },
        ],
    };
    cfg.save_atomic(&path).unwrap_or_else(|e| panic!("save failed: {e}"));
    let loaded = UserKeymapConfig::load(&path).unwrap_or_else(|e| panic!("load failed: {e}"));
    let _ = fs::remove_file(&path);
    assert_eq!(loaded, cfg);

    let mut engine = KeymapEngine::with_preset(loaded.preset);
    for binding in loaded.to_bindings() {
        engine.push_override(binding);
    }
    let ctrl_g = KeyStroke::parse("Ctrl+G").unwrap_or_else(|| panic!("bad Ctrl+G"));
    let ctrl_shift_g = KeyStroke::parse("Ctrl+Shift+G").unwrap_or_else(|| panic!("bad Ctrl+Shift+G"));
    assert_eq!(
        engine.resolve_stroke(&ctrl_g, 0, &WhenContext::flags(&["editorTextFocus"])),
        ResolveOutcome::Unmatched
    );
    assert_eq!(
        engine.resolve_stroke(&ctrl_shift_g, 1, &WhenContext::flags(&["editorTextFocus"])),
        ResolveOutcome::Matched("editor.gotoLine")
    );
}

#[test]
fn jetbrains_xml_and_vscode_json_import_with_unknown_command_warnings() {
    let reg = ActionRegistry::new();
    let xml = r#"<keymap name="Custom">
        <action id="GotoFile"><keyboard-shortcut first-keystroke="Ctrl+Shift+O"/></action>
        <action id="Unknown.Plugin.Action"><keyboard-shortcut first-keystroke="Ctrl+Alt+9"/></action>
    </keymap>"#;
    let jb = import_jetbrains_xml(xml, &reg);
    assert_eq!(jb.imported.len(), 1);
    assert_eq!(jb.imported[0].action, "workbench.quickOpen");
    assert_eq!(jb.warnings.len(), 1);
    assert_eq!(jb.warnings[0].raw_action, "Unknown.Plugin.Action");

    let vscode = r#"[
        {"key": "ctrl+shift+p", "command": "workbench.action.showCommands"},
        {"key": "ctrl+alt+8", "command": "mystery.unknown.command"},
        {"key": "ctrl+d", "command": "-editor.action.deleteLines", "when": "editorTextFocus"}
    ]"#;
    let vs = import_vscode_keybindings_json(vscode, &reg);
    assert_eq!(vs.imported.len(), 2);
    assert_eq!(vs.imported[0].action, "workbench.commandPalette");
    assert!(vs.imported[1].negated);
    assert_eq!(vs.warnings.len(), 1);
    assert_eq!(vs.warnings[0].raw_action, "mystery.unknown.command");
}

#[test]
fn fuzzy_scorer_boosts_open_tab_basename_exact_and_word_boundary() {
    let items = [
        FuzzyScoreInput {
            path_or_label: "a/b/c/d/my_app_file.rs",
            is_open_tab: false,
            recency_bonus: 0,
        },
        FuzzyScoreInput {
            path_or_label: "src/app.rs",
            is_open_tab: false,
            recency_bonus: 5,
        },
        FuzzyScoreInput {
            path_or_label: "src/app.rs",
            is_open_tab: true,
            recency_bonus: 20,
        },
    ];
    let ranked = rank_fuzzy_candidates(&items, "app.rs");
    assert_eq!(ranked.first().map(|c| c.index), Some(2));
    assert_eq!(ranked.get(1).map(|c| c.index), Some(1));
    assert!(ranked[0].score > ranked[1].score);
    assert!(ranked[1].score > ranked[2].score);
}

#[test]
fn default_preset_includes_wave35_to_40_daily_driver_shortcuts_without_conflicts() {
    let engine = KeymapEngine::default();
    assert!(engine.detect_conflicts().is_empty());

    let expected = [
        ("Ctrl+E", &[][..], "workbench.recentFiles"),
        ("Ctrl+F12", &["editorTextFocus"], "editor.gotoSymbol"),
        ("F2", &["editorTextFocus"], "lsp.nextDiagnostic"),
        ("Shift+F2", &["editorTextFocus"], "lsp.prevDiagnostic"),
        ("Ctrl+Shift+-", &["editorTextFocus"], "editor.collapseFold"),
        ("Ctrl+Shift+=", &["editorTextFocus"], "editor.expandFold"),
        ("Ctrl+Shift+[", &["editorTextFocus"], "editor.foldAll"),
        ("Ctrl+Shift+]", &["editorTextFocus"], "editor.unfoldAll"),
        ("Ctrl+Shift+M", &["editorTextFocus"], "editor.gotoMatchingBracket"),
        ("Ctrl+/", &["editorTextFocus"], "editor.lineComment"),
        ("Shift+Alt+F", &["editorTextFocus"], "editor.formatDocument"),
        ("Ctrl+Alt+L", &["editorTextFocus"], "editor.formatDocument"),
        ("Ctrl+Alt+Shift+A", &["editorTextFocus", "isGitRepo"], "git.toggleBlame"),
        ("Ctrl+Shift+T", &["terminalFocus"], "terminal.new"),
        ("Ctrl+Shift+W", &["terminalFocus"], "terminal.close"),
        ("Alt+Insert", &["projectFocus"], "file.new"),
        ("F7", &["inDiffView"], "git.nextHunk"),
        ("Shift+F7", &["inDiffView"], "git.prevHunk"),
    ];
    for (spec, flags, action) in expected {
        let chord = parse_chord(spec).unwrap_or_else(|| panic!("bad chord {spec}"));
        let ctx = WhenContext::flags(flags);
        assert_eq!(
            engine.match_chord_slice(&chord, &ctx),
            Some(action),
            "expected {spec} with {flags:?} to resolve to {action}"
        );
    }
}
