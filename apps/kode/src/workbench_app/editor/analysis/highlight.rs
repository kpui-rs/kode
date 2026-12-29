// @author kongweiguang
#![deny(unsafe_code)]

//! UI-side query bridge feeding cached highlight chunks without touching Tree-sitter.

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;

use super::super::EditorComposition;
use crate::workbench_app::model::SyntaxSpanView;
use crate::workbench_app::syntax::LineWindow;
use crate::workbench_app::syntax::highlight::{MAX_SYNTAX_DOCUMENT_BYTES, SyntaxHighlightJob};

impl EditorComposition {
    /// Returns cached full-line spans for the visible window and queues missing ranges.
    pub(crate) fn syntax_spans_for_window(
        &self,
        document_id: DocumentId,
        buffer: &TextBuffer,
        path: &str,
        window: LineWindow,
    ) -> Option<Vec<Option<Vec<SyntaxSpanView>>>> {
        if window.max_lines == 0 {
            return None;
        }
        let total_lines = buffer.line_count();
        let end_line = window
            .start_line
            .saturating_add(window.max_lines)
            .min(total_lines);
        if end_line <= window.start_line {
            return None;
        }
        let revision = buffer.revision().raw();
        if buffer.len() > MAX_SYNTAX_DOCUMENT_BYTES {
            self.highlight_cache
                .borrow_mut()
                .note_fallback(document_id, revision);
            return None;
        }
        let request = {
            let mut cache = self.highlight_cache.borrow_mut();
            cache.ensure_document(document_id, revision);
            cache.prepare_request(
                document_id,
                revision,
                total_lines,
                window.start_line,
                end_line,
            )
        };
        if let Some(spec) = request {
            let language_override = self.language_overrides.get(&document_id).copied();
            self.worker.submit_syntax(SyntaxHighlightJob {
                document_id,
                revision,
                path: path.to_owned(),
                language_override,
                snapshot: buffer.piece_tree_snapshot(),
                base_revision: spec.base_revision,
                deltas: spec.deltas,
                ranges: spec.ranges,
            });
        }
        let spans = self.highlight_cache.borrow_mut().line_spans(
            document_id,
            revision,
            window.start_line,
            end_line,
        );
        Some(spans)
    }
}
