// @author kongweiguang

//! Lazy Helix-style `grammars/<lang>.dll` bridge wired into the live `kode` editor highlighter.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kode_editor::{
    GrammarStatus, HighlightSpan, Language, PluggableSyntaxEngine, TreeSitterEngine,
    TsGrammarRegistry,
};

/// Returns the shared lazy `TreeSitterEngine` rooted beside the running `kode.exe`.
fn shared_engine() -> &'static TreeSitterEngine {
    static ENGINE: OnceLock<TreeSitterEngine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let grammars = exe_dir.join("grammars");
        let queries = exe_dir.join("assets").join("queries");
        TreeSitterEngine::new(TsGrammarRegistry::new(grammars, queries))
    })
}

/// Highlights `line` using an ABI-validated external grammar DLL when loaded, else `None`.
pub(super) fn highlight_line(lang: Language, line: &str) -> Option<Vec<HighlightSpan>> {
    let ts_id = treesitter_lang_id(lang)?;
    let engine = shared_engine();
    if !matches!(engine.status(ts_id), GrammarStatus::Ready { .. }) {
        return None;
    }
    Some(engine.highlight_line(ts_id, line, None))
}

/// Returns the canonical `grammars/<id>.dll` stem for the 10 first-batch languages.
pub(super) const fn treesitter_lang_id(lang: Language) -> Option<&'static str> {
    match lang {
        Language::Rust => Some("rust"),
        Language::Toml => Some("toml"),
        Language::Json => Some("json"),
        Language::Markdown => Some("markdown"),
        Language::TypeScript => Some("typescript"),
        Language::Python => Some("python"),
        Language::C => Some("c"),
        Language::Shell => Some("bash"),
        Language::Yaml => Some("yaml"),
        Language::Html => Some("html"),
        _ => None,
    }
}

/// Returns a locale-neutral Fluent key describing the active syntax backend for `path`.
#[allow(dead_code, reason = "Consumed by statusbar syntax backend indicator")]
pub(crate) fn status_key_for_language(lang: Option<Language>) -> &'static str {
    let Some(ts_id) = lang.and_then(treesitter_lang_id) else {
        return "syntax-backend-builtin";
    };
    shared_engine().status(ts_id).statusbar_key()
}
