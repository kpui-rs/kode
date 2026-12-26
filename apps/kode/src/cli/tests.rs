// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and loopback IPC tests for Domain C CLI parsing and safe single-instance isolation.

use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;

#[test]
fn parses_windows_and_posix_path_locations_accurately() {
    assert_eq!(
        parse_path_location(r"C:\proj\src\main.rs"),
        PathTarget {
            path: PathBuf::from(r"C:\proj\src\main.rs"),
            line: None,
            col: None,
        }
    );
    assert_eq!(
        parse_path_location(r"C:\proj\src\main.rs:42"),
        PathTarget {
            path: PathBuf::from(r"C:\proj\src\main.rs"),
            line: Some(42),
            col: None,
        }
    );
    assert_eq!(
        parse_path_location(r"C:\proj\src\main.rs:42:7"),
        PathTarget {
            path: PathBuf::from(r"C:\proj\src\main.rs"),
            line: Some(42),
            col: Some(7),
        }
    );
    assert_eq!(
        parse_path_location("src/lib.rs:10:3"),
        PathTarget {
            path: PathBuf::from("src/lib.rs"),
            line: Some(10),
            col: Some(3),
        }
    );
}

#[test]
fn parses_wait_diff_help_and_renderer_flags() {
    assert_eq!(parse_cli_args(&["--help".to_owned()]), Ok(CliMode::Help));
    assert_eq!(parse_cli_args(&["-h".to_owned()]), Ok(CliMode::Help));
    assert_eq!(
        parse_cli_args(&[
            "-w".to_owned(),
            "--renderer".to_owned(),
            "cpu".to_owned(),
            "--user-data-dir".to_owned(),
            "scratch/udd".to_owned(),
            "main.rs:12:4".to_owned(),
        ]),
        Ok(CliMode::Launch {
            targets: vec![PathTarget {
                path: PathBuf::from("main.rs"),
                line: Some(12),
                col: Some(4),
            }],
            diff: None,
            wait: true,
            new_window: false,
            safe_mode: false,
            renderer: Some(RenderBackendPreference::Cpu),
            user_data_dir: Some(PathBuf::from("scratch/udd")),
        })
    );
    assert_eq!(
        parse_cli_args(&[
            "--diff".to_owned(),
            "left.rs".to_owned(),
            "right.rs".to_owned(),
            "--safe-mode".to_owned(),
        ]),
        Ok(CliMode::Launch {
            targets: Vec::new(),
            diff: Some(DiffLaunchSpec {
                left: PathBuf::from("left.rs"),
                right: PathBuf::from("right.rs"),
            }),
            wait: false,
            new_window: false,
            safe_mode: true,
            renderer: None,
            user_data_dir: None,
        })
    );
    assert!(parse_cli_args(&["--diff".to_owned(), "only_one.rs".to_owned()]).is_err());
    assert!(parse_cli_args(&["--user-data-dir=".to_owned()]).is_err());
    assert!(parse_cli_args(&["--renderer=vulkan".to_owned()]).is_err());
    assert!(parse_cli_args(&["--unknown".to_owned()]).is_err());
}

#[test]
fn single_instance_key_isolates_profiles_and_e2e_mode() {
    let dir_a = Path::new(r"C:\tmp\profile-a");
    let dir_b = Path::new(r"C:\tmp\profile-b");
    let user_a = single_instance_key(dir_a, InstanceMode::User);
    let e2e_a = single_instance_key(dir_a, InstanceMode::E2e);
    let user_b = single_instance_key(dir_b, InstanceMode::User);
    assert_ne!(user_a, e2e_a);
    assert_ne!(user_a, user_b);
    assert_eq!(
        single_instance_key(Path::new("C:/tmp/profile-a/"), InstanceMode::User),
        user_a
    );
}

#[test]
fn loopback_ipc_forwards_only_within_matching_profile_and_mode() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-p7-ipc-{}-{nanos}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let (listener, lock) =
        bind_instance_listener(&dir, InstanceMode::E2e).unwrap_or_else(|e| panic!("{e}"));
    let _guard =
        server::acquire_instance_guard(&dir).unwrap_or_else(|e| panic!("guard failed: {e}"));
    let expected_token = lock.token;

    let server = thread::Builder::new()
        .name("kode-ipc-test".to_owned())
        .spawn(move || {
        let (stream, _) = listener.accept().unwrap_or_else(|e| panic!("{e}"));
        let mut reader = BufReader::new(stream.try_clone().unwrap_or_else(|e| panic!("{e}")));
        let mut line = String::new();
        let _ = reader.read_line(&mut line);
        let decoded = decode_forward_request(&line, &expected_token, InstanceMode::E2e);
        let mut writer = stream;
        let _ = writer.write_all(b"OK\n");
        let _ = writer.flush();
        thread::sleep(Duration::from_millis(20));
        decoded
    })
    .unwrap_or_else(|e| panic!("spawn failed: {e}"));

    // Mismatched mode must refuse to forward.
    let wrong_mode = try_forward_to_existing_instance(
        &dir,
        InstanceMode::User,
        &[],
        None,
        false,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(!wrong_mode);

    let targets = vec![parse_path_location("src/main.rs:9:2")];
    let ok = try_forward_to_existing_instance(&dir, InstanceMode::E2e, &targets, None, true)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(ok);
    let received = server
        .join()
        .unwrap_or_else(|_| panic!("server panicked"))
        .unwrap_or_else(|| panic!("request decode failed"));
    assert!(received.wait);
    assert_eq!(received.targets, targets);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn csprng_instance_token_is_32_hex_and_unique() {
    let t1 = generate_instance_token();
    let t2 = generate_instance_token();
    assert_eq!(t1.len(), 32);
    assert_eq!(t2.len(), 32);
    assert!(t1.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(t1, t2);
}
