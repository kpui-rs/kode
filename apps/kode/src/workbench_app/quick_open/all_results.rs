// @author kongweiguang
#![deny(unsafe_code)]

//! Unified Search Everywhere (`QuickOpenMode::All`) aggregator ranking files, symbols, and commands.

use super::commands_catalog::build_command_items;
use super::fuzzy_text::fuzzy_match_text;
use super::{MAX_QUERY_RESULTS, QuickOpenItem, QuickOpenItemKind, QuickOpenState, filter_symbols};

/// Per-domain cap inside aggregated `All` mode so one category cannot drown out the others.
const ALL_MODE_PER_DOMAIN_LIMIT: usize = 24;

impl QuickOpenState {
    /// Builds a unified ranked list merging Files, Symbols, and Commands for Search Everywhere.
    pub(super) fn refresh_all_results(&mut self, inner: &str) {
        let mut ranked: Vec<(i32, usize, QuickOpenItem)> = Vec::new();
        let needle_lower = inner.trim().to_ascii_lowercase();
        let mut seq = 0_usize;

        // 1. Files from the committed WorkspaceFileIndex.
        let file_matches = self.index.search_fuzzy(inner, ALL_MODE_PER_DOMAIN_LIMIT);
        for matched in file_matches {
            let (dir, name) = super::mode::split_relative_dir_and_name(&matched.path);
            let name_offset = matched.path.len().saturating_sub(name.len());
            let match_positions = matched
                .match_positions
                .iter()
                .filter_map(|pos| pos.checked_sub(name_offset))
                .filter(|&rel| name.is_char_boundary(rel))
                .collect();
            let boost = match_priority_score(name, &needle_lower, 10);
            ranked.push((
                boost,
                seq,
                QuickOpenItem {
                    title: name.to_owned(),
                    subtitle: dir.to_owned(),
                    badge: "FILE".to_owned(),
                    icon: crate::icons::KodeIcon::File.source(),
                    match_positions,
                    kind: QuickOpenItemKind::File { path: matched.path },
                },
            ));
            seq += 1;
        }

        // 2. Symbols from the active document (and LSP workspace symbols if populated).
        for m in filter_symbols(&self.active_symbols, inner, ALL_MODE_PER_DOMAIN_LIMIT) {
            let loc = crate::workbench_app::i18n::tr_args(
                "cmd-qo-symbol-loc",
                &[
                    ("line", kode_core::i18n::ArgValue::Int(m.symbol.line as i64)),
                    ("col", kode_core::i18n::ArgValue::Int(m.symbol.col as i64)),
                ],
            );
            let boost = match_priority_score(&m.symbol.name, &needle_lower, 15);
            ranked.push((
                boost,
                seq,
                QuickOpenItem {
                    title: m.symbol.name.clone(),
                    subtitle: loc,
                    badge: format!("SYM · {}", m.symbol.kind.badge()),
                    icon: m.symbol.kind.icon_source(),
                    match_positions: m.match_positions,
                    kind: QuickOpenItemKind::Symbol {
                        kind: m.symbol.kind,
                        line: m.symbol.line,
                        col: m.symbol.col,
                        byte_offset: m.symbol.byte_offset,
                    },
                },
            ));
            seq += 1;
        }

        // 3. Commands from the unified command catalog (preserving shortcut hint in badge).
        push_command_results(self, inner, &needle_lower, &mut ranked, &mut seq);

        if needle_lower.is_empty() {
            // Keep natural grouped order when query is empty (recent files -> symbols -> commands).
            ranked.sort_by_key(|(_, order, _)| *order);
        } else {
            ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        ranked.truncate(MAX_QUERY_RESULTS);
        self.items = ranked.into_iter().map(|(_, _, item)| item).collect();
    }
}

fn push_command_results(
    state: &QuickOpenState,
    inner: &str,
    needle_lower: &str,
    ranked: &mut Vec<(i32, usize, QuickOpenItem)>,
    seq: &mut usize,
) {
    let cmd_items = build_command_items(
        inner,
        ALL_MODE_PER_DOMAIN_LIMIT,
        state.keymap_preset,
        &state.keymap_overrides,
    );
    for mut item in cmd_items {
        let boost = match_priority_score(&item.title, needle_lower, 12);
        item.badge = if item.badge.is_empty() {
            "CMD".to_owned()
        } else {
            format!("CMD · {}", item.badge)
        };
        ranked.push((boost, *seq, item));
        *seq += 1;
    }
    for (score, item) in super::plugin_commands::build_plugin_command_items(
        &state.plugin_commands,
        inner,
        ALL_MODE_PER_DOMAIN_LIMIT,
    ) {
        ranked.push((score + 12, *seq, item));
        *seq += 1;
    }
}

/// Computes a cross-domain ranking score combining prefix/substring quality and fuzzy score.
fn match_priority_score(title: &str, needle_lower: &str, domain_bias: i32) -> i32 {
    if needle_lower.is_empty() {
        return domain_bias;
    }
    let title_lower = title.to_ascii_lowercase();
    let exact = if title_lower == needle_lower {
        200
    } else if title_lower.starts_with(needle_lower) {
        120
    } else if title_lower.contains(needle_lower) {
        70
    } else {
        0
    };
    let fuzzy = fuzzy_match_text(title, needle_lower).map_or(0, |(score, _)| score);
    exact + fuzzy + domain_bias
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kode_core::WorkspaceFileIndex;

    use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode, QuickOpenState};

    #[test]
    fn search_everywhere_all_merges_files_symbols_and_commands() {
        let mut state = QuickOpenState::new();
        state.set_workspace_gen(1);
        state.apply_index_snapshot(Arc::new(WorkspaceFileIndex::from_paths(
            vec!["src/format_helper.rs".to_owned(), "src/main.rs".to_owned()],
            1,
        )));
        state.set_active_document_context(
            "src/format_helper.rs",
            "pub fn format_entry() {}\n",
            1,
        );
        state.open_with_mode(QuickOpenMode::All);
        state.push_text("format");
        assert_eq!(state.mode(), QuickOpenMode::All);

        let has_file = state
            .items
            .iter()
            .any(|i| matches!(i.kind, QuickOpenItemKind::File { .. }) && i.title.contains("format"));
        let has_symbol = state.items.iter().any(|i| {
            matches!(i.kind, QuickOpenItemKind::Symbol { .. }) && i.title == "format_entry"
        });
        let has_cmd = state.items.iter().any(|i| {
            matches!(i.kind, QuickOpenItemKind::Command { .. })
                && i.title.to_ascii_lowercase().contains("format")
        });
        assert!(has_file, "expected matching file in All mode: {:?}", state.items);
        assert!(has_symbol, "expected matching symbol in All mode: {:?}", state.items);
        assert!(has_cmd, "expected matching command in All mode: {:?}", state.items);
    }
}
