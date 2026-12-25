// @author kongweiguang

//! WP-E3 deterministic tests: real-git partial line staging, CRLF/no-EOF fidelity, 3-way merge, mergetool, and image diff.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{
    ConflictResolution, ImageDiffSnapshot, ImageFormat, MergeChunk, MergeConflictAction,
    MergetoolArgs, PatchDirection, PatchEol, ThreeWayMergeState, build_line_patch,
    collect_selectable_lines, find_inline_conflicts, is_image_path,
};

struct TempGitRepo {
    dir: PathBuf,
}

impl TempGitRepo {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "kode-wp-e3-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        fs::create_dir_all(&dir).unwrap();
        let repo = Self { dir };
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.name", "Kode Test"]);
        repo.git(&["config", "user.email", "test@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.dir)
            .args(args)
            .output()
            .expect("git must be installed");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn git_with_stdin(&self, args: &[&str], stdin_bytes: &[u8]) {
        let mut child = Command::new("git")
            .current_dir(&self.dir)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("git spawn failed");
        child.stdin.as_mut().unwrap().write_all(stdin_bytes).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(&self, rel: &str, contents: &str) {
        let p: PathBuf = self.dir.join(rel);
        fs::write(p, contents).unwrap();
    }
}

impl Drop for TempGitRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn line_level_partial_staging_exactness() {
    let repo = TempGitRepo::new("partial-stage");
    let old_text = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
    let new_text = "alpha\nbeta_mod\ngamma_new\ndelta_mod\nepsilon\n";
    repo.write("sample.txt", old_text);
    repo.git(&["add", "sample.txt"]);
    repo.git(&["commit", "-qm", "init"]);
    repo.write("sample.txt", new_text);

    let selectable = collect_selectable_lines(old_text, new_text);
    assert!(selectable.len() >= 5, "expected mixed multi-line hunk: {selectable:?}");

    // Pick 1 removed line ("delta") and 1 added line ("gamma_new").
    let pick_remove = selectable
        .iter()
        .find(|l| l.kind == crate::PatchLineKind::Removed && l.text == "delta")
        .unwrap()
        .index;
    let pick_add = selectable
        .iter()
        .find(|l| l.kind == crate::PatchLineKind::Added && l.text == "gamma_new")
        .unwrap()
        .index;
    let mut selected = BTreeSet::new();
    selected.insert(pick_remove);
    selected.insert(pick_add);

    let patch =
        build_line_patch("sample.txt", old_text, new_text, &selected, PatchDirection::Stage)
            .unwrap();
    assert_eq!(patch.selected_count, 2);
    repo.git_with_stdin(&patch.git_apply_args, &patch.bytes);

    let staged = repo.git(&["diff", "--cached"]);
    assert!(staged.contains("+gamma_new"), "missing staged add: {staged}");
    assert!(staged.contains("-delta"), "missing staged remove: {staged}");
    assert!(!staged.contains("+beta_mod"), "unselected add leaked into index: {staged}");
    assert!(!staged.contains("-beta\n"), "unselected remove leaked into index: {staged}");
    assert!(!staged.contains("+delta_mod"), "unselected add leaked into index: {staged}");

    // Unselected edits remain intact in the working tree diff.
    let unstaged = repo.git(&["diff"]);
    assert!(unstaged.contains("+beta_mod"), "working tree lost unselected add: {unstaged}");
    assert!(unstaged.contains("+delta_mod"), "working tree lost unselected add: {unstaged}");

    // Reverse patch unstages the exact 2 lines cleanly.
    let unstage_patch =
        build_line_patch("sample.txt", old_text, new_text, &selected, PatchDirection::Unstage)
            .unwrap();
    repo.git_with_stdin(&unstage_patch.git_apply_args, &unstage_patch.bytes);
    assert!(repo.git(&["diff", "--cached"]).trim().is_empty());
}

#[test]
fn crlf_and_no_eof_newline_roundtrip() {
    let repo = TempGitRepo::new("crlf-no-eof");
    let old_text = "\u{FEFF}line1\r\nline2\r\nline3";
    let new_text = "\u{FEFF}line1\r\nline2_changed\r\nline3";
    repo.write("crlf.txt", old_text);
    repo.git(&["add", "crlf.txt"]);
    repo.git(&["commit", "-qm", "init"]);
    repo.write("crlf.txt", new_text);

    let selectable = collect_selectable_lines(old_text, new_text);
    let selected: BTreeSet<usize> = selectable.iter().map(|l| l.index).collect();
    let patch =
        build_line_patch("crlf.txt", old_text, new_text, &selected, PatchDirection::Stage).unwrap();
    assert!(patch.has_utf8_bom);
    assert_eq!(patch.eol, PatchEol::CrLf);
    let patch_str = String::from_utf8_lossy(&patch.bytes);
    assert!(patch_str.contains("\r\n"), "CRLF terminator must be preserved");
    repo.git_with_stdin(&patch.git_apply_args, &patch.bytes);

    let staged_blob = repo.git(&["show", ":crlf.txt"]);
    assert_eq!(staged_blob, new_text);
    assert!(!staged_blob.ends_with('\n'), "missing EOF newline must stay missing");

    // Verify no-EOF-newline marker emission when final line changes.
    let mut no_eof_sel = BTreeSet::new();
    let old_no_eof = "a\nb";
    let new_no_eof = "a\nc";
    no_eof_sel.insert(0);
    no_eof_sel.insert(1);
    let p2 = build_line_patch("x.txt", old_no_eof, new_no_eof, &no_eof_sel, PatchDirection::Stage)
        .unwrap();
    assert!(String::from_utf8_lossy(&p2.bytes).contains("\\ No newline at end of file"));
}

#[test]
fn three_way_merge_resolution_and_mergetool() {
    let base = "header\nlocal_slot\nshared\nincoming_slot\nmid\nconflict_slot\n";
    let current = "header\nLOCAL_EDIT\nshared\nincoming_slot\nmid\nCURRENT_WIN\n";
    let incoming = "header\nlocal_slot\nshared\nINCOMING_EDIT\nmid\nINCOMING_WIN\n";

    let mut state = ThreeWayMergeState::from_texts(
        PathBuf::from("src/app.rs"),
        base,
        current,
        incoming,
        false,
    );
    assert_eq!(state.unresolved_count(), 1);
    let applied = state.apply_non_conflicting();
    assert_eq!(applied, 2);

    // Resolve AcceptBoth (current first), then undo back to unresolved, then AcceptIncoming.
    assert!(state.resolve_conflict(0, MergeConflictAction::AcceptBoth { current_first: true }));
    assert_eq!(state.unresolved_count(), 0);
    let both = state.assemble_result();
    assert!(both.contains("CURRENT_WIN\nINCOMING_WIN"));

    assert!(state.undo_resolution(0));
    assert_eq!(state.unresolved_count(), 1);
    assert!(state.resolve_conflict(0, MergeConflictAction::AcceptIncoming));
    let resolved = state.assemble_result();
    assert!(resolved.contains("LOCAL_EDIT"));
    assert!(resolved.contains("INCOMING_EDIT"));
    assert!(resolved.contains("INCOMING_WIN"));

    // AA (no common ancestor) fallback emits single conflict with empty base_lines.
    let aa = ThreeWayMergeState::from_texts(
        PathBuf::from("new.rs"),
        "",
        "fn a() {}",
        "fn b() {}",
        true,
    );
    assert!(aa.no_common_ancestor);
    assert_eq!(aa.unresolved_count(), 1);
    let MergeChunk::Conflict(c) = &aa.chunks[0] else {
        panic!("expected AA conflict chunk");
    };
    assert!(c.base_lines.is_empty());
    assert_eq!(c.resolution, ConflictResolution::Unresolved);

    // Read-only merge commit review rejects mutation.
    let mut review = ThreeWayMergeState::for_merge_commit_review(
        PathBuf::from("m.rs"),
        "p1",
        "merged",
        "p2",
    );
    assert!(!review.resolve_conflict(0, MergeConflictAction::AcceptCurrent));

    // Inline conflict markers and -m CLI parser.
    let inline = "ok\n<<<<<<< HEAD\na\n=======\nb\n>>>>>>> feat\nend\n";
    let spans = find_inline_conflicts(inline);
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].start_line, spans[0].separator_line, spans[0].end_line), (1, 3, 5));

    let args: Vec<String> = ["kode", "-m", "b", "l", "r", "m"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let parsed = MergetoolArgs::parse(&args).unwrap();
    assert_eq!(parsed.base, Path::new("b"));
    assert_eq!(parsed.merged, Path::new("m"));
}

#[test]
fn lcs_three_way_merge_avoids_false_conflicts_on_top_insertion() {
    let base = "line1\nline2\nline3\nline4\n";
    // Current inserts a brand new line at line 0 (shifting all subsequent line indices by +1).
    let current = "INSERTED_AT_TOP\nline1\nline2\nline3\nline4\n";
    // Incoming edits the tail line.
    let incoming = "line1\nline2\nline3\nline4_EDITED\n";

    let mut state = ThreeWayMergeState::from_texts(
        PathBuf::from("src/lib.rs"),
        base,
        current,
        incoming,
        false,
    );
    assert_eq!(
        state.unresolved_count(),
        0,
        "non-overlapping top insertion + tail edit must NOT produce false conflicts: {:?}",
        state.chunks
    );
    assert_eq!(state.apply_non_conflicting(), 2);
    assert_eq!(
        state.assemble_result(),
        "INSERTED_AT_TOP\nline1\nline2\nline3\nline4_EDITED"
    );
}

#[test]
fn image_diff_metadata_and_delta_badge() {
    assert!(is_image_path("assets/logo.PNG"));
    assert!(!is_image_path("src/main.rs"));

    // Minimal valid PNG signature + IHDR chunk (64x32).
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&13_u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&64_u32.to_be_bytes());
    png.extend_from_slice(&32_u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    let snap = ImageDiffSnapshot::from_bytes("icon.png", None, Some(&png));
    assert_eq!(snap.new.unwrap().format, ImageFormat::Png);
    assert_eq!(snap.new.unwrap().width_px, Some(64));
    assert_eq!(snap.new.unwrap().height_px, Some(32));
    assert!(snap.format_delta_badge().starts_with("64x32 (+"));

    let svg = br#"<svg viewBox="0 0 24 24"></svg>"#;
    let svg_snap = ImageDiffSnapshot::from_bytes("i.svg", None, Some(svg));
    assert_eq!(svg_snap.new.unwrap().width_px, Some(24));
    assert_eq!(svg_snap.new.unwrap().height_px, Some(24));
}
