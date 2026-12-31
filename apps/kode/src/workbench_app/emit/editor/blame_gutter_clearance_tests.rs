// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for blame gutter geometry, hunk collapsing, WCAG age shading,
//! and right-side breathing clearance across 96 DPI and 144 DPI scales.

use super::*;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::font_metrics::{text_width_px, truncate_prefix_with_ellipsis};
use crate::workbench_app::theme::UiTheme;

fn sample_blame(porcelain: &str, now_secs: i64) -> Vec<(u64, BlameLineInfo, i64)> {
    kode_git::parse_blame_porcelain(porcelain)
        .into_iter()
        .enumerate()
        .map(|(i, info)| ((i + 1) as u64, info, now_secs))
        .collect()
}

#[test]
fn iso_date_and_consecutive_hunk_collapsing_work_accurately() {
    assert_eq!(format_iso_date(0), "1970-01-01");
    assert_eq!(format_iso_date(1_709_164_800), "2024-02-29");
    assert_eq!(format_iso_date(1_798_588_800), "2026-12-30");

    let porcelain = concat!(
        "1111111111111111111111111111111111111111 1 1 2\n",
        "author Alice Dev\n",
        "author-time 1798588800\n",
        "summary feat: add blame gutter\n",
        "filename src/lib.rs\n",
        "\tfn a() {}\n",
        "1111111111111111111111111111111111111111 2 2\n",
        "\tfn b() {}\n",
        "2222222222222222222222222222222222222222 3 3 1\n",
        "author Bob\n",
        "author-time 1790000000\n",
        "summary fix: spacing\n",
        "filename src/lib.rs\n",
        "\tfn c() {}\n",
    );
    let lines = sample_blame(porcelain, 1_798_588_800);
    assert!(!is_hunk_continuation(&lines, 1, lines[0].1.oid.as_str()));
    assert!(is_hunk_continuation(&lines, 2, lines[1].1.oid.as_str()));
    assert!(!is_hunk_continuation(&lines, 3, lines[2].1.oid.as_str()));

    let first = format_blame_gutter_label(&lines[0].1, false);
    assert_eq!(first, "2026-12-30  Alice Dev");
    assert!(format_blame_gutter_label(&lines[1].1, true).is_empty());
    assert_eq!(
        format_blame_tooltip(&lines[0].1),
        "1111111 · Alice Dev · 2026-12-30\nfeat: add blame gutter"
    );
    assert!(format_blame_tooltip(&BlameLineInfo::uncommitted()).contains("Not Committed Yet"));
}

#[test]
fn five_step_age_shading_preserves_wcag_aa_in_dark_and_light_themes() {
    let now = 2_000_000_000_i64;
    assert_eq!(age_shade_bucket(now - 3_600, now), 0);
    assert_eq!(age_shade_bucket(now - 3 * 86_400, now), 1);
    assert_eq!(age_shade_bucket(now - 14 * 86_400, now), 2);
    assert_eq!(age_shade_bucket(now - 90 * 86_400, now), 3);
    assert_eq!(age_shade_bucket(now - 365 * 86_400, now), 4);

    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let is_dark = is_dark_surface(colors);
        let mut prev_alpha = u8::MAX;
        for bucket in 0..AGE_SHADE_STEPS {
            let tint = age_shade_color(bucket, is_dark, colors);
            assert!(tint.alpha() <= prev_alpha, "shading alpha must decrease with age");
            prev_alpha = tint.alpha();
            let bg = alpha_blend(tint, colors.card);
            let body_ratio = wcag_contrast_ratio(colors.text_body, bg);
            let muted_ratio = wcag_contrast_ratio(colors.text_muted, bg);
            assert!(
                body_ratio >= 4.5 && muted_ratio >= 4.5,
                "{theme:?} bucket {bucket}: body={body_ratio:.2} muted={muted_ratio:.2} < 4.5"
            );
        }
        let uncomm_bg = alpha_blend(uncommitted_tint_color(is_dark, colors), colors.card);
        assert!(wcag_contrast_ratio(colors.text_body, uncomm_bg) >= 4.5, "{theme:?} uncommitted");
        let hover_bg = blame_hover_color(colors);
        assert!(wcag_contrast_ratio(colors.text_body, hover_bg) >= 4.5, "{theme:?} hover body");
        assert!(wcag_contrast_ratio(colors.text_muted, hover_bg) >= 4.5, "{theme:?} hover muted");
        for (name, fg) in [
            ("body", colors.text_body),
            ("muted", colors.text_muted),
            ("dim", colors.text_dim),
            ("accent", colors.accent),
        ] {
            let ratio = wcag_contrast_ratio(fg, colors.popup);
            assert!(ratio >= 4.5, "{theme:?} popover {name}: {ratio:.2} < 4.5");
        }
    }
    assert_eq!(blame_gutter_cell_size().width.0, 176.0);
}

#[test]
fn blame_gutter_width_guarantees_right_clearance_across_96_and_144_dpi() {
    assert_eq!(BLAME_GUTTER_WIDTH_PX, 176.0);
    assert_eq!(BLAME_RIGHT_PAD_PX, 8.0);
    assert_eq!(BLAME_DIVIDER_WIDTH_PX, 1.0);
    assert_eq!(BLAME_TEXT_WIDTH_PX, 161.0);

    let font_px = tokens::font_scale().sm().0;
    let divider_edge = BLAME_GUTTER_WIDTH_PX - BLAME_DIVIDER_WIDTH_PX;
    let sample = "2026-12-28  Alice Dev";
    for scale in [1.0_f32, 1.5_f32] {
        let fitted = truncate_prefix_with_ellipsis(sample, BLAME_TEXT_WIDTH_PX, font_px);
        let measured = text_width_px(&fitted, font_px);
        let right_edge_px = BLAME_LEFT_PAD_PX + measured;
        let clearance_logical = divider_edge - right_edge_px;
        let clearance_physical = clearance_logical * scale;
        assert!(
            clearance_logical >= 8.0,
            "scale {scale}: label '{fitted}' ({measured:.1}px) leaves only {clearance_logical:.1}px logical clearance before divider"
        );
        assert!(
            clearance_physical >= 8.0 * scale,
            "scale {scale}: physical clearance {clearance_physical:.1}px below scaled 8px budget"
        );
        assert_eq!(fitted, sample, "short sample should fit without truncation inside 176px");
    }

    // Even an overly wide uncommitted/CJK string is truncated to preserve >= 8px divider clearance.
    let overflow_sample = "2026-12-28  WWWWWWWWWWWWWWWWWWWW";
    let clipped = truncate_prefix_with_ellipsis(overflow_sample, BLAME_TEXT_WIDTH_PX, font_px);
    let clipped_w = text_width_px(&clipped, font_px);
    assert!(
        clipped.ends_with('…'),
        "overflow label must end with ellipsis: {clipped}"
    );
    assert!(
        divider_edge - (BLAME_LEFT_PAD_PX + clipped_w) >= 8.0 - 1e-3,
        "clipped label '{clipped}' violated 8px right clearance: width={clipped_w:.1}px"
    );
}

#[derive(Debug, Default)]
struct AlignProbe {
    blame_lefts: Vec<(u64, f32)>,
    blame_rights: Vec<(u64, f32)>,
    num_lefts: Vec<(u64, f32)>,
    num_rights: Vec<(u64, f32)>,
    measured: bool,
}

struct AlignApp {
    inner: crate::workbench_app::WorkbenchApp,
    probe: std::rc::Rc<std::cell::RefCell<AlignProbe>>,
}

impl kpui::prelude::Application for AlignApp {
    type State = kpui::prelude::ValueState<WorkbenchState>;
    type Message = crate::workbench_app::messages::WorkbenchMsg;
    type Routes = crate::workbench_app::messages::WorkbenchRoutes;
    fn initial_state(&self) -> Self::State { self.inner.initial_state() }
    fn register(&mut self, setup: &mut kpui::prelude::AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.inner.register(setup)
    }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: kpui::types::ScopeId, writer: &mut SlotWriter) {
        self.inner.emit(state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        crate::workbench_app::WorkbenchApp::reducer()
    }
    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &kpui::platform::PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        if matches!(event, kpui::platform::PlatformEvent::IdleTimeout) && !self.probe.borrow().measured {
            let mut p = self.probe.borrow_mut();
            for line in [1_u64, 2, 6, 9, 10, 11, 15, 21, 23] {
                let row = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line, 0);
                if let Some(b) = ctx.node_bounds(LocalNodeKey::semantic(row.child(BLAME_CELL_CHILD_INDEX))) {
                    p.blame_lefts.push((line, b.origin.x.0));
                    p.blame_rights.push((line, b.origin.x.0 + b.size.width.0));
                }
                if let Some(n) = ctx.node_bounds(LocalNodeKey::semantic(row.child(2))) {
                    p.num_lefts.push((line, n.origin.x.0));
                    p.num_rights.push((line, n.origin.x.0 + n.size.width.0));
                }
            }
            p.measured = true;
            return kpui::Invalidation::none();
        }
        self.inner.on_platform_event_with_ctx(state, event, ctx)
    }
}

#[derive(Debug)]
struct AlignHost {
    probe: std::rc::Rc<std::cell::RefCell<AlignProbe>>,
}

impl kpui::host::RuntimeHost for AlignHost {
    fn window_id(&self) -> Option<kpui::prelude::WindowId> { Some(kpui::prelude::WindowId::INVALID) }
    fn viewport(&self) -> kpui::prelude::Size<Px> { kpui::prelude::Size::new(Px(1280.0), Px(820.0)) }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor { kpui::prelude::ScaleFactor::STANDARD_1X }
    fn present(&mut self, _plan: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> { Ok(()) }
    fn capabilities(&self) -> kpui::prelude::HostCapabilities {
        kpui::prelude::HostCapabilities { platform_events: true, text_shaping: false, frame_presentation: false }
    }
    fn next_event(&mut self) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
        if !self.probe.borrow().measured {
            Ok(Some(kpui::platform::PlatformEvent::IdleTimeout))
        } else {
            Ok(Some(kpui::platform::PlatformEvent::WindowDestroyed { window: kpui::prelude::WindowId::INVALID }))
        }
    }
}

#[test]
fn blame_gutter_and_line_numbers_align_vertically_across_line_9_to_10_step() {
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::regions::{
        REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT, REGION_ROOT,
        REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes,
    };
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-w40-blame-align-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let body: String = (1..=23).map(|i| format!("let line_{i:02} = {i};\n")).collect();
    std::fs::write(root.join("demo.rs"), &body).unwrap_or_else(|e| panic!("write: {e}"));
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "alice@example.com"][..],
        &["config", "user.name", "Alice Dev"][..],
        &["add", "demo.rs"][..],
        &["commit", "--quiet", "-m", "feat: align"][..],
    ] {
        let out = std::process::Command::new("git").current_dir(&root).args(args).output().unwrap_or_else(|e| panic!("git: {e}"));
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let rev = wb.active_tab().map_or(0, |t| t.buffer().revision().raw());
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = crate::workbench_app::WorkbenchApp::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        &kode_core::WorkbenchSettings::default(),
    )
    .with_regions(std::rc::Rc::clone(&scopes_cell), std::sync::Arc::new(RegionEmitCounters::default()));
    let probe = std::rc::Rc::new(std::cell::RefCell::new(AlignProbe::default()));
    let mut rt = kpui::prelude::AppRuntime::new(
        AlignApp { inner, probe: std::rc::Rc::clone(&probe) },
        AlignHost { probe: std::rc::Rc::clone(&probe) },
    )
    .unwrap_or_else(|e| panic!("rt: {e}"));
    let mk = |rt: &mut kpui::prelude::AppRuntime<AlignApp, AlignHost>, r| {
        let s = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
        rt.bind_region(r, s).unwrap_or_else(|e| panic!("bind: {e}"));
        s
    };
    scopes_cell.set(Some(RegionScopes {
        root: mk(&mut rt, REGION_ROOT), topbar: mk(&mut rt, REGION_TOPBAR), left: mk(&mut rt, REGION_LEFT),
        editor: mk(&mut rt, REGION_EDITOR), bottom: mk(&mut rt, REGION_BOTTOM), right: mk(&mut rt, REGION_RIGHT),
        status: mk(&mut rt, REGION_STATUS), overlay: mk(&mut rt, REGION_OVERLAY),
    }));
    {
        let st = rt.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut porcelain = String::new();
        for i in 1..=23_u64 {
            let oid = if i < 15 { "1111111111111111111111111111111111111111" } else { "2222222222222222222222222222222222222222" };
            porcelain.push_str(&format!("{oid} {i} {i} 1\nauthor Alice Dev\nauthor-time 1798588800\nsummary feat: align\nfilename demo.rs\n\tlet line_{i:02} = {i};\n"));
        }
        let blame_lines = sample_blame(&porcelain, 1_798_588_800);
        st.0.shell.w6.git_gutter_sync.blame_store_for_test("demo.rs", rev, blame_lines);
    }
    rt.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::W10(
        crate::workbench_app::messages::chrome_layout::W10Msg::GutterPopupOp(
            crate::workbench_app::emit::overlays::gutter_menu::GutterMenuAction::AnnotateWithBlame.raw(),
        ),
    ))
    .unwrap_or_else(|e| panic!("annotate: {e}"));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    let _ = rt.run_until_close();
    let p = probe.borrow();
    assert!(p.measured, "probe must run");
    let find = |v: &[(u64, f32)], ln: u64| v.iter().find(|(l, _)| *l == ln).map(|(_, x)| *x).unwrap_or_else(|| panic!("missing line {ln}"));
    assert!((find(&p.blame_lefts, 1) - find(&p.blame_lefts, 10)).abs() <= 0.5, "blame left stepped 1->10: {:?}", p.blame_lefts);
    assert!((find(&p.blame_rights, 9) - find(&p.blame_rights, 10)).abs() <= 0.5, "blame right stepped 9->10: {:?}", p.blame_rights);
    assert!((find(&p.blame_lefts, 1) - find(&p.blame_lefts, 23)).abs() <= 0.5, "blame left stepped 1->23: {:?}", p.blame_lefts);
    assert!((find(&p.num_rights, 1) - find(&p.num_rights, 10)).abs() <= 0.5, "line_num right stepped 1->10: {:?}", p.num_rights);
    assert!((find(&p.num_lefts, 1) - find(&p.num_lefts, 10)).abs() <= 0.5, "line_num left stepped 1->10: {:?}", p.num_lefts);
    assert!((find(&p.num_rights, 9) - find(&p.num_rights, 23)).abs() <= 0.5, "line_num right stepped 9->23: {:?}", p.num_rights);
    drop(p); drop(rt); let _ = std::fs::remove_dir_all(&root);
}
