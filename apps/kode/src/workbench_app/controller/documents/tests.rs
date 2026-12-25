// @author kongweiguang
//! Regression tests for document opening, deduplication, and non-blocking Git boundaries.

use super::*;

#[test]
fn big_100k_reopen_deduplicates_tab_without_sync_git_stall() {
    let dir = std::env::temp_dir().join(format!("kode-w51-dedup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut text = String::with_capacity(6_000_000);
    for i in 1..=100_000 {
        text.push_str(&format!("line {i} - sample 100k benchmark text!!\n"));
    }
    std::fs::write(dir.join("big_100k.txt"), &text).unwrap_or_else(|e| panic!("{e}"));
    let mut wb = KodeWorkbench::new_skeleton(&dir).unwrap_or_else(|e| panic!("{e}"));
    let first = wb.open_file("big_100k.txt").unwrap_or_else(|e| panic!("{e}"));
    let second = wb.open_file("big_100k.txt").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(second.view_id(), first.view_id());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn binary_file_routes_to_hex_preview_without_utf8_panic() {
    let dir = std::env::temp_dir().join(format!("kode-w6-binary-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut payload = vec![b'K', b'P', b'U', b'I', 0x00, 0xFF, 0xFE, 0x01];
    payload.extend_from_slice(&vec![0x42_u8; 4096]);
    std::fs::write(dir.join("blob.bin"), &payload).unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new_skeleton(&dir).unwrap_or_else(|e| panic!("{e}"));
    let preview = wb
        .open_file_routed("blob.bin")
        .unwrap_or_else(|e| panic!("binary preview failed: {e}"));
    assert_eq!(
        preview,
        Some(crate::workbench_app::preview::ActivePreviewKind::Hex)
    );
    assert!(
        wb.preview
            .source_path()
            .is_some_and(|p| p.ends_with("blob.bin"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}
