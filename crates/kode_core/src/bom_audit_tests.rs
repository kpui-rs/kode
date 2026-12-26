// @author kongweiguang
#![deny(unsafe_code)]

//! Parameterized UTF-8 BOM vs non-BOM regression suite across all `kode_core` text parsers.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::commands::ActionRegistry;
use crate::i18n::parse_ftl;
use crate::keymap::{
    UserKeymapConfig, import_jetbrains_xml, import_vscode_keybindings_json,
};
use crate::recent_workspaces::RecentWorkspaces;
use crate::session::{SessionTabSnapshot, WorkspaceSessionSnapshot, decode_snapshot, encode_snapshot};
use crate::workbench::jsonc::JsoncParser;
use crate::workbench::session::SessionSnapshot;
use crate::workspace::{GitignoreMatcher, MultiRootWorkspace};
use crate::decode_text_input;

const BOM: &str = "\u{feff}";

fn with_optional_bom(raw: &str, bom: bool) -> String {
    if bom {
        format!("{BOM}{raw}")
    } else {
        raw.to_owned()
    }
}

#[test]
fn decode_text_input_strips_only_single_leading_bom() {
    assert_eq!(decode_text_input("{\"k\":1}"), "{\"k\":1}");
    assert_eq!(decode_text_input("\u{feff}{\"k\":1}"), "{\"k\":1}");
    assert_eq!(decode_text_input("\u{feff}\u{feff}x"), "\u{feff}x");
    assert_eq!(decode_text_input("a\u{feff}b"), "a\u{feff}b");
}

#[test]
fn settings_jsonc_bom_and_non_bom_match_light_theme() {
    let raw = "{\n  // PowerShell UTF-8 BOM regression\n  \"workbench.colorTheme\": \"kode-light\",\n}\n";
    let plain = JsoncParser.parse(&with_optional_bom(raw, false)).unwrap_or_else(|e| panic!("{e}"));
    let with_bom = JsoncParser.parse(&with_optional_bom(raw, true)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        with_bom.get("workbench.colorTheme").and_then(|v| v.as_str()),
        Some("kode-light")
    );
    assert_eq!(plain, with_bom);
}

#[test]
fn keybindings_and_importers_match_with_and_without_bom() {
    let reg = ActionRegistry::new();
    let cfg_raw = "{\"preset\":\"vscode\",\"bindings\":[{\"chord\":\"Ctrl+K\",\"action\":\"workbench.quickOpen\"}]}";
    assert_eq!(
        UserKeymapConfig::from_json_str(&with_optional_bom(cfg_raw, false)),
        UserKeymapConfig::from_json_str(&with_optional_bom(cfg_raw, true))
    );
    let vsc_raw = "[{\"key\":\"ctrl+p\",\"command\":\"workbench.action.quickOpen\"}]";
    assert_eq!(
        import_vscode_keybindings_json(&with_optional_bom(vsc_raw, false), &reg),
        import_vscode_keybindings_json(&with_optional_bom(vsc_raw, true), &reg)
    );
    let jb_xml = "<action id=\"GotoFile\"><keyboard-shortcut first-keystroke=\"control shift N\"/></action>";
    assert_eq!(
        import_jetbrains_xml(&with_optional_bom(jb_xml, false), &reg),
        import_jetbrains_xml(&with_optional_bom(jb_xml, true), &reg)
    );
}

#[test]
fn multi_root_workspace_manifest_matches_with_and_without_bom() {
    let raw = "{\"folders\":[{\"path\":\"app\",\"name\":\"App\"}],\"settings\":{\"editor.tabSize\":2}}";
    let base = Path::new("c:/demo");
    let plain = MultiRootWorkspace::parse_jsonc(&with_optional_bom(raw, false), base)
        .unwrap_or_else(|e| panic!("{e}"));
    let with_bom = MultiRootWorkspace::parse_jsonc(&with_optional_bom(raw, true), base)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plain, with_bom);
    assert_eq!(with_bom.folders.len(), 1);
}

#[test]
fn session_snapshots_and_recent_workspaces_match_with_and_without_bom() {
    let mut snap = WorkspaceSessionSnapshot::new("c:/repo");
    snap.tabs.push(SessionTabSnapshot::file("src/main.rs"));
    snap.active_tab = Some(0);
    let encoded = encode_snapshot(&snap);
    assert_eq!(
        decode_snapshot(&with_optional_bom(&encoded, false)).unwrap_or_else(|e| panic!("{e}")),
        decode_snapshot(&with_optional_bom(&encoded, true)).unwrap_or_else(|e| panic!("{e}"))
    );

    let legacy = "{\"version\":2,\"openTabs\":[\"a.rs\"],\"activePanel\":null,\"splitLayout\":[],\"dirtyRecovery\":[]}";
    assert_eq!(
        SessionSnapshot::from_jsonc(&with_optional_bom(legacy, false))
            .unwrap_or_else(|e| panic!("{e}")),
        SessionSnapshot::from_jsonc(&with_optional_bom(legacy, true))
            .unwrap_or_else(|e| panic!("{e}"))
    );

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-bom-recents-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let plain_path = dir.join("plain.json");
    let bom_path = dir.join("bom.json");
    let recents_json = "{\"version\":1,\"entries\":[{\"path\":\"c:/alpha\",\"displayName\":\"alpha\",\"lastOpenedEpochSecs\":42}]}";
    let _ = fs::write(&plain_path, with_optional_bom(recents_json, false));
    let _ = fs::write(&bom_path, with_optional_bom(recents_json, true));
    let a = RecentWorkspaces::load_from_path(&plain_path).unwrap_or_else(|e| panic!("{e}"));
    let b = RecentWorkspaces::load_from_path(&bom_path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(a, b);
    assert_eq!(b.len(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ftl_and_gitignore_match_with_and_without_bom() {
    let ftl = "app-title = Kode\nhello-user = Hello { $name }\n";
    let plain_cat = parse_ftl(&with_optional_bom(ftl, false)).unwrap_or_else(|e| panic!("{e}"));
    let bom_cat = parse_ftl(&with_optional_bom(ftl, true)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plain_cat, bom_cat);
    assert!(bom_cat.get("app-title").is_some());

    let ignore = "dist/\n*.log\n";
    let mut m_plain = GitignoreMatcher::empty();
    let mut m_bom = GitignoreMatcher::empty();
    m_plain.add_file("", &with_optional_bom(ignore, false)).unwrap_or_else(|e| panic!("{e}"));
    m_bom.add_file("", &with_optional_bom(ignore, true)).unwrap_or_else(|e| panic!("{e}"));
    assert!(m_plain.is_ignored("dist", true));
    assert!(m_bom.is_ignored("dist", true));
    assert!(m_bom.is_ignored("debug.log", false));
    assert!(!m_bom.is_ignored("src/main.rs", false));
}
