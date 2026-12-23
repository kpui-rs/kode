// @author kongweiguang
#![cfg(test)]

use serde_json::json;

use crate::{PositionCodec, PositionEncodingKind, PositionError};

/// Verifies that every scalar boundary in a multilingual corpus survives a full round trip.
#[test]
fn utf8_utf16_utf32_round_trip_exhaustive_multiscript() {
    let source = "ASCII café naïve Привет мир 中文测试 e\u{301} 😀 👩‍💻\r\nsecond🛰line";
    for encoding in [
        PositionEncodingKind::Utf8,
        PositionEncodingKind::Utf16,
        PositionEncodingKind::Utf32,
    ] {
        let codec = PositionCodec::new(encoding);
        for (line_number, line) in source.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            for (utf8_column, _) in line
                .char_indices()
                .chain(std::iter::once((line.len(), '\0')))
            {
                let encoded = codec
                    .to_encoded_column(source, line_number, utf8_column)
                    .unwrap_or_else(|error| panic!("encode failed: {error:?}"));
                assert_eq!(
                    codec.to_utf8_column(source, line_number, encoded),
                    Ok(utf8_column),
                    "encoding {encoding:?}, line {line_number}, byte column {utf8_column}"
                );
            }
        }
    }
}

/// Checks negotiated names and the specification's omitted-capability UTF-16 fallback.
#[test]
fn negotiates_position_encoding_and_defaults_to_utf16() {
    assert_eq!(
        PositionCodec::negotiate(&json!({"positionEncoding":"utf-8"})).map(PositionCodec::encoding),
        Ok(PositionEncodingKind::Utf8)
    );
    assert_eq!(
        PositionCodec::negotiate(&json!({"positionEncoding":"utf-16"}))
            .map(PositionCodec::encoding),
        Ok(PositionEncodingKind::Utf16)
    );
    assert_eq!(
        PositionCodec::negotiate(&json!({"positionEncoding":"utf-32"}))
            .map(PositionCodec::encoding),
        Ok(PositionEncodingKind::Utf32)
    );
    assert_eq!(
        PositionCodec::negotiate(&json!({})).map(PositionCodec::encoding),
        Ok(PositionEncodingKind::Utf16)
    );
    assert!(PositionCodec::negotiate(&json!({"positionEncoding":"utf-7"})).is_err());
    assert!(matches!(
        PositionCodec::negotiate(&json!({"positionEncoding": 16})),
        Err(crate::LspError::Protocol(_))
    ));
}

/// Rejects byte offsets inside UTF-8 scalars, UTF-16 surrogate pairs, and line bounds.
#[test]
fn rejects_mid_scalar_and_out_of_bounds_positions() {
    let utf8 = PositionCodec::new(PositionEncodingKind::Utf8);
    assert_eq!(
        utf8.to_utf8_column("a😀", 0, 2),
        Err(PositionError::MidScalar { column: 2 })
    );
    assert_eq!(
        utf8.to_utf8_column("a😀", 0, 6),
        Err(PositionError::ColumnOutOfBounds {
            column: 6,
            maximum: 5,
        })
    );
    assert_eq!(
        utf8.to_encoded_column("a😀", 0, 2),
        Err(PositionError::MidScalar { column: 2 })
    );
    let utf16 = PositionCodec::new(PositionEncodingKind::Utf16);
    assert_eq!(
        utf16.to_utf8_column("a😀", 0, 2),
        Err(PositionError::MidScalar { column: 2 })
    );
    assert_eq!(
        utf16.to_utf8_column("a😀", 0, 4),
        Err(PositionError::ColumnOutOfBounds {
            column: 4,
            maximum: 3,
        })
    );
    assert_eq!(
        utf16.to_utf8_column("a\nb", 2, 0),
        Err(PositionError::LineOutOfBounds { line: 2 })
    );
}

/// Reports unpaired UTF-16 surrogates instead of manufacturing replacement characters.
#[test]
fn rejects_unpaired_utf16_surrogates() {
    assert_eq!(
        PositionCodec::utf16_units_to_utf8_column(&[0xD800], 1),
        Err(PositionError::UnpairedSurrogate { unit_index: 0 })
    );
    assert_eq!(
        PositionCodec::utf16_units_to_utf8_column(&[0xD83D, 0xDE00], 1),
        Err(PositionError::MidScalar { column: 1 })
    );
}
