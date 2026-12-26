# @author kongweiguang
# Builds a self-contained portable Windows ZIP bundle for Kode (kode.exe + grammars + queries + LICENSE + NOTICE).
param(
    [Parameter(Mandatory = $true)]
    [string]$ReleaseDir,
    [Parameter(Mandatory = $true)]
    [string]$OutputZip,
    [string]$Version = "0.1.0"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$exe = Join-Path $ReleaseDir "kode.exe"
if (-not (Test-Path -LiteralPath $exe)) {
    throw "Missing release binary: $exe"
}

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("kode-portable-" + [System.Guid]::NewGuid().ToString("N"))
try {
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage "kode.exe")
    foreach ($dirName in @("grammars", "queries")) {
        $src = Join-Path $ReleaseDir $dirName
        if (Test-Path -LiteralPath $src) {
            Copy-Item -LiteralPath $src -Destination (Join-Path $stage $dirName) -Recurse
        }
    }
    $repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
    foreach ($meta in @("LICENSE", "NOTICE")) {
        $src = Join-Path $repoRoot $meta
        if (Test-Path -LiteralPath $src) {
            Copy-Item -LiteralPath $src -Destination (Join-Path $stage $meta)
        }
    }
    Set-Content -LiteralPath (Join-Path $stage "portable.flag") -Value "version=$Version" -Encoding UTF8
    $outParent = Split-Path -Parent $OutputZip
    if ($outParent -and -not (Test-Path -LiteralPath $outParent)) {
        New-Item -ItemType Directory -Path $outParent -Force | Out-Null
    }
    if (Test-Path -LiteralPath $OutputZip) {
        Remove-Item -LiteralPath $OutputZip -Force
    }
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $OutputZip -CompressionLevel Optimal
    Write-Output "Created portable bundle: $OutputZip"
}
finally {
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
