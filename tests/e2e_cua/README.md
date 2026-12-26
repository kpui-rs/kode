<!-- @author kongweiguang -->

# Kode Repeatable `cua-driver` E2E Test Harness (`tests/e2e_cua/`)

Implements the Phase 6 specification ([e2e-cua-driver-suite-spec.md](../../../../.updeng/docs/design/e2e-cua-driver-suite-spec.md)) for Windows 11 across both `--renderer gpu` and `--renderer cpu`.

## Quick Start

```powershell
# Run full gpu + cpu matrix against a built kode.exe
pwsh tests/e2e_cua/run-e2e.ps1 -Exe c:\kong\personal-projects\kpui\code\.target-p5w1\release\kode.exe

# Run selected cases on gpu only and fail if E2E-07 foreground SendInput is unavailable
pwsh tests/e2e_cua/run-e2e.ps1 -Exe <path\to\kode.exe> -Backend gpu -Cases E2E-01,E2E-02,E2E-07,E2E-11 -RequireForeground

# Custom report directory (defaults to %TEMP%\kode-e2e-<run_id>\report)
pwsh tests/e2e_cua/run-e2e.ps1 -Exe <path\to\kode.exe> -OutDir <report_dir>

# One-click foreground Microsoft Pinyin IME (IM-01..08, GT-05) + MS-01 + E2E-07 sweep
# Cleanly prints SKIP(locked) and exits 0 if the desktop is locked; restores IME/cursor on exit.
pwsh tests/e2e_cua/ime_foreground.ps1 -Exe <path\to\kode.exe> -Backend gpu
```

## Mandatory Safety Guarantees

1. **Strict own-PID teardown**: tracks every spawned process ID explicitly and terminates only those exact PIDs (`Stop-Process -Id $ownPid -Force`). Never executes `taskkill /im kode.exe` or `Stop-Process -Name kode`. Asserts `own_pids_alive_after: []`.
2. **Scratch isolation (`--user-data-dir`)**: every case runs inside `%TEMP%\kode-e2e-<run_id>\<case>\` with its own minimal workspace, scratch `git init` repository, and isolated `--user-data-dir`. Real repositories and user directories are never mutated.
3. **Real config `mtime` unchanged gate**: snapshots `LastWriteTimeUtc` and byte length of `%APPDATA%\kode` (and every file inside it) before and after the run. Any change marks `real_config_mtime_unchanged: false` and forces a non-zero exit code.

## `E2E-07` Foreground `SendInput` `Ctrl+Z` Contract

- `PASS`: foreground focus acquired, `SendInput` delivered, `Ctrl+Z` performed Undo with zero `'z'` / `0x1A` residue.
- `FAIL`: foreground input was delivered, but the buffer/UI did not match expected Undo outcome.
- `SKIP` (`reason: "foreground_unavailable"`): OS refused foreground focus or desktop is locked/non-interactive. `SKIP` is **never** folded into `PASS`. Pass `-RequireForeground` on an unlocked interactive desktop to treat `SKIP` as failure.

## Output Layout

- `<OutDir>/report.json`: machine-readable summary (`kpui_rev`, `kode_rev`, `kode_exe_bytes`, `renderer`, `user_data_dir`, `real_config_mtime_unchanged`, `startup_cold_ms`, `startup_warm_ms`, `uia_cold_ms`, `uia_warm_ms`, `en_us_uia_cjk_leaks`, `perf_budget_table` per backend, `summary`, `cases[]`, `own_pids_alive_after[]`, `uncovered_scope[]`).
- `<OutDir>/screenshots/<case_id>-<backend>-<locale>.png`: visual checkpoints.

## Extended Phase 6 Cases

- `E2E-04`: asserts live external file creation appears in Explorer (`FAIL` if missed).
- `E2E-05`: asserts `large_100k.txt` opens in `< 500 ms`.
- `E2E-12`: checks `grammars/rust.dll` live AST highlighting (`Rust`) and isolated missing-grammar fallback (`Rust · Fallback`).
- `E2E-13`: checks steady-state idle CPU (`< 2.0%` over `5s`) and keyboard-only `Tab`/`Escape` responsiveness.

## Uncovered Scope

- Live screen reader speech output (NVDA / Narrator).
- Cross-monitor mixed-DPI live window dragging.
- Interactive OS modal file-picker dialogs.
