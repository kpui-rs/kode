// @author kongweiguang

//! Acceptance tests for grammar budgets, generation publication, and semantic roles.

use std::sync::{Mutex, MutexGuard};
use std::thread;

use super::{
    GrammarError, GrammarMode, GrammarRegistry, LanguageDefinition, MAX_DEFINITION_BYTES,
    MAX_DFA_CACHE_BYTES, MAX_GRAMMAR_MATCHERS, MAX_GRAMMAR_MODES, MAX_MODE_STACK_DEPTH,
    MAX_NFA_BYTES, MAX_PATTERN_BYTES, MAX_REGEX_NESTING, MAX_WORKSPACE_GRAMMAR_CACHE_BYTES,
    MatcherDefinition, ModeAction, SemanticRole, SyntaxProvider, workspace_cache_bytes,
};
use crate::Language;

/// Process-wide lock serializing tests that mutate the shared grammar budget atomics.
///
/// `WORKSPACE_BYTES` and `GLOBAL_COMPILATIONS` are process-global, so parallel tests
/// that reserve or exhaust them can starve each other and flake. Every test that calls
/// `reload_when_slot_opens` or asserts on `workspace_cache_bytes` must hold this lock.
static GRAMMAR_BUDGET_TEST_LOCK: Mutex<()> = Mutex::new(());

/// Acquires the grammar-budget test lock, recovering from poisoning so a panicked
/// test never cascades failures into unrelated tests.
fn lock_grammar_budget() -> MutexGuard<'static, ()> {
    GRAMMAR_BUDGET_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Repeats a failed only-when-busy compilation without hiding any other structured error.
fn reload_when_slot_opens(
    registry: &GrammarRegistry,
    definition: &LanguageDefinition,
) -> Result<u64, GrammarError> {
    for _ in 0..10_000 {
        match registry.hot_reload(definition.clone()) {
            Err(GrammarError::CompilationConcurrencyLimit { .. }) => thread::yield_now(),
            result => return result,
        }
    }
    Err(GrammarError::CompilationConcurrencyLimit {
        active: 2,
        limit: 2,
    })
}

/// Confirms all required file names and extensions resolve to distinct grammar identities.
#[test]
fn distinct_language_mappings_cover_source_markup_and_build_files() {
    let required = [
        ("Dockerfile", Language::Dockerfile),
        ("Makefile", Language::Makefile),
        ("CMakeLists.txt", Language::CMake),
        ("panel.jsx", Language::Jsx),
        ("panel.tsx", Language::Tsx),
        ("main.rs", Language::Rust),
        ("main.ts", Language::TypeScript),
        ("main.py", Language::Python),
        ("main.go", Language::Go),
        ("main.c", Language::C),
        ("main.cpp", Language::Cpp),
        ("config.toml", Language::Toml),
        ("data.json", Language::Json),
        ("readme.md", Language::Markdown),
    ];
    for (path, expected) in required {
        assert_eq!(Language::from_path(path), Some(expected), "{path}");
    }
    assert_ne!(
        Language::from_path("panel.jsx"),
        Language::from_path("panel.js")
    );
    assert_ne!(
        Language::from_path("panel.tsx"),
        Language::from_path("panel.ts")
    );
}

/// Checks input bytes, mode and matcher counts, pattern length, and regex nesting hard limits.
#[test]
fn definition_budgets_reject_each_oversized_input_shape() {
    let _lock = lock_grammar_budget();
    let oversized = LanguageDefinition::new("x".repeat(MAX_DEFINITION_BYTES + 1));
    assert!(matches!(
        reload_when_slot_opens(&GrammarRegistry::new(), &oversized),
        Err(GrammarError::DefinitionTooLarge {
            limit: MAX_DEFINITION_BYTES,
            ..
        })
    ));

    let mut too_many_modes = LanguageDefinition::new("modes");
    for index in 1..=MAX_GRAMMAR_MODES {
        too_many_modes = too_many_modes.with_mode(GrammarMode::new(format!("mode-{index}")));
    }
    assert!(matches!(
        reload_when_slot_opens(&GrammarRegistry::new(), &too_many_modes),
        Err(GrammarError::TooManyModes {
            limit: MAX_GRAMMAR_MODES,
            ..
        })
    ));

    let mut too_many_matchers = LanguageDefinition::new("matchers");
    for index in 0..=MAX_GRAMMAR_MATCHERS {
        too_many_matchers = too_many_matchers.with_matcher(MatcherDefinition::new(
            format!("matcher-{index}"),
            "x",
            SemanticRole::Plain,
        ));
    }
    assert!(matches!(
        reload_when_slot_opens(&GrammarRegistry::new(), &too_many_matchers),
        Err(GrammarError::TooManyMatchers {
            limit: MAX_GRAMMAR_MATCHERS,
            ..
        })
    ));

    let too_long = LanguageDefinition::new("long-pattern").with_matcher(MatcherDefinition::new(
        "long",
        "a".repeat(MAX_PATTERN_BYTES + 1),
        SemanticRole::Plain,
    ));
    assert!(matches!(
        reload_when_slot_opens(&GrammarRegistry::new(), &too_long),
        Err(GrammarError::PatternTooLong {
            limit: MAX_PATTERN_BYTES,
            ..
        })
    ));

    let too_deep = LanguageDefinition::new("deep-pattern").with_matcher(MatcherDefinition::new(
        "deep",
        format!(
            "{}a{}",
            "(".repeat(MAX_REGEX_NESTING + 1),
            ")".repeat(MAX_REGEX_NESTING + 1)
        ),
        SemanticRole::Plain,
    ));
    assert!(matches!(
        reload_when_slot_opens(&GrammarRegistry::new(), &too_deep),
        Err(GrammarError::RegexNestingTooDeep {
            limit: MAX_REGEX_NESTING,
            ..
        })
    ));
}

/// Verifies the compiled NFA and active lazy-DFA cache remain inside their independent limits.
#[test]
fn hybrid_dfa_compilation_enforces_nfa_and_cache_budgets() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    let definition = LanguageDefinition::builtin(Language::Rust);
    reload_when_slot_opens(&registry, &definition).unwrap();
    let engine = registry.get("rust").unwrap();
    assert!(engine.nfa_bytes() <= MAX_NFA_BYTES);
    assert!(engine.dfa_cache_capacity_bytes() <= MAX_DFA_CACHE_BYTES);
    engine.tokenize("fn sample() { let value = 42; }").unwrap();
    assert!(engine.active_dfa_cache_bytes().unwrap() <= MAX_DFA_CACHE_BYTES);

    let mut oversized_nfa = LanguageDefinition::new("large-nfa");
    for index in 0..MAX_GRAMMAR_MATCHERS {
        oversized_nfa = oversized_nfa.with_matcher(MatcherDefinition::new(
            format!("repeat-{index}"),
            "a{1000}",
            SemanticRole::Plain,
        ));
    }
    assert!(matches!(
        reload_when_slot_opens(&GrammarRegistry::new(), &oversized_nfa),
        Err(GrammarError::NfaBudgetExceeded {
            limit: MAX_NFA_BYTES,
            ..
        })
    ));
}

/// Proves workspace cache accounting includes live and retired grammar generations.
#[test]
fn workspace_compiled_cache_never_exceeds_four_mib() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    let mut final_error = None;
    for index in 0..128 {
        let definition = LanguageDefinition::new(format!("cache-{index}")).with_matcher(
            MatcherDefinition::new("letter", "[a-z]+", SemanticRole::Plain),
        );
        match reload_when_slot_opens(&registry, &definition) {
            Ok(_) => {}
            Err(error @ GrammarError::WorkspaceBudgetExceeded { .. }) => {
                final_error = Some(error);
                break;
            }
            Err(error) => panic!("unexpected cache test error: {error:?}"),
        }
    }
    assert!(matches!(
        final_error,
        Some(GrammarError::WorkspaceBudgetExceeded { .. })
    ));
    assert!(workspace_cache_bytes() <= MAX_WORKSPACE_GRAMMAR_CACHE_BYTES);
}

/// Ensures a bad candidate leaves the last successful engine and generation published unchanged.
#[test]
fn failed_hot_reload_preserves_the_previous_generation() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    let valid = LanguageDefinition::new("atomic").with_matcher(MatcherDefinition::new(
        "word",
        "[a-z]+",
        SemanticRole::Keyword,
    ));
    let first_generation = reload_when_slot_opens(&registry, &valid).unwrap();
    let previous = registry.get("atomic").unwrap();
    let invalid = LanguageDefinition::new("atomic").with_matcher(MatcherDefinition::new(
        "broken",
        "[",
        SemanticRole::String,
    ));
    assert!(matches!(
        reload_when_slot_opens(&registry, &invalid),
        Err(GrammarError::RegexCompile { .. })
    ));
    let current = registry.get("atomic").unwrap();
    assert!(std::sync::Arc::ptr_eq(&previous, &current));
    assert_eq!(registry.generation(), first_generation);
    assert_eq!(current.generation(), first_generation);
}

/// Confirms empty and zero-width patterns make scalar progress and terminate cleanly.
#[test]
fn zero_width_patterns_advance_one_utf8_scalar_or_finish() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    let definition = LanguageDefinition::new("zero-width")
        .with_matcher(MatcherDefinition::new("empty", "", SemanticRole::Keyword))
        .with_matcher(MatcherDefinition::new("start", "^", SemanticRole::String))
        .with_matcher(MatcherDefinition::new(
            "optional",
            "a*",
            SemanticRole::Comment,
        ));
    reload_when_slot_opens(&registry, &definition).unwrap();
    let engine = registry.get("zero-width").unwrap();
    let report = engine.tokenize_report("🍎x").unwrap();
    assert!(report.tokens.is_empty());
    assert!(report.zero_width_matches >= 2);
    assert_eq!(report.scalar_advances, 2);
}

/// Exercises nested mode pushes and proves the 32-entry runtime stack limit is enforced.
#[test]
fn mode_stack_depth_is_checked_before_push() {
    let _lock = lock_grammar_budget();
    let mut definition = LanguageDefinition::new("stack");
    for index in 1..=MAX_MODE_STACK_DEPTH {
        definition = definition.with_mode(GrammarMode::new(format!("mode-{index}")));
    }
    for index in 1..=MAX_MODE_STACK_DEPTH {
        let previous_mode = if index == 1 {
            "default".to_owned()
        } else {
            format!("mode-{}", index - 1)
        };
        definition = definition.with_matcher(
            MatcherDefinition::new(format!("push-{index}"), "a", SemanticRole::Plain)
                .in_mode(previous_mode)
                .with_action(ModeAction::Push(format!("mode-{index}"))),
        );
    }
    let registry = GrammarRegistry::new();
    reload_when_slot_opens(&registry, &definition).unwrap();
    let engine = registry.get("stack").unwrap();
    let mut state = engine.initial_state();
    assert!(matches!(
        engine.tokenize_with_state(&"a".repeat(MAX_MODE_STACK_DEPTH), &mut state),
        Err(GrammarError::ModeStackLimitExceeded {
            limit: MAX_MODE_STACK_DEPTH
        })
    ));
}

/// Confirms semantic roles carry no direct theme or `StyleId` encoding.
#[test]
fn semantic_roles_are_theme_independent() {
    assert_eq!(SemanticRole::Function.legacy_category(), None);
    assert_eq!(
        SemanticRole::Keyword.legacy_category(),
        Some(crate::TOKEN_KEYWORD)
    );
    assert!(SemanticRole::String.hides_structure());
    assert!(SemanticRole::Comment.hides_structure());
}

/// Confirms every built-in grammar compiles under the same NFA, DFA, and workspace admission rules.
#[test]
fn every_builtin_language_definition_compiles_within_budget() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    for language in Language::ALL {
        reload_when_slot_opens(&registry, &LanguageDefinition::builtin(language)).unwrap();
    }
    assert_eq!(registry.language_count(), Language::ALL.len());
    assert!(registry.workspace_cache_bytes() <= MAX_WORKSPACE_GRAMMAR_CACHE_BYTES);
}

/// Verifies built-in JSX, TSX, and build-file grammars emit distinct role-specific rules.
#[test]
fn built_in_grammars_keep_jsx_tsx_and_build_rules_distinct() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    for language in [
        Language::Dockerfile,
        Language::Makefile,
        Language::CMake,
        Language::Jsx,
        Language::Tsx,
    ] {
        reload_when_slot_opens(&registry, &LanguageDefinition::builtin(language)).unwrap();
    }
    let docker = registry
        .get("dockerfile")
        .unwrap()
        .tokenize("FROM alpine\n")
        .unwrap();
    let make = registry
        .get("makefile")
        .unwrap()
        .tokenize("all: build\n")
        .unwrap();
    let cmake = registry
        .get("cmake")
        .unwrap()
        .tokenize("project(sample)\n")
        .unwrap();
    let jsx = registry.get("jsx").unwrap().tokenize("<Panel />").unwrap();
    let tsx = registry
        .get("tsx")
        .unwrap()
        .tokenize("interface View {}\n<Panel />")
        .unwrap();
    assert!(
        docker
            .iter()
            .any(|token| token.role() == SemanticRole::Keyword)
    );
    assert!(make.iter().any(|token| token.role() == SemanticRole::Label));
    assert!(
        cmake
            .iter()
            .any(|token| token.role() == SemanticRole::Function)
    );
    assert!(jsx.iter().any(|token| token.role() == SemanticRole::Tag));
    assert!(tsx.iter().any(|token| token.role() == SemanticRole::Tag));
    assert!(
        tsx.iter()
            .any(|token| { token.role() == SemanticRole::Keyword && token.range() == (0..9) })
    );
}

/// Checks distinct semantic roles emitted by the built-in grammars for Java, Kotlin, XML, YAML, and `GitIgnore`.
#[test]
fn builtin_grammars_emit_distinct_roles_for_new_languages() {
    let _lock = lock_grammar_budget();
    let registry = GrammarRegistry::new();
    let cases: &[(Language, &str, &[SemanticRole])] = &[
        (
            Language::Java,
            "@Override\npublic String name = \"ok\"; // note\n",
            &[
                SemanticRole::Attribute,
                SemanticRole::Keyword,
                SemanticRole::Type,
                SemanticRole::String,
                SemanticRole::Comment,
            ],
        ),
        (
            Language::Kotlin,
            "@JvmStatic\nfun value(): Int = 10 /* block */\n",
            &[
                SemanticRole::Attribute,
                SemanticRole::Keyword,
                SemanticRole::Type,
                SemanticRole::Number,
                SemanticRole::Comment,
            ],
        ),
        (
            Language::Xml,
            "<!-- c -->\n<node attr=\"v\">text</node>\n",
            &[
                SemanticRole::Comment,
                SemanticRole::Tag,
                SemanticRole::String,
                SemanticRole::Attribute,
            ],
        ),
        (
            Language::Yaml,
            "# cfg\nenabled: true\ncount: 2\n",
            &[
                SemanticRole::Comment,
                SemanticRole::Property,
                SemanticRole::Keyword,
                SemanticRole::Number,
            ],
        ),
        (
            Language::GitIgnore,
            "# ignore\ntarget/\n!keep.log\n",
            &[
                SemanticRole::Comment,
                SemanticRole::Tag,
                SemanticRole::Keyword,
            ],
        ),
    ];
    for &(language, sample, expected_roles) in cases {
        reload_when_slot_opens(&registry, &LanguageDefinition::builtin(language)).unwrap();
        let tokens = registry
            .get(language.id())
            .unwrap()
            .tokenize(sample)
            .unwrap();
        for &role in expected_roles {
            assert!(
                tokens.iter().any(|token| token.role() == role),
                "{} missing {role:?}",
                language.id()
            );
        }
    }
}
