<!-- @author kongweiguang -->
# Kode Release Checklist

## 1. Compatibility & Licensing
- Pin `KPUI_COMPAT_REF` and `.github/workflows/ci.yml` to the exact 40-char `code/kpui` commit SHA.
- Confirm root `LICENSE` is `GPL-3.0-or-later` (`code/kode`) and `Apache-2.0` (`code/kpui`), and `NOTICE` is included in release archives.
- Confirm zero `serde_json` dependency inside `apps/kode` and zero GPL code inside `code/kpui`.

## 2. Automated Quality & Policy Gates
```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
kpui_bench --check-policy --profile kode --strict-hardcoding
```
- Require `0` warnings, `0` failures, `max_rs_lines <= 500`, zero `mod.rs`, `error_count == 0`.

## 3. Performance Baseline & Soak Guards (`tests/perf/baseline.json`)
- Compare startup (`< 300ms`), idle CPU (`< 1.0%`), 2k-line typing `p99` (`< 16.0ms` in `--release`), and report-only binary size (`8.813 MiB` at `8ec427a6`).
- Run isolated E2E (`tests/e2e_cua/run-e2e.ps1 -Backend both`) and `tests/perf/soak_and_100k.ps1` with `--user-data-dir <temp>` and `KODE_E2E=1`.
- Never touch real `%APPDATA%\kode` during verification.

## 4. Cross-Platform Crate Isolation (`EX-K03 / EX-K04`)
Verify core non-OS crates stay strictly free of `windows*` dependencies:
```powershell
foreach ($pkg in 'kpui_text_portable','kpui_types','kpui_style','kpui_layout','kpui_scene','kpui_platform') {
  cargo tree -p $pkg -e normal --prefix none
}
```
Verified clean (`0` `windows*` edges) at `kpui 73f64287`.

## 5. Windows Packaging & Signing
Follow [packaging/windows/README.md](../packaging/windows/README.md) to build the portable ZIP (`31` entries: `kode.exe`, `10` `grammars/*.dll`, `17` `queries/**/*.scm`, `LICENSE`, `NOTICE`, `portable.flag`), sign binaries with Authenticode (`signtool`), validate WiX/MSIX manifests (`Kode.Editor` AUMID), and stamp the final SHA-256 into `winget-manifest.yaml`.
