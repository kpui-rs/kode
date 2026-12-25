// @author kongweiguang
#![deny(unsafe_code)]

//! WP-G2 deterministic tests for bomb guards, SVG security, rich Markdown, CSV 50k+, and Hex LRU.

use std::sync::Arc;

use crate::{
    CsvQueryView, CsvTableIndex, HEX_PAGE_BYTES, HexViewer, MAX_CSV_CELL_BYTES,
    MAX_HEX_RESIDENT_PAGES, MAX_SVG_NODES_AND_PATHS, MediaError, PagedHexCache, PreviewError,
    SparseHexSource, build_rich_markdown, decode_image, detect_csv_delimiter,
    extract_svg_primitives, inspect_bytes, interpolate_preview_y, interpolate_source_line,
    parse_hex_offset, parse_markdown, toggle_task_checkbox_line, validate_svg,
};

#[test]
fn png_bomb_30000x30000_rejected_before_alloc() {
    let mut header = Vec::new();
    header.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    header.extend_from_slice(&13_u32.to_be_bytes());
    header.extend_from_slice(b"IHDR");
    header.extend_from_slice(&30_000_u32.to_be_bytes());
    header.extend_from_slice(&30_000_u32.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(decode_image(&header), Err(MediaError::ImageBudgetExceeded));
}

#[test]
fn bmp_24bit_decodes_pixels_accurately() {
    // 2x1 uncompressed 24-bit BMP (bottom-up): pixel 0 = red (BGR: 0,0,255), pixel 1 = blue (BGR: 255,0,0).
    let mut bmp = vec![0_u8; 54 + 8];
    bmp[0..2].copy_from_slice(b"BM");
    let total_len = bmp.len() as u32;
    bmp[2..6].copy_from_slice(&total_len.to_le_bytes());
    bmp[10..14].copy_from_slice(&54_u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40_u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&2_i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&1_i32.to_le_bytes());
    bmp[26..28].copy_from_slice(&1_u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24_u16.to_le_bytes());
    bmp[54..60].copy_from_slice(&[0, 0, 255, 255, 0, 0]);
    let img = decode_image(&bmp).unwrap_or_else(|e| panic!("bmp decode failed: {e}"));
    assert_eq!((img.width, img.height), (2, 1));
    assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&img.rgba[4..8], &[0, 0, 255, 255]);
}

#[test]
fn preview_svg_rejects_oversized_and_script_tags() {
    let script_svg = "<svg><script>alert(1)</script></svg>";
    assert_eq!(validate_svg(script_svg), Err(MediaError::SvgScript));

    let entity_svg = "<!DOCTYPE svg [<!ENTITY x \"y\">]><svg></svg>";
    assert_eq!(validate_svg(entity_svg), Err(MediaError::InvalidSvg));

    let mut huge = String::from("<svg>");
    for _ in 0..(MAX_SVG_NODES_AND_PATHS / 2 + 10) {
        huge.push_str("<path d=\"M0 0\"/>");
    }
    huge.push_str("</svg>");
    assert_eq!(validate_svg(&huge), Err(MediaError::SvgComplexityExceeded));

    let ok_svg = "<svg><path d=\"M0 0 L10 10\"/><rect width=\"4\" height=\"4\"/></svg>";
    let prims = extract_svg_primitives(ok_svg).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(prims.len(), 2);
}

#[test]
fn rich_markdown_extracts_toc_anchors_and_toggles_tasks() {
    let mut src = String::from("# Intro\n\n- [ ] task one\n\n## Details\n\n```rust\nfn main() {}\n```\n");
    for idx in 0..1000 {
        src.push_str(&format!("Paragraph line {idx}\n\n"));
    }
    let preview = parse_markdown(&src).unwrap_or_else(|e| panic!("{e}"));
    let doc = build_rich_markdown(&preview);
    assert!(doc.blocks.len() > 128);
    assert_eq!(doc.toc.len(), 2);
    assert_eq!(doc.toc[0].title, "Intro");
    assert_eq!(doc.toc[1].title, "Details");

    let y = interpolate_preview_y(&doc.anchors, 500);
    let back_line = interpolate_source_line(&doc.anchors, y);
    assert!((back_line as i64 - 500).abs() <= 4);

    let toggled = toggle_task_checkbox_line(&src, 3).unwrap_or_else(|| panic!("toggle failed"));
    assert!(toggled.contains("- [x] task one"));
}

#[test]
fn preview_csv_streams_50k_rows_and_sorts() {
    assert_eq!(detect_csv_delimiter(b"a\tb\tc\n1\t2\t3\n"), b'\t');
    assert_eq!(detect_csv_delimiter(b"a;b;c\n1;2;3\n"), b';');
    let mut buf = Vec::with_capacity(50_001 * 16);
    buf.extend_from_slice(b"id,name\n");
    for i in (0..50_000_u32).rev() {
        buf.extend_from_slice(format!("{i},row_{i}\n").as_bytes());
    }
    let idx = Arc::new(CsvTableIndex::new(buf, b',').unwrap_or_else(|e| panic!("{e}")));
    let mut view = CsvQueryView::new(idx).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(view.visible_row_count(), 50_000);
    view.toggle_sort(0).unwrap_or_else(|e| panic!("{e}"));
    let first_page = view.visible_window(0, 5).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(first_page[0][0], "0");
    assert_eq!(first_page[4][0], "4");

    view.set_filter("row_42").unwrap_or_else(|e| panic!("{e}"));
    assert!(view.visible_row_count() >= 1);
}

#[test]
fn csv_cell_over_1mib_rejected() {
    let mut huge_cell = vec![b'a'; MAX_CSV_CELL_BYTES + 16];
    huge_cell.push(b'\n');
    let idx = CsvTableIndex::new(huge_cell, b',').unwrap_or_else(|e| panic!("{e}"));
    let err = idx.record(0);
    assert!(matches!(err, Err(PreviewError::CsvCellTooLarge { .. })));
}

#[test]
fn png_128x128_decodes_blue_square_and_green_circle_pixels() {
    let mut raw = vec![0_u8; 128 * 128 * 4];
    for y in 0..128_usize {
        for x in 0..128_usize {
            let dx = x as f32 - 64.0;
            let dy = y as f32 - 64.0;
            let color = if dx * dx + dy * dy <= 32.0 * 32.0 {
                [40, 210, 90, 255]
            } else {
                [20, 100, 220, 255]
            };
            let idx = (y * 128 + x) * 4;
            raw[idx..idx + 4].copy_from_slice(&color);
        }
    }
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 128, 128);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap_or_else(|e| panic!("{e}"));
        writer.write_image_data(&raw).unwrap_or_else(|e| panic!("{e}"));
    }
    let decoded = decode_image(&encoded).unwrap_or_else(|e| panic!("png decode failed: {e}"));
    assert_eq!((decoded.width, decoded.height), (128, 128));
    assert_eq!(&decoded.rgba[0..4], &[20, 100, 220, 255]);
    let center = (64 * 128 + 64) * 4;
    assert_eq!(&decoded.rgba[center..center + 4], &[40, 210, 90, 255]);
}

#[test]
fn rich_markdown_filters_table_separator_row() {
    let src = "| A | B | C |\n| --- | :---: | ---: |\n| 1 | 2 | 3 |\n";
    let preview = parse_markdown(src).unwrap_or_else(|e| panic!("{e}"));
    let doc = build_rich_markdown(&preview);
    let table = doc.blocks.iter().find_map(|block| match block {
        crate::RichMarkdownBlock::Table { headers, rows, .. } => Some((headers, rows)),
        _ => None,
    });
    let (headers, rows) = table.unwrap_or_else(|| panic!("expected table block"));
    assert_eq!(headers, &vec!["A", "B", "C"]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0], vec!["1", "2", "3"]);
}

#[test]
fn preview_hex_seeks_past_first_page() {
    let len = 512 * 1024_u64;
    let mut sparse = SparseHexSource::new(len, 0xAA);
    sparse
        .write_at(0x40000, b"KODE")
        .unwrap_or_else(|e| panic!("{e}"));
    let viewer = HexViewer::new(Arc::new(sparse)).unwrap_or_else(|e| panic!("{e}"));
    let mut cache = PagedHexCache::new(viewer);

    for p in 0..8_u64 {
        let _ = cache.read_page_lru(p).unwrap_or_else(|e| panic!("{e}"));
        assert!(cache.resident_pages() <= MAX_HEX_RESIDENT_PAGES);
    }
    let (page, off) = cache
        .read_at_offset(0x40000)
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("expected page"));
    assert_eq!(page.offset(), 4 * HEX_PAGE_BYTES as u64);
    assert_eq!(&page.bytes()[off..off + 4], b"KODE");
    assert_eq!(parse_hex_offset("0x40000"), Some(0x40000));
    assert_eq!(parse_hex_offset("4096"), Some(4096));

    let info = inspect_bytes(b"KODE").unwrap_or_else(|| panic!("inspect failed"));
    assert_eq!(info.u8_val, b'K');
    assert_eq!(info.utf8_char, Some('K'));
}
