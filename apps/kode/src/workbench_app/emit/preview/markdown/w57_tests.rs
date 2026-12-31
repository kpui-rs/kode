// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 57 Track 3 regression tests: Markdown inline source WCAG AA colors,
//! visible `1px` strikethrough hairline emission, and named UIA labels on Preview links.

use std::num::NonZeroU32;
use std::path::Path;

use kode_preview::{RichMarkdownBlock, parse_inline};
use kpui::kit::contrast_ratio;
use kpui::prelude::{HeadlessHost, LocalNodeKey, NodeKey, Px, SemanticRole, Size, WindowId};

use super::inline_emit::{collect_strike_segments, link_a11y_label};
use crate::theme::KodeThemeId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::preview::PreviewSnapshot;
use crate::workbench_app::tabs_state::PreviewMode;
use crate::workbench_app::theme::theme_colors_for_preset;

fn init_split_session(
    dir: &Path,
    name: &str,
    content: &str,
) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    std::fs::write(dir.join(name), content).unwrap_or_else(|e| panic!("write failed: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let window = WindowId::new(1, NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        dir,
        window,
    )
    .unwrap_or_else(|e| panic!("session init failed: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .try_borrow_mut()
        .unwrap_or_else(|e| panic!("{e}"))
        .intern(name);
    session
        .dispatch_message(WorkbenchMsg::OpenFile(file_id))
        .unwrap_or_else(|e| panic!("OpenFile failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::PreviewModeSet(PreviewMode::Split))
        .unwrap_or_else(|e| panic!("Split failed: {e}"));
    let _ = session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    session
}

fn active_doc(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
) -> std::sync::Arc<kode_preview::RichMarkdownDoc> {
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let c = st.0.controller.borrow();
    let params = crate::workbench_app::region_frame::region_frame_params(
        &c,
        &st.0.shell,
        Size::new(Px(1280.0), Px(820.0)),
        crate::workbench_app::shell_state::SideDockVisibility {
            left: st.0.shell.left.open,
            right: st.0.shell.right.open,
        },
        &st.0.lsp_bridge,
    );
    match c.build_editor_area_view(&params).preview_snapshot {
        Some(PreviewSnapshot::Markdown { doc, .. }) => doc,
        other => panic!("expected markdown snapshot, got {other:?}"),
    }
}

#[test]
fn strikethrough_emits_clipped_one_px_hairline_quad_in_preview() {
    let inline = parse_inline("Before ~~old text~~ and `~~code~~` after");
    let segs = collect_strike_segments(&inline);
    assert_eq!(segs.len(), 1);
    assert_eq!(&inline.text[segs[0].0..segs[0].1], "old text");

    let dir = std::env::temp_dir().join(format!("kode_w57_md_strike_{}", std::process::id()));
    let md = "# Heading\n\nBefore ~~strike~~ after.\n";
    let session = init_split_session(&dir, "strike.md", md);
    let doc = active_doc(&session);
    let para_idx = doc
        .blocks
        .iter()
        .position(|b| matches!(b, RichMarkdownBlock::Paragraph { text, .. } if text.contains("strike")))
        .unwrap_or_else(|| panic!("expected strikethrough paragraph"));

    let hairline_key = NodeKey::from_str("kode/preview/surface")
        .child(2)
        .child(2)
        .child(1)
        .child(10 + para_idx as u64)
        .child(1)
        .child(100);
    let ov = session
        .runtime
        .kernel()
        .committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(hairline_key))
        .unwrap_or_else(|| panic!("expected LocalOffset hairline rule on strikethrough span"));
    assert!(ov.has_local_offset(), "strikethrough rule must use LocalOffset");
    assert!(!ov.is_overlay(), "strikethrough rule must clip inside preview viewport");
    assert!((ov.height_px() - 1.0).abs() < f32::EPSILON, "expected 1px hairline height");
    assert!(ov.width_px() > 4.0, "expected positive hairline width, got {}", ov.width_px());
    assert!(ov.offset_y_px() > 0.0, "expected midpoint vertical offset, got {}", ov.offset_y_px());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_links_expose_named_uia_labels_for_single_and_multi_link_lines() {
    let single = parse_inline("[Go Section 2](#section-2)");
    assert_eq!(link_a11y_label(&single, 0, &single.links[0]), "Go Section 2 (#section-2)");

    let dir = std::env::temp_dir().join(format!("kode_w57_md_link_a11y_{}", std::process::id()));
    let md = concat!(
        "# Top\n\n",
        "[Go Section 2](#section-2)\n\n",
        "Links: [Open Notes](notes.md) and [Docs](https://example.com/docs)\n\n",
        "## Section 2\n\nTarget.\n",
    );
    let session = init_split_session(&dir, "guide.md", md);
    let doc = active_doc(&session);
    let single_idx = doc
        .blocks
        .iter()
        .position(|b| matches!(b, RichMarkdownBlock::Paragraph { inline, .. } if inline.links.len() == 1))
        .unwrap_or_else(|| panic!("expected single-link paragraph"));
    let multi_idx = doc
        .blocks
        .iter()
        .position(|b| matches!(b, RichMarkdownBlock::Paragraph { inline, .. } if inline.links.len() == 2))
        .unwrap_or_else(|| panic!("expected multi-link paragraph"));

    let kernel = session.runtime.kernel();
    let slots = kernel
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or_default();
    let content_key = NodeKey::from_str("kode/preview/surface").child(2).child(2).child(1);
    let single_key = content_key.child(10 + single_idx as u64);
    let chip_notes_key = content_key.child(10 + multi_idx as u64).child(2).child(1);
    let chip_docs_key = content_key.child(10 + multi_idx as u64).child(2).child(2);

    let find_a11y = |target: NodeKey| {
        let pos = slots
            .iter()
            .position(|s| s.key == target)
            .unwrap_or_else(|| panic!("missing slot for {target:?}"));
        kernel
            .committed_a11y(session.scopes.editor, pos as u32)
            .map(|(role, name)| (role, name.to_owned()))
    };

    let (single_role, single_name) = find_a11y(single_key)
        .unwrap_or_else(|| panic!("single link missing a11y metadata"));
    assert_eq!(single_role, SemanticRole::Button);
    assert!(
        single_name.contains("Go Section 2") && single_name.contains("#section-2"),
        "unexpected single-link a11y label: {single_name}"
    );

    let (notes_role, notes_name) = find_a11y(chip_notes_key)
        .unwrap_or_else(|| panic!("notes chip missing a11y metadata"));
    assert_eq!(notes_role, SemanticRole::Button);
    assert!(
        notes_name.contains("Open Notes") && notes_name.contains("notes.md"),
        "unexpected notes chip a11y label: {notes_name}"
    );

    let (docs_role, docs_name) = find_a11y(chip_docs_key)
        .unwrap_or_else(|| panic!("docs chip missing a11y metadata"));
    assert_eq!(docs_role, SemanticRole::Button);
    assert!(
        docs_name.contains("Docs") && docs_name.contains("https://example.com/docs"),
        "unexpected docs chip a11y label: {docs_name}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn markdown_inline_syntax_roles_have_distinct_wcag_aa_colors_in_all_themes() {
    let mut failures = Vec::new();
    for id in KodeThemeId::ALL {
        let name = id.variant_name();
        let c = theme_colors_for_preset(id);
        let roles = [
            ("heading", c.syn_fn),
            ("bold", c.syn_keyword),
            ("italic_or_strike", c.syn_comment),
            ("inline_code", c.syn_string),
            ("link", c.accent),
            ("quote", c.syn_type),
            ("list_marker", c.syn_num),
        ];
        for (role, fg) in roles {
            let ratio = contrast_ratio(fg, c.card);
            if ratio < 4.5 {
                failures.push(format!("{name}: {role} contrast {ratio:.2}:1 < 4.5:1"));
            }
            if fg == c.text_body {
                failures.push(format!("{name}: {role} matches plain body foreground"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Markdown inline WCAG/color failures:\n{}",
        failures.join("\n")
    );
}
