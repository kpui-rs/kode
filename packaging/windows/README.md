<!-- @author kongweiguang -->
# Windows Packaging & Authenticode Signing

All manifests share canonical version `0.1.0` (`0.1.0.0` for MSI/MSIX) and canonical AppUserModelID **`Kode.Editor`**.

## 1. Portable ZIP (Verified Dry-Run)

```powershell
pwsh packaging/windows/build-portable-zip.ps1 `
  -ReleaseDir target\release `
  -OutputZip dist\kode-x64-portable.zip `
  -Version 0.1.0
```

Expected archive layout (`31` entries):
- `kode.exe`
- `grammars/*.dll` (`10` grammars)
- `queries/**/*.scm` (`17` query files)
- `LICENSE` (`GPL-3.0-or-later`)
- `NOTICE`
- `portable.flag` (`version=0.1.0`)

Verify archive integrity and compute SHA-256 for `winget-manifest.yaml`:

```powershell
Get-FileHash dist\kode-x64-portable.zip -Algorithm SHA256
```

## 2. Authenticode Code Signing

Sign `kode.exe` (and any generated `.msi` / `.msix`) using a SHA-256 RFC 3161 timestamp before publishing:

```powershell
signtool sign /fd SHA256 `
  /tr http://timestamp.digicert.com /td SHA256 `
  /f "$env:KODE_SIGN_PFX" /p "$env:KODE_SIGN_PFX_PASS" `
  target\release\kode.exe

signtool verify /pa /all target\release\kode.exe
```

## 3. WiX v4 MSI Installer (`kode.wxs`)

```powershell
wix build packaging\windows\kode.wxs `
  -o dist\kode-x64.msi `
  -arch x64
```

*Note*: Ensure `grammars\` and `queries\` are staged alongside `kode.exe` via WiX `<Files>` harvesting before shipping a full MSI installer.

## 4. MSIX Package (`AppxManifest.xml`)

```powershell
MakeAppx.exe pack /d dist\msix-stage /p dist\kode-x64.msix
```

Ensure `Assets\StoreLogo.png`, `Assets\Square150x150Logo.png`, and `Assets\Square44x44Logo.png` are present in `dist\msix-stage`.

## 5. Winget Manifest (`winget-manifest.yaml`)

Replace `REPLACE_WITH_RELEASE_SHA256` with the uppercase SHA-256 from step 1 and validate with:

```powershell
winget validate packaging\windows\winget-manifest.yaml
```
