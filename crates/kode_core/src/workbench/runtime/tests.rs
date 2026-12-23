// @author kongweiguang
#![deny(unsafe_code)]

//! Workbench generation, precedence, and trust pipeline conformance tests.

use super::*;
use crate::services::{
    CommandDefinition, CommandId, ContextKey, ContextKeyService, ContextPredicate, OwnerId,
};
use crate::workbench::{ConfigTier, DiagnosticSeverity, KeySequence, ResolvedSetting};

/// Keeps test source identity construction consistent across pipeline fixtures.
fn source(pack: &str, tier: ConfigTier, text: &str) -> ConfigSource {
    ConfigSource::new(pack, format!("{pack}/workbench.jsonc"), tier, text)
}

/// Confirms a malformed candidate reports exact identity and preserves the prior generation.
#[test]
fn atomic_reload_keeps_previous_generation_on_schema_failure() {
    let store = WorkbenchConfigStore::default();
    let first = store
        .reload(
            vec![source(
                "good",
                ConfigTier::User,
                r#"{"settings":{"mode":"safe"}}"#,
            )],
            WorkspaceTrust::Trusted,
        )
        .unwrap_or_else(|error| panic!("valid reload failed: {error:?}"));
    assert_eq!(first.generation(), 1);
    let before = store.snapshot();
    let error = store
        .reload(
            vec![source(
                "broken",
                ConfigTier::User,
                "{\n  \"tasks\": [{\"id\": \"build\"}]\n}",
            )],
            WorkspaceTrust::Trusted,
        )
        .err()
        .unwrap_or_else(|| panic!("broken reload unexpectedly published"));
    assert_eq!(error.stage(), ReloadStage::SchemaValidate);
    let diagnostic = &error.diagnostics()[0];
    assert_eq!(diagnostic.pack_id(), "broken");
    assert_eq!(diagnostic.file_path(), "broken/workbench.jsonc");
    assert_eq!(diagnostic.field_path(), "$.tasks[0].executable");
    assert_eq!((diagnostic.line(), diagnostic.column()), (2, 13));
    assert!(!diagnostic.message().is_empty());
    let after = store.snapshot();
    assert_eq!(after.generation(), before.generation());
    assert_eq!(after.setting("mode"), before.setting("mode"));
}

/// Confirms the five config tiers resolve in their documented order.
#[test]
fn config_precedence_is_builtin_extension_user_workspace_session() {
    let store = WorkbenchConfigStore::default();
    let tiers = [
        (ConfigTier::BuiltIn, "builtin", "built-in"),
        (ConfigTier::ExtensionPack, "extension", "extension"),
        (ConfigTier::User, "user", "user"),
        (ConfigTier::TrustedWorkspace, "workspace", "workspace"),
        (ConfigTier::SessionOverride, "session", "session"),
    ];
    let mut sources = Vec::new();
    for (tier, pack, value) in tiers {
        sources.push(source(
            pack,
            tier,
            &format!("{{\"settings\":{{\"mode\":\"{value}\"}}}}"),
        ));
        store
            .reload(sources.clone(), WorkspaceTrust::Trusted)
            .unwrap_or_else(|error| panic!("precedence reload failed: {error:?}"));
        let resolved = store.snapshot().setting("mode");
        assert_eq!(resolved.as_ref().map(ResolvedSetting::tier), Some(tier));
        assert_eq!(
            resolved
                .and_then(|item| item.value().as_str().map(str::to_owned))
                .as_deref(),
            Some(value)
        );
    }
}

/// Confirms a workspace task parses while launch authorization remains separately trust-gated.
#[test]
fn untrusted_workspace_task_is_parsed_but_not_authorized() {
    let runtime = WorkbenchRuntime::default();
    runtime
        .reload(vec![source(
            "workspace",
            ConfigTier::TrustedWorkspace,
            r#"{"tasks":[{"id":"build","executable":"cargo","args":["build"]}]}"#,
        )])
        .unwrap_or_else(|error| panic!("task parse failed: {error:?}"));
    assert!(runtime.tasks().get("build").is_some());
    assert_eq!(
        runtime
            .tasks()
            .authorize_launch("build", runtime.trust().current()),
        Err(crate::services::TaskError::WorkspaceTrustRequired)
    );
    runtime.trust().trust_workspace();
    assert_eq!(
        runtime
            .tasks()
            .authorize_launch("build", runtime.trust().current()),
        Ok(())
    );
}

/// Confirms an untrusted workspace cannot replace a lower-tier executable task.
#[test]
fn untrusted_workspace_cannot_override_lower_tier_task() {
    let store = WorkbenchConfigStore::default();
    let report = store
        .reload(
            vec![
                source(
                    "user",
                    ConfigTier::User,
                    r#"{"tasks":[{"id":"build","executable":"safe-build"}]}"#,
                ),
                source(
                    "workspace",
                    ConfigTier::TrustedWorkspace,
                    r#"{"tasks":[{"id":"build","executable":"other-build"}]}"#,
                ),
            ],
            WorkspaceTrust::Untrusted,
        )
        .unwrap_or_else(|error| panic!("trust check reload failed: {error:?}"));
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|item| item.severity() == DiagnosticSeverity::Warning)
    );
    assert_eq!(
        store.snapshot().resolved.tasks["build"].value.executable,
        "safe-build"
    );
}

/// Confirms theme colors, text scopes, and semantic palette parse as one validated subset.
#[test]
fn theme_subset_parses_colors_tokens_and_semantic_palette() {
    let runtime = WorkbenchRuntime::default();
    runtime
        .reload(vec![source(
            "user-theme",
            ConfigTier::User,
            r##"{"settings":{"theme":"paper"},"themes":[{"id":"paper","colors":{"editor.background":"#F0F0F0"},"tokenColors":[{"scope":["comment","punctuation"],"settings":{"foreground":"#008000","fontStyle":"italic"}}],"semanticTokenColors":{"class":"#006060"}}]}"##,
        )])
        .unwrap_or_else(|error| panic!("theme reload failed: {error:?}"));
    let theme = runtime
        .themes()
        .get("paper")
        .unwrap_or_else(|| panic!("theme did not publish"));
    assert_eq!(theme.colors()["editor.background"], "#F0F0F0");
    assert_eq!(theme.token_colors()[0].scopes().len(), 2);
    assert_eq!(theme.semantic_token_colors()["class"], "#006060");
}

/// Confirms a chord override applies only when the shared context service matches.
#[test]
fn keymap_chord_context_and_override_precedence_are_deterministic() {
    let commands = CommandRegistry::default();
    let definitions = vec![
        CommandDefinition::new(
            CommandId::new("editor.old"),
            "Old",
            ContextPredicate::All(Vec::new()),
            |_| Ok(()),
        ),
        CommandDefinition::new(
            CommandId::new("editor.new"),
            "New",
            ContextPredicate::All(Vec::new()),
            |_| Ok(()),
        ),
    ];
    let _lease = commands
        .register_namespace("editor", OwnerId::new(7), definitions)
        .unwrap_or_else(|error| panic!("command registration failed: {error:?}"));
    let store = WorkbenchConfigStore::new(commands);
    store
        .reload(
            vec![
                source(
                    "extension",
                    ConfigTier::ExtensionPack,
                    r#"{"keymaps":[{"key":"ctrl+k ctrl+p","command":"editor.old","when":"editor.focus"}]}"#,
                ),
                source(
                    "user",
                    ConfigTier::User,
                    r#"{"keymaps":[{"key":"ctrl+k ctrl+p","command":"editor.new","when":"editor.focus"}]}"#,
                ),
            ],
            WorkspaceTrust::Trusted,
        )
        .unwrap_or_else(|error| panic!("keymap reload failed: {error:?}"));
    let sequence = KeySequence::parse("CTRL+K ctrl+p")
        .unwrap_or_else(|error| panic!("key sequence failed: {error}"));
    let mut context = ContextKeyService::default();
    let focus = ContextKey::<bool>::new("editor.focus");
    context.set(&focus, true);
    assert_eq!(
        KeymapRegistry::new(store.clone())
            .resolve(&sequence, &context)
            .as_ref()
            .map(CommandId::as_str),
        Some("editor.new")
    );
    context.remove(&focus);
    assert_eq!(
        KeymapRegistry::new(store).resolve(&sequence, &context),
        None
    );
}

/// Confirms LSP and formatter descriptors stay inert until workspace trust is explicit.
#[test]
fn lsp_and_formatter_descriptors_require_workspace_trust() {
    let runtime = WorkbenchRuntime::default();
    runtime
        .reload(vec![source(
            "tools",
            ConfigTier::ExtensionPack,
            r#"{"lspServers":[{"id":"rust","executable":"rust-analyzer","args":[],"languages":["rust"]}],"formatters":[{"id":"fmt","executable":"rustfmt","args":[],"languages":["rust"]}]}"#,
        )])
        .unwrap_or_else(|error| panic!("executable descriptors failed to parse: {error:?}"));
    assert!(
        runtime
            .executables()
            .get(ExecutableKind::LanguageServer, "rust")
            .is_some()
    );
    assert_eq!(
        runtime.executables().authorize_launch(
            ExecutableKind::LanguageServer,
            "rust",
            runtime.trust().current()
        ),
        Err(crate::workbench::ProcessAuthorizationError::WorkspaceTrustRequired)
    );
    runtime.trust().trust_workspace();
    assert_eq!(
        runtime.executables().authorize_launch(
            ExecutableKind::Formatter,
            "fmt",
            runtime.trust().current()
        ),
        Ok(())
    );
}
