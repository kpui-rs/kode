# @author kongweiguang
# Compiles upstream tree-sitter grammar crates (including Java, JavaScript/JSX, TSX, and C++)
# from the Cargo registry cache into external Helix-style grammars/<lang>.dll packs and syncs
# both target\release and target\debug layouts beside kode.exe.
param(
    [string]$OutDir = "target\release\grammars",
    [string]$QueriesOutDir = "",
    [string]$RegistrySrc = (Get-ChildItem "$env:USERPROFILE\.cargo\registry\src" -Directory -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName),
    [string[]]$Only = @(),
    [switch]$SyncDebug = $true,
    [switch]$SyncOnly = $false
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$queriesSrc = Join-Path $repoRoot "apps\kode\assets\queries"

function Sync-GrammarDir {
    param(
        [string]$SourceGrammars,
        [string]$DestGrammars,
        [string]$DestQueries
    )
    if (Test-Path $SourceGrammars) {
        $dlls = Get-ChildItem -Path $SourceGrammars -Filter "*.dll" -ErrorAction SilentlyContinue
        if ($dlls.Count -gt 0) {
            New-Item -ItemType Directory -Force -Path $DestGrammars | Out-Null
            Copy-Item -Force -Path (Join-Path $SourceGrammars "*.dll") -Destination $DestGrammars
            Write-Host "Synced $($dlls.Count) grammar DLL(s) -> $DestGrammars"
        }
    }
    if (Test-Path $queriesSrc) {
        New-Item -ItemType Directory -Force -Path $DestQueries | Out-Null
        Copy-Item -Recurse -Force (Join-Path $queriesSrc "*") $DestQueries
        Write-Host "Synced .scm query bundles -> $DestQueries"
    }
}

if ($SyncOnly) {
    $releaseGrammars = Join-Path $repoRoot "target\release\grammars"
    $debugGrammars = Join-Path $repoRoot "target\debug\grammars"
    Sync-GrammarDir -SourceGrammars $releaseGrammars -DestGrammars $debugGrammars -DestQueries (Join-Path $repoRoot "target\debug\queries")
    Sync-GrammarDir -SourceGrammars $debugGrammars -DestGrammars $releaseGrammars -DestQueries (Join-Path $repoRoot "target\release\queries")
    Write-Host "SyncOnly completed."
    exit 0
}

if (-not $RegistrySrc -or -not (Test-Path $RegistrySrc)) {
    throw "Cargo registry src directory not found: $RegistrySrc"
}

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) {
    throw "vswhere.exe not found; Visual Studio C++ Build Tools are required."
}
$vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$vcvars = Join-Path $vsPath "VC\Auxiliary\Build\vcvars64.bat"
if (-not (Test-Path $vcvars)) {
    throw "vcvars64.bat not found at $vcvars"
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$absOut = (Resolve-Path $OutDir).Path

$jsCrate = if (Test-Path (Join-Path $RegistrySrc "tree-sitter-javascript-0.25.0")) {
    "tree-sitter-javascript-0.25.0"
} else {
    "tree-sitter-javascript-0.23.1"
}

$grammars = @(
    @{ Lang = "rust";       Crate = "tree-sitter-rust-0.24.2";       Sub = "";                      Export = "tree_sitter_rust";       Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "toml";       Crate = "adot-tree-sitter-toml-0.1.0";   Sub = "";                      Export = "tree_sitter_toml";       Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "json";       Crate = "tree-sitter-json-0.24.8";       Sub = "";                      Export = "tree_sitter_json";       Files = @("src\parser.c") },
    @{ Lang = "markdown";   Crate = "tree-sitter-md-0.5.3";          Sub = "tree-sitter-markdown";  Export = "tree_sitter_markdown";   Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "typescript"; Crate = "tree-sitter-typescript-0.23.2"; Sub = "typescript";            Export = "tree_sitter_typescript"; Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "tsx";        Crate = "tree-sitter-typescript-0.23.2"; Sub = "tsx";                   Export = "tree_sitter_tsx";        Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "javascript"; Crate = $jsCrate;                        Sub = "";                      Export = "tree_sitter_javascript"; Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "python";     Crate = "tree-sitter-python-0.25.0";     Sub = "";                      Export = "tree_sitter_python";     Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "java";       Crate = "tree-sitter-java-0.23.5";       Sub = "";                      Export = "tree_sitter_java";       Files = @("src\parser.c") },
    @{ Lang = "c";          Crate = "tree-sitter-c-0.24.2";          Sub = "";                      Export = "tree_sitter_c";          Files = @("src\parser.c") },
    @{ Lang = "cpp";        Crate = "tree-sitter-cpp-0.23.4";        Sub = "";                      Export = "tree_sitter_cpp";        Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "bash";       Crate = "tree-sitter-bash-0.25.1";       Sub = "";                      Export = "tree_sitter_bash";       Files = @("src\parser.c", "src\scanner.c") },
    @{ Lang = "yaml";       Crate = "tree-sitter-yaml-0.7.2";        Sub = "";                      Export = "tree_sitter_yaml";       Files = @("src\parser.c", "src\scanner.c", "src\schema.core.c", "src\schema.json.c", "src\schema.legacy.c") },
    @{ Lang = "html";       Crate = "tree-sitter-html-0.23.2";       Sub = "";                      Export = "tree_sitter_html";       Files = @("src\parser.c", "src\scanner.c") }
)

if ($Only.Count -gt 0) {
    $onlyItems = @($Only | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
    $grammars = $grammars | Where-Object { $onlyItems -contains $_.Lang }
}

$objDir = Join-Path $absOut "_obj"
New-Item -ItemType Directory -Force -Path $objDir | Out-Null

foreach ($g in $grammars) {
    $base = Join-Path $RegistrySrc $g.Crate
    if ($g.Sub) { $base = Join-Path $base $g.Sub }
    if (-not (Test-Path $base)) {
        throw "Grammar crate source missing: $base"
    }
    $srcDir = Join-Path $base "src"
    $sources = ($g.Files | ForEach-Object { "`"$(Join-Path $base $_)`"" }) -join " "
    $dllOut = Join-Path $absOut "$($g.Lang).dll"
    $langObj = Join-Path $objDir $g.Lang
    New-Item -ItemType Directory -Force -Path $langObj | Out-Null
    $cmd = "call `"$vcvars`" >nul && cl.exe /nologo /LD /O2 /MD /I`"$srcDir`" /Fo`"$langObj\\`" $sources /link /EXPORT:$($g.Export) /OUT:`"$dllOut`" /IMPLIB:`"$langObj\$($g.Lang).lib`""
    Write-Host "Building $($g.Lang).dll ..."
    cmd.exe /c $cmd
    if ($LASTEXITCODE -ne 0) {
        throw "Failed building $($g.Lang).dll (exit=$LASTEXITCODE)"
    }
    $size = (Get-Item $dllOut).Length
    Write-Host ("  OK {0}.dll ({1:N0} bytes)" -f $g.Lang, $size)
}

Remove-Item -Recurse -Force $objDir -ErrorAction SilentlyContinue

if (-not $QueriesOutDir) {
    $QueriesOutDir = Join-Path (Split-Path -Parent $absOut) "queries"
}
if (Test-Path $queriesSrc) {
    New-Item -ItemType Directory -Force -Path $QueriesOutDir | Out-Null
    Copy-Item -Recurse -Force (Join-Path $queriesSrc "*") $QueriesOutDir
    Write-Host "Copied external .scm query bundles to $QueriesOutDir"
}

if ($SyncDebug) {
    $debugGrammars = Join-Path $repoRoot "target\debug\grammars"
    $debugQueries = Join-Path $repoRoot "target\debug\queries"
    if ($debugGrammars -ne $absOut) {
        Sync-GrammarDir -SourceGrammars $absOut -DestGrammars $debugGrammars -DestQueries $debugQueries
    }
}

Write-Host "All $($grammars.Count) grammar DLL(s) built in $absOut"
