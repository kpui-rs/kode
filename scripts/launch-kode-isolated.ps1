# @author kongweiguang
# Canonical isolated GUI launcher for local development, debugging, and E2E runs.
# Always sets --user-data-dir to a temporary profile directory so real user config stays untouched.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Workspace = "",
    [ValidateSet("auto", "gpu", "cpu")][string]$Renderer = "gpu",
    [string]$UserDataDir = "",
    [switch]$Wait
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $Exe)) {
    throw "Executable not found: $Exe"
}

$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path
$createdTempProfile = $false
if ([string]::IsNullOrWhiteSpace($UserDataDir)) {
    $runId = [guid]::NewGuid().ToString("N").Substring(0, 8)
    $UserDataDir = Join-Path ([System.IO.Path]::GetTempPath()) "kode-isolated-$runId"
    $createdTempProfile = $true
}
New-Item -ItemType Directory -Force -Path $UserDataDir | Out-Null

$launchArgs = [System.Collections.Generic.List[string]]::new()
$launchArgs.Add("--renderer")
$launchArgs.Add($Renderer)
$launchArgs.Add("--user-data-dir")
$launchArgs.Add($UserDataDir)
if (-not [string]::IsNullOrWhiteSpace($Workspace)) {
    $launchArgs.Add($Workspace)
}

$prevE2e = $env:KODE_E2E
$env:KODE_E2E = "1"
try {
    $proc = Start-Process -FilePath $resolvedExe -ArgumentList $launchArgs.ToArray() -PassThru
    Write-Output "KODE_ISOLATED_PID=$($proc.Id) USER_DATA_DIR=$UserDataDir TEMP_PROFILE=$createdTempProfile"
    if ($Wait) {
        $proc.WaitForExit()
        exit $proc.ExitCode
    }
} finally {
    if ($null -eq $prevE2e) {
        Remove-Item Env:KODE_E2E -ErrorAction SilentlyContinue
    } else {
        $env:KODE_E2E = $prevE2e
    }
}
