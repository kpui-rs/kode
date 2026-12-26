// @author kongweiguang
#![deny(unsafe_code)]

//! Domain C CLI parsing (`path[:line[:col]]`, `-w/--wait`, `--diff <a> <b>`) and
//! strictly profile-isolated loopback single-instance forwarding (zero `unsafe`).

mod server;
pub(crate) use server::{SingleInstanceServer, csprng_instance_token, is_instance_guard_held};

use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kode_core::workbench::jsonc::{JsonValue, JsoncParser};
use kpui::host::RenderBackendPreference;

/// Parsed file/folder launch target carrying optional 1-based line and column coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathTarget {
    pub(crate) path: PathBuf,
    pub(crate) line: Option<u64>,
    pub(crate) col: Option<u64>,
}

/// Pair of paths requested for direct side-by-side diff via `kode --diff <a> <b>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiffLaunchSpec {
    pub(crate) left: PathBuf,
    pub(crate) right: PathBuf,
}

/// Complete parsed command-line invocation mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliMode {
    Launch {
        targets: Vec<PathTarget>,
        diff: Option<DiffLaunchSpec>,
        wait: bool,
        new_window: bool,
        safe_mode: bool,
        renderer: Option<RenderBackendPreference>,
        user_data_dir: Option<PathBuf>,
    },
    FixtureSmoke,
    CheckConfig,
    InspectSummary,
    BenchBackend,
    Help,
}

/// Usage summary printed on `--help` or invalid argument errors.
pub(crate) const CLI_USAGE: &str = "Usage: kode [path[:line[:col]] ...] [--diff <a> <b>] [-w|--wait] [-n|--new-window] [--safe-mode] [--renderer auto|gpu|cpu] [--user-data-dir <path>] [--fixture-smoke|--check-config|--inspect-summary|--bench-backend|--help]";

/// Parses a path target supporting trailing `:line` and `:line:col` without breaking
/// Windows drive prefixes like `C:\dir\file.rs` or `C:/dir/file.rs:42:7`.
pub(crate) fn parse_path_location(raw: &str) -> PathTarget {
    let bytes = raw.as_bytes();
    let min_split = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    let tail = &raw[min_split..];
    if let Some((before_col, col_str)) = tail.rsplit_once(':')
        && let Ok(col_val) = col_str.parse::<u64>()
        && col_val > 0
        && !before_col.is_empty()
    {
        if let Some((before_line, line_str)) = before_col.rsplit_once(':')
            && let Ok(line_val) = line_str.parse::<u64>()
            && line_val > 0
            && !before_line.is_empty()
        {
            return PathTarget {
                path: PathBuf::from(&raw[..min_split + before_line.len()]),
                line: Some(line_val),
                col: Some(col_val),
            };
        }
        return PathTarget {
            path: PathBuf::from(&raw[..min_split + before_col.len()]),
            line: Some(col_val),
            col: None,
        };
    }
    PathTarget {
        path: PathBuf::from(raw),
        line: None,
        col: None,
    }
}

/// Parses `--renderer` value (`gpu`, `cpu`, `auto`).
pub(crate) fn parse_renderer_value(raw: &str) -> Result<RenderBackendPreference, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(RenderBackendPreference::Auto),
        "gpu" | "d3d11" => Ok(RenderBackendPreference::Gpu),
        "cpu" | "software" => Ok(RenderBackendPreference::Cpu),
        other => Err(format!(
            "unknown renderer '{other}'. Expected one of: auto, gpu, cpu" // I18N-ALLOW: CLI stderr flag usage error
        )),
    }
}

/// Parses public application flags after private PTY helper / plugin switches are handled.
pub(crate) fn parse_cli_args(args: &[String]) -> Result<CliMode, String> {
    let mut targets = Vec::new();
    let mut diff: Option<DiffLaunchSpec> = None;
    let mut wait = false;
    let mut new_window = false;
    let mut safe_mode = false;
    let mut renderer: Option<RenderBackendPreference> = None;
    let mut user_data_dir: Option<PathBuf> = None;
    let mut single_mode: Option<CliMode> = None;
    let mut idx = 0_usize;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if let Some((next_idx, parsed)) = parse_option_pair(args, idx)? {
            match parsed {
                ParsedOption::Renderer(r) => renderer = Some(r),
                ParsedOption::UserDataDir(d) => user_data_dir = Some(d),
                ParsedOption::Diff(spec) => diff = Some(spec),
            }
            idx = next_idx;
            continue;
        }
        match arg {
            "-h" | "--help" => single_mode = Some(CliMode::Help),
            "-w" | "--wait" => wait = true,
            "-n" | "--new-window" => new_window = true,
            "--safe-mode" => safe_mode = true,
            "--fixture-smoke" => single_mode = Some(CliMode::FixtureSmoke),
            "--check-config" => single_mode = Some(CliMode::CheckConfig),
            "--inspect-summary" | "--inspect" => single_mode = Some(CliMode::InspectSummary),
            "--bench-backend" => single_mode = Some(CliMode::BenchBackend),
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument '{flag}'. {CLI_USAGE}"));
            }
            positional => targets.push(parse_path_location(positional)),
        }
        idx += 1;
    }
    if let Some(mode) = single_mode {
        if !targets.is_empty() || diff.is_some() || renderer.is_some() || user_data_dir.is_some() {
            return Err(format!("expected at most one option. {CLI_USAGE}"));
        }
        return Ok(mode);
    }
    Ok(CliMode::Launch {
        targets,
        diff,
        wait,
        new_window,
        safe_mode,
        renderer,
        user_data_dir,
    })
}

enum ParsedOption {
    Renderer(RenderBackendPreference),
    UserDataDir(PathBuf),
    Diff(DiffLaunchSpec),
}

fn parse_option_pair(args: &[String], idx: usize) -> Result<Option<(usize, ParsedOption)>, String> {
    let arg = args[idx].as_str();
    if let Some(value) = arg.strip_prefix("--renderer=") {
        return Ok(Some((idx + 1, ParsedOption::Renderer(parse_renderer_value(value)?))));
    }
    if let Some(value) = arg.strip_prefix("--user-data-dir=") {
        if value.trim().is_empty() {
            return Err(format!("empty value for '--user-data-dir'. {CLI_USAGE}"));
        }
        return Ok(Some((idx + 1, ParsedOption::UserDataDir(PathBuf::from(value)))));
    }
    match arg {
        "--renderer" => {
            let value = args
                .get(idx + 1)
                .ok_or_else(|| format!("missing value for '--renderer'. {CLI_USAGE}"))?;
            Ok(Some((idx + 2, ParsedOption::Renderer(parse_renderer_value(value)?))))
        }
        "--user-data-dir" => {
            let value = args
                .get(idx + 1)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| format!("missing value for '--user-data-dir'. {CLI_USAGE}"))?;
            Ok(Some((idx + 2, ParsedOption::UserDataDir(PathBuf::from(value)))))
        }
        "--diff" => {
            let left = args
                .get(idx + 1)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| format!("missing left path for '--diff'. {CLI_USAGE}"))?;
            let right = args
                .get(idx + 2)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| format!("missing right path for '--diff'. {CLI_USAGE}"))?;
            let spec = DiffLaunchSpec {
                left: PathBuf::from(left),
                right: PathBuf::from(right),
            };
            Ok(Some((idx + 3, ParsedOption::Diff(spec))))
        }
        _ => Ok(None),
    }
}

/// Isolation mode tag ensuring E2E/isolated runs never cross-forward into a user instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstanceMode {
    User,
    E2e,
}

impl InstanceMode {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::E2e => "e2e",
        }
    }
}

/// Endpoint descriptor stored strictly inside `<user_data_dir>/instance.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstanceLock {
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) mode: InstanceMode,
    pub(crate) pid: u32,
}

/// Forwardable command sent to an existing instance sharing the exact same profile and mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForwardRequest {
    pub(crate) token: String,
    pub(crate) mode: InstanceMode,
    pub(crate) wait: bool,
    pub(crate) targets: Vec<PathTarget>,
    pub(crate) diff: Option<DiffLaunchSpec>,
}

/// Builds a deterministic profile-scoped isolation digest preventing cross-profile forwarding.
pub(crate) fn single_instance_key(user_data_dir: &Path, mode: InstanceMode) -> String {
    let norm = user_data_dir
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let input = format!("{}:{}", mode.as_str(), norm);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in input.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}-{hash:016x}", mode.as_str())
}

/// Returns the metadata lockfile path inside `user_data_dir` (never shared across profiles).
pub(crate) fn instance_lock_path(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("instance.json")
}

/// Returns the kernel-backed exclusive guard file path preventing PID-reuse false positives.
pub(crate) fn instance_guard_path(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("instance.lock")
}

/// Encodes a single-line JSON forwarding payload without `serde_json`.
pub(crate) fn encode_forward_request(req: &ForwardRequest) -> String {
    let mut out = String::with_capacity(192);
    let _ = write!(
        out,
        "{{\"token\":\"{}\",\"mode\":\"{}\",\"wait\":{},\"targets\":[",
        escape_json(&req.token),
        req.mode.as_str(),
        req.wait
    );
    for (idx, t) in req.targets.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let line = t.line.map_or_else(|| "null".to_owned(), |v| v.to_string());
        let col = t.col.map_or_else(|| "null".to_owned(), |v| v.to_string());
        let _ = write!(
            out,
            "{{\"path\":\"{}\",\"line\":{line},\"col\":{col}}}",
            escape_json(&t.path.to_string_lossy())
        );
    }
    out.push_str("],\"diff\":");
    if let Some(d) = &req.diff {
        let _ = write!(
            out,
            "{{\"left\":\"{}\",\"right\":\"{}\"}}",
            escape_json(&d.left.to_string_lossy()),
            escape_json(&d.right.to_string_lossy())
        );
    } else {
        out.push_str("null");
    }
    out.push_str("}\n");
    out
}

/// Decodes and validates a forwarding payload against expected `token` and `mode`.
#[allow(
    dead_code,
    reason = "Used by unit tests and live single-instance accept loop during Wave P7-2 integration"
)]
pub(crate) fn decode_forward_request(
    line: &str,
    expected_token: &str,
    expected_mode: InstanceMode,
) -> Option<ForwardRequest> {
    let obj = JsoncParser.parse(line).ok()?;
    let token = obj.get("token").and_then(JsonValue::as_str)?;
    let mode_str = obj.get("mode").and_then(JsonValue::as_str)?;
    if token != expected_token || mode_str != expected_mode.as_str() {
        return None;
    }
    let wait = obj.get("wait").and_then(JsonValue::as_bool).unwrap_or(false);
    let mut targets = Vec::new();
    if let Some(arr) = obj.get("targets").and_then(JsonValue::as_array) {
        for item in arr {
            let p = item.get("path").and_then(JsonValue::as_str)?;
            targets.push(PathTarget {
                path: PathBuf::from(p),
                line: item.get("line").and_then(JsonValue::as_u64),
                col: item.get("col").and_then(JsonValue::as_u64),
            });
        }
    }
    let diff = obj.get("diff").and_then(|v| {
        let left = v.get("left").and_then(JsonValue::as_str)?;
        let right = v.get("right").and_then(JsonValue::as_str)?;
        Some(DiffLaunchSpec {
            left: PathBuf::from(left),
            right: PathBuf::from(right),
        })
    });
    Some(ForwardRequest {
        token: token.to_owned(),
        mode: expected_mode,
        wait,
        targets,
        diff,
    })
}

/// Generates a per-process loopback token backed by the OS CSPRNG.
pub(crate) fn generate_instance_token() -> String {
    csprng_instance_token()
}

/// Binds a loopback listener and writes `<user_data_dir>/instance.json` for single-instance reuse.
#[allow(
    dead_code,
    reason = "Hooked into live host startup during Wave P7-2 integration"
)]
pub(crate) fn bind_instance_listener(
    user_data_dir: &Path,
    mode: InstanceMode,
) -> std::io::Result<(TcpListener, InstanceLock)> {
    fs::create_dir_all(user_data_dir)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let lock = InstanceLock {
        port,
        token: generate_instance_token(),
        mode,
        pid: std::process::id(),
    };
    let key = single_instance_key(user_data_dir, mode);
    let payload = format!(
        "{{\"port\":{},\"token\":\"{}\",\"mode\":\"{}\",\"key\":\"{}\",\"pid\":{}}}\n",
        lock.port,
        escape_json(&lock.token),
        lock.mode.as_str(),
        escape_json(&key),
        lock.pid
    );
    let mut file = File::create(instance_lock_path(user_data_dir))?;
    file.write_all(payload.as_bytes())?;
    file.sync_all()?;
    Ok((listener, lock))
}

/// Attempts to forward a launch request to a matching instance inside the exact same profile.
///
/// Returns `Ok(true)` when the peer accepted the request (and waited for EOF if `req.wait`).
#[allow(
    dead_code,
    reason = "Hooked into live host startup during Wave P7-2 integration"
)]
pub(crate) fn try_forward_to_existing_instance(
    user_data_dir: &Path,
    mode: InstanceMode,
    targets: &[PathTarget],
    diff: Option<&DiffLaunchSpec>,
    wait: bool,
) -> std::io::Result<bool> {
    let lock_path = instance_lock_path(user_data_dir);
    if !lock_path.exists() {
        return Ok(false);
    }
    // Probe the kernel-owned guard before touching loopback TCP so stale lockfiles after
    // forced termination or PID reuse return immediately without burning connect timeout.
    if !is_instance_guard_held(user_data_dir) {
        let _ = fs::remove_file(&lock_path);
        return Ok(false);
    }
    let Ok(raw) = fs::read_to_string(&lock_path) else {
        return Ok(false);
    };
    let Ok(obj) = JsoncParser.parse(&raw) else {
        return Ok(false);
    };
    let Some(lock_mode) = obj.get("mode").and_then(JsonValue::as_str) else {
        return Ok(false);
    };
    // Hard isolation guard: never forward between user and E2E sessions or mismatched profiles.
    if lock_mode != mode.as_str() {
        return Ok(false);
    }
    let expected_key = single_instance_key(user_data_dir, mode);
    if let Some(lock_key) = obj.get("key").and_then(JsonValue::as_str)
        && lock_key != expected_key
    {
        return Ok(false);
    }
    let Some(port) = obj
        .get("port")
        .and_then(JsonValue::as_u64)
        .and_then(|p| u16::try_from(p).ok())
    else {
        return Ok(false);
    };
    let Some(token) = obj.get("token").and_then(JsonValue::as_str) else {
        return Ok(false);
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(30)) else {
        return Ok(false);
    };
    let req = ForwardRequest {
        token: token.to_owned(),
        mode,
        wait,
        targets: targets.to_vec(),
        diff: diff.cloned(),
    };
    let encoded = encode_forward_request(&req);
    stream.write_all(encoded.as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let _ = reader.read_line(&mut line)?;
    if wait {
        // Block until the hosting editor closes the wait channel (GIT_EDITOR semantics).
        let mut rest = String::new();
        let _ = reader.read_line(&mut rest);
    }
    Ok(line.starts_with("OK"))
}

fn escape_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

impl fmt::Display for PathTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.path.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(col) = self.col {
                write!(f, ":{col}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
