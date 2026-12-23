// @author kongweiguang

//! Definition validation and checked lexical state transitions.

use super::model::{
    GrammarError, LanguageDefinition, MAX_DEFINITION_BYTES, MAX_GRAMMAR_MATCHERS,
    MAX_GRAMMAR_MODES, MAX_MODE_STACK_DEPTH, MAX_PATTERN_BYTES, MAX_REGEX_NESTING, ModeAction,
    SemanticRole,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompiledAction {
    Stay,
    Push(u8),
    Pop,
    Set(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CompiledMatcher {
    pub(super) mode: u8,
    pub(super) role: SemanticRole,
    pub(super) action: CompiledAction,
}

/// Validates input size, names, mode references, matcher count, and regex complexity before compilation.
pub(super) fn validate_definition(definition: &LanguageDefinition) -> Result<(), GrammarError> {
    let input_bytes = definition.input_bytes();
    if input_bytes > MAX_DEFINITION_BYTES {
        return Err(GrammarError::DefinitionTooLarge {
            actual: input_bytes,
            limit: MAX_DEFINITION_BYTES,
        });
    }
    if definition.modes().len() > MAX_GRAMMAR_MODES {
        return Err(GrammarError::TooManyModes {
            actual: definition.modes().len(),
            limit: MAX_GRAMMAR_MODES,
        });
    }
    if definition.matchers().len() > MAX_GRAMMAR_MATCHERS {
        return Err(GrammarError::TooManyMatchers {
            actual: definition.matchers().len(),
            limit: MAX_GRAMMAR_MATCHERS,
        });
    }
    if definition.language_id().trim().is_empty() {
        return Err(GrammarError::InvalidName {
            field: "language_id",
        });
    }
    let mut mode_names = std::collections::HashSet::new();
    for mode in definition.modes() {
        if mode.name().trim().is_empty() || !mode_names.insert(mode.name()) {
            return Err(GrammarError::InvalidName { field: "mode" });
        }
    }
    let mut matcher_names = std::collections::HashSet::new();
    for (index, matcher) in definition.matchers().iter().enumerate() {
        if matcher.name().trim().is_empty() || !matcher_names.insert(matcher.name()) {
            return Err(GrammarError::InvalidName { field: "matcher" });
        }
        if matcher.pattern().len() > MAX_PATTERN_BYTES {
            return Err(GrammarError::PatternTooLong {
                matcher: index,
                actual: matcher.pattern().len(),
                limit: MAX_PATTERN_BYTES,
            });
        }
        let depth = regex_nesting_depth(matcher.pattern());
        if depth > MAX_REGEX_NESTING {
            return Err(GrammarError::RegexNestingTooDeep {
                matcher: index,
                actual: depth,
                limit: MAX_REGEX_NESTING,
            });
        }
        if !mode_names.contains(matcher.mode()) {
            return Err(GrammarError::UnknownMode {
                matcher: index,
                mode: matcher.mode().to_owned(),
            });
        }
        for target in action_targets(matcher.action()) {
            if !mode_names.contains(target) {
                return Err(GrammarError::UnknownMode {
                    matcher: index,
                    mode: target.to_owned(),
                });
            }
        }
    }
    Ok(())
}

/// Resolves validated mode names to compact mode identifiers for runtime matching.
pub(super) fn compile_matchers(
    definition: &LanguageDefinition,
) -> Result<Vec<CompiledMatcher>, GrammarError> {
    let mode_ids = definition
        .modes()
        .iter()
        .enumerate()
        .map(|(index, mode)| (mode.name(), index as u8))
        .collect::<std::collections::HashMap<_, _>>();
    definition
        .matchers()
        .iter()
        .enumerate()
        .map(|(index, matcher)| {
            let mode = *mode_ids
                .get(matcher.mode())
                .ok_or_else(|| GrammarError::UnknownMode {
                    matcher: index,
                    mode: matcher.mode().to_owned(),
                })?;
            let action = match matcher.action() {
                ModeAction::Stay => CompiledAction::Stay,
                ModeAction::Pop => CompiledAction::Pop,
                ModeAction::Push(name) => {
                    CompiledAction::Push(*mode_ids.get(name.as_str()).ok_or_else(|| {
                        GrammarError::UnknownMode {
                            matcher: index,
                            mode: name.clone(),
                        }
                    })?)
                }
                ModeAction::Set(name) => {
                    CompiledAction::Set(*mode_ids.get(name.as_str()).ok_or_else(|| {
                        GrammarError::UnknownMode {
                            matcher: index,
                            mode: name.clone(),
                        }
                    })?)
                }
            };
            Ok(CompiledMatcher {
                mode,
                role: matcher.role(),
                action,
            })
        })
        .collect()
}

/// Applies a validated mode action without allowing the stack to exceed 32 entries.
pub(super) fn apply_action(
    action: CompiledAction,
    stack: &mut Vec<u8>,
) -> Result<(), GrammarError> {
    match action {
        CompiledAction::Stay => {}
        CompiledAction::Push(mode) => {
            if stack.len() >= MAX_MODE_STACK_DEPTH {
                return Err(GrammarError::ModeStackLimitExceeded {
                    limit: MAX_MODE_STACK_DEPTH,
                });
            }
            stack.push(mode);
        }
        CompiledAction::Pop => {
            if stack.len() > 1 {
                stack.pop();
            }
        }
        CompiledAction::Set(mode) => {
            let top = stack.last_mut().ok_or(GrammarError::InvalidState)?;
            *top = mode;
        }
    }
    Ok(())
}

/// Advances by one valid UTF-8 scalar and fails if a non-progressing cursor is observed.
pub(super) fn advance_scalar(
    source: &str,
    cursor: usize,
    scalar_advances: &mut usize,
) -> Result<usize, GrammarError> {
    let width = source
        .get(cursor..)
        .and_then(|tail| tail.chars().next())
        .map(char::len_utf8)
        .ok_or(GrammarError::InvalidState)?;
    let next = cursor
        .checked_add(width)
        .ok_or(GrammarError::OffsetOverflow)?;
    *scalar_advances = scalar_advances.saturating_add(1);
    if next <= cursor {
        return Err(GrammarError::InvalidState);
    }
    Ok(next)
}

/// Counts regex group nesting while ignoring escaped parentheses and character classes.
fn regex_nesting_depth(pattern: &str) -> usize {
    let mut depth = 0_usize;
    let mut maximum = 0_usize;
    let mut escaped = false;
    let mut in_class = false;
    for character in pattern.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if character == '[' && !in_class {
            in_class = true;
            continue;
        }
        if character == ']' && in_class {
            in_class = false;
            continue;
        }
        if in_class {
            continue;
        }
        match character {
            '(' => {
                depth = depth.saturating_add(1);
                maximum = maximum.max(depth);
            }
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    maximum
}

/// Returns mode names referenced by an action for early structured validation.
fn action_targets(action: &ModeAction) -> Vec<&str> {
    match action {
        ModeAction::Push(name) | ModeAction::Set(name) => vec![name],
        ModeAction::Stay | ModeAction::Pop => Vec::new(),
    }
}
