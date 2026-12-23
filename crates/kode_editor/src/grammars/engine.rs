// @author kongweiguang

//! Bounded Thompson-NFA compilation and per-mode hybrid-DFA semantic tokenization.

use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::nfa::thompson;
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input};

use super::budget::{BudgetLease, CompilationPermit};
use super::model::{
    GrammarError, GrammarState, LanguageDefinition, MAX_DFA_CACHE_BYTES, MAX_MODE_STACK_DEPTH,
    MAX_NFA_BYTES, MAX_REGEX_NESTING, SemanticToken, TokenizeReport,
};
use super::validation::{
    CompiledMatcher, advance_scalar, apply_action, compile_matchers, validate_definition,
};

#[derive(Debug)]
struct ModeDfa {
    dfa: DFA,
    matcher_indices: Vec<usize>,
}

#[derive(Debug)]
struct ActiveCache {
    mode: u8,
    cache: Cache,
}

/// Compiled self-built language grammar with bounded per-mode NFAs and one active DFA cache.
#[derive(Debug)]
pub struct GrammarEngine {
    definition: LanguageDefinition,
    mode_dfas: Vec<Option<ModeDfa>>,
    cache: Mutex<Option<ActiveCache>>,
    matchers: Vec<CompiledMatcher>,
    generation: AtomicU64,
    nfa_bytes: usize,
    total_nfa_bytes: usize,
    compiled_bytes: usize,
    _budget: BudgetLease,
}

impl GrammarEngine {
    /// Validates a definition, reserves its compile budget, and assembles its per-mode automata.
    pub(super) fn compile(definition: LanguageDefinition) -> Result<Self, GrammarError> {
        validate_definition(&definition)?;
        let _permit = CompilationPermit::acquire()?;
        let compiled_matchers = compile_matchers(&definition)?;
        let matcher_indices_by_mode =
            group_matchers_by_mode(definition.modes().len(), &compiled_matchers)?;
        let base_bytes = estimate_base_bytes(&definition);
        let initial_reservation = base_bytes.saturating_add(if compiled_matchers.is_empty() {
            0
        } else {
            MAX_NFA_BYTES
        });
        let mut budget = BudgetLease::reserve(initial_reservation)?;
        let mut compiler = thompson::Compiler::new();
        compiler.configure(
            thompson::Config::new()
                .nfa_size_limit(Some(MAX_NFA_BYTES))
                .utf8(false)
                .shrink(true),
        );
        compiler.syntax(
            syntax::Config::new()
                .nest_limit(MAX_REGEX_NESTING as u32)
                .unicode(false)
                .utf8(false),
        );
        let mut dfa_builder = DFA::builder();
        dfa_builder.configure(DFA::config().cache_capacity(MAX_DFA_CACHE_BYTES));
        let (mode_dfas, nfa_bytes, total_nfa_bytes) = compile_mode_dfas(
            &definition,
            &compiled_matchers,
            matcher_indices_by_mode,
            &mut compiler,
            &mut dfa_builder,
            base_bytes,
            &mut budget,
        )?;
        let compiled_bytes = base_bytes.saturating_add(total_nfa_bytes);
        budget.resize_to(compiled_bytes)?;
        let first_cache = mode_dfas.iter().enumerate().find_map(|(mode, compiled)| {
            compiled.as_ref().map(|mode_dfa| ActiveCache {
                mode: mode as u8,
                cache: mode_dfa.dfa.create_cache(),
            })
        });
        Ok(Self {
            definition,
            mode_dfas,
            cache: Mutex::new(first_cache),
            matchers: compiled_matchers,
            generation: AtomicU64::new(0),
            nfa_bytes,
            total_nfa_bytes,
            compiled_bytes,
            _budget: budget,
        })
    }

    /// Returns the registered language identifier.
    #[must_use]
    pub fn language_id(&self) -> &str {
        self.definition.language_id()
    }

    /// Returns the atomically published grammar generation.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Returns the largest Thompson NFA heap size among this grammar's modes.
    #[must_use]
    pub const fn nfa_bytes(&self) -> usize {
        self.nfa_bytes
    }

    /// Returns the sum of all per-mode Thompson NFA heap sizes.
    #[must_use]
    pub const fn total_nfa_bytes(&self) -> usize {
        self.total_nfa_bytes
    }

    /// Returns the configured capacity of the one active hybrid-DFA cache.
    #[must_use]
    pub const fn dfa_cache_capacity_bytes(&self) -> usize {
        MAX_DFA_CACHE_BYTES
    }

    /// Returns the current hybrid-DFA cache heap allocation.
    pub fn active_dfa_cache_bytes(&self) -> Result<usize, GrammarError> {
        let cache = self.lock_cache()?;
        Ok(cache
            .as_ref()
            .map_or(0, |active| active.cache.memory_usage()))
    }

    /// Returns the conservative compiled-cache charge held in the workspace ledger.
    #[must_use]
    pub const fn compiled_bytes(&self) -> usize {
        self.compiled_bytes
    }

    /// Creates an initial state tied to this grammar generation.
    #[must_use]
    pub fn initial_state(&self) -> GrammarState {
        GrammarState {
            generation: self.generation(),
            stack: vec![0],
        }
    }

    /// Tokenizes source and reports progress skips for zero-width patterns.
    pub fn tokenize_report(&self, source: &str) -> Result<TokenizeReport, GrammarError> {
        let mut state = self.initial_state();
        self.tokenize_with_state(source, &mut state)
    }

    /// Tokenizes one fragment while carrying a checked mode stack across fragments.
    pub fn tokenize_with_state(
        &self,
        source: &str,
        state: &mut GrammarState,
    ) -> Result<TokenizeReport, GrammarError> {
        self.validate_state(state)?;
        let mut next_stack = state.stack.clone();
        let mut report = TokenizeReport::default();
        let mut cache = self.lock_cache()?;
        self.tokenize_source(source, &mut next_stack, &mut report, &mut cache)?;
        state.stack = next_stack;
        Ok(report)
    }

    /// Rejects stale or invalid state before any source is scanned.
    fn validate_state(&self, state: &GrammarState) -> Result<(), GrammarError> {
        let grammar_generation = self.generation();
        if state.generation != grammar_generation {
            return Err(GrammarError::StaleState {
                state_generation: state.generation,
                grammar_generation,
            });
        }
        if state.stack.is_empty()
            || state.stack.len() > MAX_MODE_STACK_DEPTH
            || state
                .stack
                .iter()
                .any(|mode| usize::from(*mode) >= self.definition.modes().len())
        {
            return Err(GrammarError::InvalidState);
        }
        Ok(())
    }

    /// Scans source while keeping mutations in the candidate stack until the scan succeeds.
    fn tokenize_source(
        &self,
        source: &str,
        next_stack: &mut Vec<u8>,
        report: &mut TokenizeReport,
        cache: &mut Option<ActiveCache>,
    ) -> Result<(), GrammarError> {
        let mut cursor = 0_usize;
        while cursor < source.len() {
            cursor = self.tokenize_step(source, cursor, next_stack, report, cache)?;
        }
        Ok(())
    }

    /// Tokenizes one cursor position and always advances on an unmatched or invalid-width input.
    fn tokenize_step(
        &self,
        source: &str,
        cursor: usize,
        next_stack: &mut Vec<u8>,
        report: &mut TokenizeReport,
        cache: &mut Option<ActiveCache>,
    ) -> Result<usize, GrammarError> {
        let current_mode = next_stack
            .last()
            .copied()
            .ok_or(GrammarError::InvalidState)?;
        let Some(mode_dfa) = self
            .mode_dfas
            .get(usize::from(current_mode))
            .and_then(Option::as_ref)
        else {
            return advance_scalar(source, cursor, &mut report.scalar_advances);
        };
        let active = cache.as_mut().ok_or(GrammarError::InvalidState)?;
        if active.mode != current_mode {
            active.cache.reset(&mode_dfa.dfa);
            active.mode = current_mode;
        }
        let input = Input::new(source).range(cursor..).anchored(Anchored::Yes);
        let matched = mode_dfa
            .dfa
            .try_search_fwd(&mut active.cache, &input)
            .map_err(|error| GrammarError::SearchFailure {
                matcher: mode_dfa.matcher_indices.first().copied().unwrap_or(0),
                message: error.to_string(),
            })?;
        if active.cache.memory_usage() > MAX_DFA_CACHE_BYTES {
            return Err(GrammarError::DfaCacheBudgetExceeded {
                required: active.cache.memory_usage(),
                limit: MAX_DFA_CACHE_BYTES,
            });
        }
        let Some(matched) = matched else {
            return advance_scalar(source, cursor, &mut report.scalar_advances);
        };
        let local_matcher = matched.pattern().as_usize();
        let matcher_index = *mode_dfa
            .matcher_indices
            .get(local_matcher)
            .ok_or(GrammarError::InvalidState)?;
        let matcher = *self
            .matchers
            .get(matcher_index)
            .ok_or(GrammarError::InvalidState)?;
        let end = matched.offset();
        if end <= cursor {
            report.zero_width_matches = report.zero_width_matches.saturating_add(1);
            return advance_scalar(source, cursor, &mut report.scalar_advances);
        }
        if end > source.len() || !source.is_char_boundary(end) {
            return advance_scalar(source, cursor, &mut report.scalar_advances);
        }
        let start_u64 = u64::try_from(cursor).map_err(|_| GrammarError::OffsetOverflow)?;
        let end_u64 = u64::try_from(end).map_err(|_| GrammarError::OffsetOverflow)?;
        if let Some(token) = SemanticToken::new(start_u64..end_u64, matcher.role) {
            report.tokens.push(token);
        }
        apply_action(matcher.action, next_stack)?;
        if end <= cursor {
            return Err(GrammarError::InvalidState);
        }
        Ok(end)
    }

    /// Assigns a generation before the candidate becomes visible to registry readers.
    pub(super) fn publish_generation(&self, generation: u64) {
        self.generation.store(generation, Ordering::Release);
    }

    /// Returns a checked lock guard for the single active hybrid-DFA cache.
    fn lock_cache(&self) -> Result<MutexGuard<'_, Option<ActiveCache>>, GrammarError> {
        self.cache.lock().map_err(|_| GrammarError::LockPoisoned)
    }
}

/// Groups matcher indexes by their validated compact mode identifiers.
fn group_matchers_by_mode(
    mode_count: usize,
    compiled_matchers: &[CompiledMatcher],
) -> Result<Vec<Vec<usize>>, GrammarError> {
    let mut grouped = vec![Vec::new(); mode_count];
    for (index, matcher) in compiled_matchers.iter().enumerate() {
        grouped
            .get_mut(usize::from(matcher.mode))
            .ok_or(GrammarError::InvalidState)?
            .push(index);
    }
    Ok(grouped)
}

/// Estimates fixed definition, engine, and matcher storage before NFA compilation begins.
fn estimate_base_bytes(definition: &LanguageDefinition) -> usize {
    let matcher_storage =
        super::model::MAX_GRAMMAR_MATCHERS.saturating_mul(size_of::<CompiledMatcher>());
    let matcher_index_storage = definition
        .matchers()
        .len()
        .saturating_mul(size_of::<usize>());
    let mode_storage = definition
        .modes()
        .len()
        .saturating_mul(size_of::<Option<ModeDfa>>());
    let engine_storage =
        size_of::<GrammarEngine>().saturating_add(size_of::<usize>().saturating_mul(2));
    let registry_storage = definition.language_id().len().saturating_add(64);
    definition
        .input_bytes()
        .saturating_add(MAX_DFA_CACHE_BYTES)
        .saturating_add(size_of::<Cache>())
        .saturating_add(engine_storage)
        .saturating_add(registry_storage)
        .saturating_add(matcher_storage)
        .saturating_add(matcher_index_storage)
        .saturating_add(mode_storage)
}

/// Compiles each mode and resizes the ledger as completed NFAs become resident.
fn compile_mode_dfas(
    definition: &LanguageDefinition,
    compiled_matchers: &[CompiledMatcher],
    matcher_indices_by_mode: Vec<Vec<usize>>,
    compiler: &mut thompson::Compiler,
    dfa_builder: &mut regex_automata::hybrid::dfa::Builder,
    base_bytes: usize,
    budget: &mut BudgetLease,
) -> Result<(Vec<Option<ModeDfa>>, usize, usize), GrammarError> {
    let mode_count = definition.modes().len();
    let mut mode_dfas = Vec::with_capacity(mode_count);
    let mut max_nfa_bytes = 0_usize;
    let mut total_nfa_bytes = 0_usize;
    for (mode_index, matcher_indices) in matcher_indices_by_mode.into_iter().enumerate() {
        if matcher_indices.is_empty() {
            mode_dfas.push(None);
            continue;
        }
        let (mode_dfa, nfa_size) =
            compile_one_mode(definition, matcher_indices, compiler, dfa_builder)?;
        max_nfa_bytes = max_nfa_bytes.max(nfa_size);
        total_nfa_bytes = total_nfa_bytes.saturating_add(nfa_size);
        mode_dfas.push(Some(mode_dfa));
        let has_more_modes =
            matcher_indices_by_mode_has_remaining(compiled_matchers, mode_index, mode_count);
        budget.resize_to(
            base_bytes
                .saturating_add(total_nfa_bytes)
                .saturating_add(if has_more_modes { MAX_NFA_BYTES } else { 0 }),
        )?;
    }
    Ok((mode_dfas, max_nfa_bytes, total_nfa_bytes))
}

/// Builds one mode's bounded NFA and hybrid DFA while retaining declaration-order priority.
fn compile_one_mode(
    definition: &LanguageDefinition,
    matcher_indices: Vec<usize>,
    compiler: &mut thompson::Compiler,
    dfa_builder: &mut regex_automata::hybrid::dfa::Builder,
) -> Result<(ModeDfa, usize), GrammarError> {
    let patterns = matcher_indices
        .iter()
        .filter_map(|index| definition.matchers().get(*index))
        .map(|matcher| matcher.pattern())
        .collect::<Vec<_>>();
    let first_matcher = matcher_indices.first().copied();
    let nfa = compiler.build_many(&patterns).map_err(|error| {
        if error.size_limit().is_some() {
            GrammarError::NfaBudgetExceeded {
                matcher: first_matcher,
                limit: MAX_NFA_BYTES,
            }
        } else {
            GrammarError::RegexCompile {
                matcher: first_matcher,
                message: format!("{error:?}"),
            }
        }
    })?;
    let nfa_size = nfa.memory_usage();
    if nfa_size > MAX_NFA_BYTES {
        return Err(GrammarError::NfaBudgetExceeded {
            matcher: first_matcher,
            limit: MAX_NFA_BYTES,
        });
    }
    let dfa =
        dfa_builder
            .build_from_nfa(nfa)
            .map_err(|_| GrammarError::DfaCacheBudgetExceeded {
                required: MAX_DFA_CACHE_BYTES.saturating_add(1),
                limit: MAX_DFA_CACHE_BYTES,
            })?;
    let cache_capacity = dfa.get_config().get_cache_capacity();
    if cache_capacity > MAX_DFA_CACHE_BYTES {
        return Err(GrammarError::DfaCacheBudgetExceeded {
            required: cache_capacity,
            limit: MAX_DFA_CACHE_BYTES,
        });
    }
    Ok((
        ModeDfa {
            dfa,
            matcher_indices,
        },
        nfa_size,
    ))
}

impl super::model::SyntaxProvider for GrammarEngine {
    /// Returns the registered language identifier.
    fn language_id(&self) -> &str {
        self.language_id()
    }

    /// Tokenizes source into semantic spans without converting roles to style identifiers.
    fn tokenize(&self, source: &str) -> Result<Vec<SemanticToken>, GrammarError> {
        self.tokenize_report(source).map(|report| report.tokens)
    }
}

/// Detects whether a later mode has matchers and therefore needs one reserved NFA workspace.
fn matcher_indices_by_mode_has_remaining(
    matchers: &[CompiledMatcher],
    current_mode: usize,
    mode_count: usize,
) -> bool {
    matchers.iter().any(|matcher| {
        usize::from(matcher.mode) > current_mode && usize::from(matcher.mode) < mode_count
    })
}
