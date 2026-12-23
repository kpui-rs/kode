// @author kongweiguang

//! Helper framing and protocol boundary tests.

use super::*;

#[test]
fn framing_round_trips_all_message_types_and_rejects_bad_headers() {
    let messages = [
        HelperMessage::Output(vec![0, 1, 255]),
        HelperMessage::Input {
            sequence: 91,
            bytes: b"paste".to_vec(),
        },
        HelperMessage::CreditAck {
            sequence: 91,
            bytes: 5,
        },
        HelperMessage::Resize {
            cols: 100,
            rows: 30,
        },
        HelperMessage::Shutdown,
        HelperMessage::Exited { code: 7 },
    ];
    for message in messages {
        let (kind, payload) = encode_test_message(&message);
        let mut frame = Vec::new();
        write_message(&mut frame, kind, &payload).expect("frame write");
        assert_eq!(
            read_message(&mut frame.as_slice()).expect("frame read"),
            message
        );
    }
    let mut invalid = b"NOPE\x01\x00\x01\x00\x00\x00\x00\x00".as_slice();
    assert!(read_message(&mut invalid).is_err());
}

fn encode_test_message(message: &HelperMessage) -> (FrameKind, Vec<u8>) {
    match message {
        HelperMessage::Output(bytes) => (FrameKind::Output, bytes.clone()),
        HelperMessage::Input { sequence, bytes } => {
            let mut payload = sequence.to_le_bytes().to_vec();
            payload.extend_from_slice(bytes);
            (FrameKind::Input, payload)
        }
        HelperMessage::CreditAck { sequence, bytes } => {
            let mut payload = sequence.to_le_bytes().to_vec();
            payload.extend_from_slice(&bytes.to_le_bytes());
            (FrameKind::CreditAck, payload)
        }
        HelperMessage::Resize { cols, rows } => {
            let mut payload = cols.to_le_bytes().to_vec();
            payload.extend_from_slice(&rows.to_le_bytes());
            (FrameKind::Resize, payload)
        }
        HelperMessage::Shutdown => (FrameKind::Shutdown, Vec::new()),
        HelperMessage::Exited { code } => (FrameKind::Exited, code.to_le_bytes().to_vec()),
    }
}
