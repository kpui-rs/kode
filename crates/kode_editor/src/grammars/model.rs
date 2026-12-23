// @author kongweiguang

//! Bounded grammar definitions and theme-independent syntax roles.

use std::mem::size_of;

/// Hard limits shared by grammar validation and workspace accounting.
pub const MAX_DEFINITION_BYTES: usize = 256 * 1024;
pub const MAX_GRAMMAR_MODES: usize = 64;
pub const MAX_GRAMMAR_MATCHERS: usize = 64;
pub const MAX_PATTERN_BYTES: usize = 8 * 1024;
pub const MAX_REGEX_NESTING: usize = 64;
pub const MAX_MODE_STACK_DEPTH: usize = 32;
pub const MAX_NFA_BYTES: usize = 64 * 1024;
pub const MAX_DFA_CACHE_BYTES: usize = 64 * 1024;
pub const MAX_WORKSPACE_GRAMMAR_CACHE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CONCURRENT_COMPILATIONS: usize = 2;

/// Theme-independent meaning of a syntax token.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticRole {
    /// Source text without a more specific semantic classification.
    Plain,
    /// Language keyword.
    Keyword,
    /// Type name or type declaration.
    Type,
    /// Function name or function declaration.
    Function,
    /// Variable name.
    Variable,
    /// String literal.
    String,
    /// Numeric literal.
    Number,
    /// Comment text.
    Comment,
    /// Operator or punctuation with semantic meaning.
    Operator,
    /// Markup tag.
    Tag,
    /// Markup attribute.
    Attribute,
    /// Markdown fenced code.
    MarkdownCode,
    /// Built-in symbol.
    Builtin,
    /// Constant name or value.
    Constant,
    /// Object property or field.
    Property,
    /// Macro name.
    Macro,
    /// Namespace or module name.
    Namespace,
    /// Label or build target.
    Label,
    /// Error token.
    Error,
}

impl SemanticRole {
    /// Maps only legacy syntax categories, leaving theme palette selection to callers.
    #[must_use]
    pub const fn legacy_category(self) -> Option<u16> {
        match self {
            Self::Keyword => Some(crate::TOKEN_KEYWORD),
            Self::String => Some(crate::TOKEN_STRING),
            Self::Comment => Some(crate::TOKEN_COMMENT),
            Self::Number => Some(crate::TOKEN_NUMBER),
            Self::Type => Some(crate::TOKEN_TYPE),
            Self::Tag => Some(crate::TOKEN_TAG),
            Self::MarkdownCode => Some(crate::TOKEN_MARKDOWN_CODE),
            _ => None,
        }
    }

    /// Reports whether structural scans must ignore this token's byte range.
    #[must_use]
    pub const fn hides_structure(self) -> bool {
        matches!(self, Self::String | Self::Comment | Self::MarkdownCode)
    }
}

/// One byte-accurate semantic token in UTF-8 source text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticToken {
    range: std::ops::Range<u64>,
    role: SemanticRole,
}

impl SemanticToken {
    /// Creates a token with a non-empty half-open byte range.
    #[must_use]
    pub fn new(range: std::ops::Range<u64>, role: SemanticRole) -> Option<Self> {
        (range.start < range.end).then_some(Self { range, role })
    }

    /// Returns the half-open UTF-8 byte range occupied by this token.
    #[must_use]
    pub fn range(&self) -> std::ops::Range<u64> {
        self.range.clone()
    }

    /// Returns the semantic token role independently from any theme palette.
    #[must_use]
    pub const fn role(&self) -> SemanticRole {
        self.role
    }
}

/// Input matcher behavior after a successful match.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ModeAction {
    /// Keep the current mode stack unchanged.
    #[default]
    Stay,
    /// Push a named mode onto the bounded mode stack.
    Push(String),
    /// Pop one mode when the stack has a parent mode.
    Pop,
    /// Replace the current mode with a named mode.
    Set(String),
}

/// One named grammar mode selected by matchers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrammarMode {
    name: String,
}

impl GrammarMode {
    /// Creates a mode with a stable definition-local name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }

    /// Returns this mode's definition-local name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// One regex matcher and the semantic role attached to its match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatcherDefinition {
    name: String,
    pattern: String,
    mode: String,
    role: SemanticRole,
    action: ModeAction,
}

impl MatcherDefinition {
    /// Creates a matcher in the default mode.
    #[must_use]
    pub fn new(name: impl Into<String>, pattern: impl Into<String>, role: SemanticRole) -> Self {
        Self {
            name: name.into(),
            pattern: pattern.into(),
            mode: "default".to_owned(),
            role,
            action: ModeAction::Stay,
        }
    }

    /// Selects the mode in which this matcher is active.
    #[must_use]
    pub fn in_mode(mut self, mode: impl Into<String>) -> Self {
        self.mode = mode.into();
        self
    }

    /// Selects a mode-stack action performed after this matcher consumes input.
    #[must_use]
    pub fn with_action(mut self, action: ModeAction) -> Self {
        self.action = action;
        self
    }

    /// Returns this matcher's stable definition-local name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the regex pattern text.
    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// Returns the active mode name.
    #[must_use]
    pub fn mode(&self) -> &str {
        &self.mode
    }

    /// Returns the semantic role attached to the match.
    #[must_use]
    pub const fn role(&self) -> SemanticRole {
        self.role
    }

    /// Returns this matcher's mode-stack action.
    pub(crate) const fn action(&self) -> &ModeAction {
        &self.action
    }
}

/// Self-built, versionable input used to compile one language grammar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageDefinition {
    language_id: String,
    modes: Vec<GrammarMode>,
    matchers: Vec<MatcherDefinition>,
}

impl LanguageDefinition {
    /// Creates a definition with its required default mode.
    #[must_use]
    pub fn new(language_id: impl Into<String>) -> Self {
        Self {
            language_id: language_id.into(),
            modes: vec![GrammarMode::new("default")],
            matchers: Vec::new(),
        }
    }

    /// Adds a named mode; compilation rejects duplicate names and more than 64 modes.
    #[must_use]
    pub fn with_mode(mut self, mode: GrammarMode) -> Self {
        self.modes.push(mode);
        self
    }

    /// Adds a matcher; compilation validates its mode and every resource budget.
    #[must_use]
    pub fn with_matcher(mut self, matcher: MatcherDefinition) -> Self {
        self.matchers.push(matcher);
        self
    }

    /// Adds one matcher in place while assembling an internal built-in grammar.
    pub(crate) fn push_matcher(&mut self, matcher: MatcherDefinition) {
        self.matchers.push(matcher);
    }

    /// Returns the stable language identifier used as the registry key.
    #[must_use]
    pub fn language_id(&self) -> &str {
        &self.language_id
    }

    /// Returns the input's accounted heap size, including owned capacities and descriptors.
    #[must_use]
    pub fn input_bytes(&self) -> usize {
        let mode_bytes = self
            .modes
            .capacity()
            .saturating_mul(size_of::<GrammarMode>());
        let matcher_bytes = self
            .matchers
            .capacity()
            .saturating_mul(size_of::<MatcherDefinition>());
        let mode_name_bytes = self.modes.iter().fold(0_usize, |total, mode| {
            total.saturating_add(mode.name.capacity())
        });
        let matcher_string_bytes = self.matchers.iter().fold(0_usize, |total, matcher| {
            let action_bytes = match &matcher.action {
                ModeAction::Push(name) | ModeAction::Set(name) => name.capacity(),
                ModeAction::Stay | ModeAction::Pop => 0,
            };
            total
                .saturating_add(matcher.name.capacity())
                .saturating_add(matcher.pattern.capacity())
                .saturating_add(matcher.mode.capacity())
                .saturating_add(action_bytes)
        });
        self.language_id
            .capacity()
            .saturating_add(mode_bytes)
            .saturating_add(matcher_bytes)
            .saturating_add(mode_name_bytes)
            .saturating_add(matcher_string_bytes)
            .saturating_add(size_of::<Self>())
    }

    /// Returns the configured modes in declaration order.
    #[must_use]
    pub fn modes(&self) -> &[GrammarMode] {
        &self.modes
    }

    /// Returns matchers in deterministic priority order.
    #[must_use]
    pub fn matchers(&self) -> &[MatcherDefinition] {
        &self.matchers
    }
}

/// Structured grammar validation, compilation, runtime, and publication failure.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrammarError {
    /// Language definition input exceeded its byte budget.
    DefinitionTooLarge { actual: usize, limit: usize },
    /// A grammar has more modes than allowed.
    TooManyModes { actual: usize, limit: usize },
    /// A grammar has more matchers than allowed.
    TooManyMatchers { actual: usize, limit: usize },
    /// One regex exceeded the pattern byte budget.
    PatternTooLong {
        matcher: usize,
        actual: usize,
        limit: usize,
    },
    /// One regex exceeded the syntax nesting limit.
    RegexNestingTooDeep {
        matcher: usize,
        actual: usize,
        limit: usize,
    },
    /// A definition name is empty or duplicated.
    InvalidName { field: &'static str },
    /// A matcher or mode action refers to a missing mode.
    UnknownMode { matcher: usize, mode: String },
    /// The Thompson compiler hit the bounded NFA allocation limit.
    NfaBudgetExceeded {
        matcher: Option<usize>,
        limit: usize,
    },
    /// A hybrid DFA could not fit inside its bounded transition cache.
    DfaCacheBudgetExceeded { required: usize, limit: usize },
    /// The workspace-wide compiled grammar cache cannot admit a candidate.
    WorkspaceBudgetExceeded {
        used: usize,
        requested: usize,
        limit: usize,
    },
    /// Too many grammar compiles are active at the same time.
    CompilationConcurrencyLimit { active: usize, limit: usize },
    /// Regex syntax or hybrid DFA construction failed.
    RegexCompile {
        matcher: Option<usize>,
        message: String,
    },
    /// A hybrid DFA search failed before a match result was known.
    SearchFailure { matcher: usize, message: String },
    /// The requested grammar state belongs to a different grammar generation.
    StaleState {
        state_generation: u64,
        grammar_generation: u64,
    },
    /// A mode stack would exceed its configured maximum depth.
    ModeStackLimitExceeded { limit: usize },
    /// The scanner observed an invalid or inconsistent grammar state.
    InvalidState,
    /// A shared compile or DFA cache lock was poisoned by a prior panic.
    LockPoisoned,
    /// Grammar generation could not be incremented.
    GenerationExhausted,
    /// A source offset did not fit the public 64-bit syntax coordinate.
    OffsetOverflow,
}

impl std::fmt::Display for GrammarError {
    /// Formats a structured grammar failure for diagnostics without hiding its variant.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for GrammarError {}

/// Stateful mode stack used by complete-source providers and multi-fragment clients.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrammarState {
    pub(crate) generation: u64,
    pub(crate) stack: Vec<u8>,
}

impl GrammarState {
    /// Returns the mode-stack depth for budget checks and diagnostics.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Returns the grammar generation that created this state.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

/// Bounded scanner output including explicit zero-width progress accounting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenizeReport {
    /// Semantic spans produced in source order.
    pub tokens: Vec<SemanticToken>,
    /// Number of zero-width regex matches skipped by scalar advancement.
    pub zero_width_matches: usize,
    /// Number of UTF-8 scalars advanced when no consuming matcher was found.
    pub scalar_advances: usize,
}

/// Common provider contract for Markdown preview, LSP overlays, and editor adapters.
pub trait SyntaxProvider: std::fmt::Debug + Send + Sync {
    /// Returns the stable language identifier associated with this provider.
    fn language_id(&self) -> &str;

    /// Tokenizes UTF-8 source into semantic-role ranges independent of theme palettes.
    fn tokenize(&self, source: &str) -> Result<Vec<SemanticToken>, GrammarError>;
}

/// Adapter that exposes an existing incremental backend through semantic token roles.
pub struct SyntaxProviderAdapter<'a> {
    backend: &'a dyn crate::SyntaxBackend,
}

impl<'a> SyntaxProviderAdapter<'a> {
    /// Wraps an existing line-oriented backend without changing its lexer contract.
    #[must_use]
    pub const fn new(backend: &'a dyn crate::SyntaxBackend) -> Self {
        Self { backend }
    }
}

impl std::fmt::Debug for SyntaxProviderAdapter<'_> {
    /// Keeps the adapter's debug output focused on its provider role.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SyntaxProviderAdapter")
            .field("language_id", &self.backend.language_id())
            .finish()
    }
}

impl SyntaxProvider for SyntaxProviderAdapter<'_> {
    /// Returns the wrapped backend's stable language identifier.
    fn language_id(&self) -> &str {
        self.backend.language_id()
    }

    /// Converts line-relative legacy categories into semantic roles and absolute byte ranges.
    fn tokenize(&self, source: &str) -> Result<Vec<SemanticToken>, GrammarError> {
        let mut tokens = Vec::new();
        let mut line_base = 0_u64;
        let mut state = crate::LexerState::INITIAL;
        for line in source.split_inclusive('\n') {
            let body = line.strip_suffix('\n').unwrap_or(line);
            let mut spans = Vec::new();
            state = self.backend.tokenize_line(body, state, &mut spans);
            for span in spans {
                let start = line_base
                    .checked_add(u64::from(span.start_byte))
                    .ok_or(GrammarError::OffsetOverflow)?;
                let end = line_base
                    .checked_add(u64::from(span.end_byte))
                    .ok_or(GrammarError::OffsetOverflow)?;
                let role = match span.token_kind {
                    crate::TOKEN_KEYWORD => SemanticRole::Keyword,
                    crate::TOKEN_STRING => SemanticRole::String,
                    crate::TOKEN_COMMENT => SemanticRole::Comment,
                    crate::TOKEN_NUMBER => SemanticRole::Number,
                    crate::TOKEN_TYPE => SemanticRole::Type,
                    crate::TOKEN_TAG => SemanticRole::Tag,
                    crate::TOKEN_MARKDOWN_CODE => SemanticRole::MarkdownCode,
                    _ => SemanticRole::Plain,
                };
                if let Some(token) = SemanticToken::new(start..end, role) {
                    tokens.push(token);
                }
            }
            line_base = line_base
                .checked_add(u64::try_from(line.len()).map_err(|_| GrammarError::OffsetOverflow)?)
                .ok_or(GrammarError::OffsetOverflow)?;
        }
        if source.is_empty() {
            return Ok(tokens);
        }
        Ok(tokens)
    }
}
