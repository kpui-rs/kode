// @author kongweiguang

use super::*;

#[test]
fn hex_page_reads_exact_bytes_at_offsets_above_four_gib() {
    let start = 5_u64 * 1024 * 1024 * 1024 + 17;
    let mut sparse = SparseHexSource::new(start + 128, b'.');
    sparse
        .write_at(start, &[0x00, b'A', 0x7f, 0x80, 0xff])
        .expect("sparse patch should fit");
    let source: Arc<dyn HexSource> = Arc::new(sparse);
    let viewer = HexViewer::new(source).expect("sparse viewer should open");
    let page = viewer
        .read_page_at(start)
        .expect("page read should succeed")
        .expect("page should be inside source");
    assert_eq!(page.offset(), start);
    assert_eq!(page.bytes().len(), 128);
    assert_eq!(&page.bytes()[..5], &[0x00, b'A', 0x7f, 0x80, 0xff]);
    let text = format_hex_page(&page);
    assert!(text.starts_with("0000000140000011  00 41 7F 80 FF"));
    assert!(text.contains(" | .A..."));
}

#[test]
fn hex_page_indexing_reads_fixed_64_kib_windows_and_handles_eof() {
    let source: Arc<dyn HexSource> =
        Arc::new(SparseHexSource::new(HEX_PAGE_BYTES as u64 + 7, 0x41));
    let viewer = HexViewer::new(source).expect("sparse viewer should open");
    let first = viewer
        .read_page(0)
        .expect("first page read should succeed")
        .expect("first page should exist");
    let last = viewer
        .read_page(1)
        .expect("last page read should succeed")
        .expect("last page should exist");
    assert_eq!(first.bytes().len(), HEX_PAGE_BYTES);
    assert_eq!(last.offset(), HEX_PAGE_BYTES as u64);
    assert_eq!(last.bytes(), &[0x41; 7]);
    assert_eq!(
        viewer.read_page(2).expect("EOF page lookup should succeed"),
        None
    );
}
