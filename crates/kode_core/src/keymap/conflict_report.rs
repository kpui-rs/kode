// @author kongweiguang
#![deny(unsafe_code)]

//! Live keymap conflict reporting and 1-click preset switching (`IntelliJ` / `VS Code` / `Eclipse`).

use crate::commands::when_may_overlap;

use super::{KeyBinding, KeymapConflict, KeymapPresetId, preset_bindings};

/// Scans `bindings` and returns all pairwise collisions whose `when` predicates may overlap.
#[must_use]
pub fn detect_keymap_conflicts(bindings: &[KeyBinding]) -> Vec<KeymapConflict> {
    let mut conflicts = Vec::new();
    for (i, a) in bindings.iter().enumerate() {
        if a.negated {
            continue;
        }
        for b in &bindings[i + 1..] {
            if b.negated || a.chord != b.chord || a.action == b.action {
                continue;
            }
            if when_may_overlap(a.when.as_ref(), b.when.as_ref()) {
                conflicts.push(KeymapConflict {
                    chord: format!("{:?}", a.chord),
                    action_a: a.action.clone(),
                    action_b: b.action.clone(),
                    when_a: a.when.as_ref().map(|w| format!("{w:?}")),
                    when_b: b.when.as_ref().map(|w| format!("{w:?}")),
                });
            }
        }
    }
    conflicts
}

/// Returns the binding table and any detected conflicts for a built-in keymap preset.
#[must_use]
pub fn switch_keymap_preset(preset: KeymapPresetId) -> (Vec<KeyBinding>, Vec<KeymapConflict>) {
    let bindings = preset_bindings(preset);
    let conflicts = detect_keymap_conflicts(&bindings);
    (bindings, conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::WhenExpr;
    use crate::keymap::{BindingSource, parse_chord};

    #[test]
    fn all_builtin_presets_have_zero_hard_conflicts() {
        for preset in [
            KeymapPresetId::IntelliJIdea,
            KeymapPresetId::VsCode,
            KeymapPresetId::Eclipse,
        ] {
            let (bindings, conflicts) = switch_keymap_preset(preset);
            assert!(!bindings.is_empty());
            assert!(
                conflicts.is_empty(),
                "preset {preset:?} has unexpected conflicts: {conflicts:?}"
            );
        }
    }

    #[test]
    fn detects_overlapping_conflict_and_allows_disjoint_when_clauses() {
        let chord = parse_chord("Ctrl+D").unwrap_or_else(|| panic!("valid chord"));
        let overlapping = vec![
            KeyBinding {
                chord: chord.clone(),
                action: "editor.duplicateLine".to_owned(),
                when: WhenExpr::parse("editorTextFocus").ok(),
                source: BindingSource::User,
                negated: false,
            },
            KeyBinding {
                chord: chord.clone(),
                action: "editor.selectNextOccurrence".to_owned(),
                when: WhenExpr::parse("editorTextFocus").ok(),
                source: BindingSource::User,
                negated: false,
            },
        ];
        assert_eq!(detect_keymap_conflicts(&overlapping).len(), 1);

        let disjoint = vec![
            KeyBinding {
                chord: chord.clone(),
                action: "git.prevFile".to_owned(),
                when: WhenExpr::parse("inDiffView").ok(),
                source: BindingSource::Preset,
                negated: false,
            },
            KeyBinding {
                chord,
                action: "view.prevTab".to_owned(),
                when: WhenExpr::parse("!inDiffView").ok(),
                source: BindingSource::Preset,
                negated: false,
            },
        ];
        assert!(detect_keymap_conflicts(&disjoint).is_empty());
    }
}
