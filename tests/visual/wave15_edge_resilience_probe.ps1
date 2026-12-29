# @author kongweiguang
# Wave 15 live discovery probe B: Git Stash Pop/Apply & live splitter drags.
# Exercises an isolated %TEMP% Cargo+Git fixture to verify:
#   1. Commit panel Stashes (1) -> Pop/Apply stash@{0} -> verify STASH_MARKER_W15
#      returns to disk cleanly (w15-git-stash-pop.png).
#   2. Smooth live drags on Left sidebar splitter, Bottom dock splitter, and
#      Split-Editor center divider -> verify < 50ms ping & intact layout
#      (w15-splitter-drag.png).
#
# Never steals foreground focus, auto-dumps logs\runtime.log, and terminates only
# the PID tree it spawns.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$WindowTimeoutMs = 15000
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:NativePath = Join-Path $PSScriptRoot 'KodeVisualNative.cs'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

if ([string]::IsNullOrWhiteSpace($Exe)) { $Exe = Join-Path $script:RepoRoot 'target\release\kode.exe' }
if (-not (Test-Path -LiteralPath $Exe)) { throw "kode executable not found: $Exe" }
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w15-resilience-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W15ResNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W15ResNative {
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageTimeoutW(
        IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam,
        uint flags, uint timeout, out IntPtr result);
}
"@
}
Add-Type -AssemblyName System.Drawing
if (-not ('KodeVisual.Native' -as [type])) { Add-Type -Path $script:NativePath }
[void][KodeVisual.Native]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$script:Checks = New-Object System.Collections.Generic.List[object]
$script:Pings = New-Object System.Collections.Generic.List[object]
$script:Shots = New-Object System.Collections.Generic.List[object]
$script:RuntimeLogLines = New-Object System.Collections.Generic.List[string]

function Add-Check {
    param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][bool]$Passed, [Parameter(Mandatory)][string]$Detail)
    $s = if ($Passed) { 'PASS' } else { 'FAIL' }
    Write-Host "[CHECK] $s $Name :: $Detail"
    $script:Checks.Add([pscustomobject]@{ Name = $Name; Passed = $Passed; Detail = $Detail })
}

function Ping-Window {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Label, [int]$BudgetMs = 50)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $res = [IntPtr]::Zero
    $ok = [W15ResNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    if (-not $alive) { throw "WINDOW_HUNG at $Label" }
    return $ms
}

function Save-Shot {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName, [int]$WaitMs = 280)
    if ($WaitMs -gt 0) { Start-Sleep -Milliseconds $WaitMs }
    $rect = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $w = [Math]::Max(1, $rect.Right - $rect.Left)
    $h = [Math]::Max(1, $rect.Bottom - $rect.Top)
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $gfx.GetHdc()
    try {
        if (-not [KodeVisual.Native]::PrintWindow($Hwnd, $hdc, 2)) { throw "PrintWindow failed" }
    } finally {
        $gfx.ReleaseHdc($hdc)
        $gfx.Dispose()
    }
    try {
        $path = Join-Path $OutDir $FileName
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $len = (Get-Item -LiteralPath $path).Length
        Write-Host "[SHOT] $FileName ${w}x${h} bytes=$len"
        $script:Shots.Add([pscustomobject]@{ FileName = $FileName; Path = $path; Width = $w; Height = $h; Bytes = $len })
        return $path
    } finally {
        $bmp.Dispose()
    }
}

function Get-UiaElements {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $list = New-Object System.Collections.Generic.List[object]
    for ($i = 0; $i -lt $all.Count; $i++) {
        try {
            $el = $all.Item($i)
            $list.Add([pscustomobject]@{
                Element = $el
                Type    = ($el.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '')
                Name    = [string]$el.Current.Name
                Rect    = $el.Current.BoundingRectangle
            })
        } catch { }
    }
    return $list.ToArray()
}

function Wait-Uia {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][int]$TimeoutMs, [Parameter(Mandatory)][string]$Description, [Parameter(Mandatory)][scriptblock]$Predicate)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $last = @()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $last = @(Get-UiaElements -Hwnd $Hwnd)
        if (& $Predicate $last) { return $last }
        Start-Sleep -Milliseconds 140
    }
    Write-Host "[WAIT_TIMEOUT] $Description after ${TimeoutMs}ms"
    return $last
}

function Find-Uia {
    param([Parameter(Mandatory)][object[]]$Elements, [Parameter(Mandatory)][string]$Type, [Parameter(Mandatory)][string]$Pattern)
    foreach ($el in $Elements) {
        if ($Type -ne '*' -and $el.Type -ne $Type) { continue }
        if ($el.Name -match $Pattern) { return $el }
    }
    return $null
}

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 150)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    if ($Button -eq 'right') {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]::Zero, $lp)
    } elseif ($Button -eq 'double') {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
        Start-Sleep -Milliseconds 35
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0203, [IntPtr]1, $lp)
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    } else {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 170)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Drag-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$X1, [double]$Y1, [double]$X2, [double]$Y2, [int]$Steps = 10)
    $p1 = New-Object KodeVisual.Native+POINT
    $p1.X = [int][Math]::Round($X1); $p1.Y = [int][Math]::Round($Y1)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$p1)
    $p2 = New-Object KodeVisual.Native+POINT
    $p2.X = [int][Math]::Round($X2); $p2.Y = [int][Math]::Round($Y2)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$p2)
    $lp1 = [KodeVisual.Native]::MakeLParam($p1.X, $p1.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp1)
    Start-Sleep -Milliseconds 30
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp1)
    Start-Sleep -Milliseconds 30
    for ($i = 1; $i -le $Steps; $i++) {
        $cx = [int][Math]::Round($p1.X + ($p2.X - $p1.X) * ($i / [double]$Steps))
        $cy = [int][Math]::Round($p1.Y + ($p2.Y - $p1.Y) * ($i / [double]$Steps))
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]1, [KodeVisual.Native]::MakeLParam($cx, $cy))
        Start-Sleep -Milliseconds 20
    }
    $lp2 = [KodeVisual.Native]::MakeLParam($p2.X, $p2.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp2)
    Start-Sleep -Milliseconds 220
}

function Stop-OwnProcessTree {
    param([Parameter(Mandatory)][int]$ProcessId)
    if ($ProcessId -le 0) { return }
    try {
        Get-CimInstance Win32_Process -Filter "ParentProcessId=$ProcessId" -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_.ProcessId -ne $ProcessId) { Stop-Process -Id ([int]$_.ProcessId) -Force -ErrorAction SilentlyContinue }
        }
    } catch { }
    Stop-Process -Id $ProcessId -Force -ErrorAction SilentlyContinue
    $dl = [DateTime]::UtcNow.AddSeconds(3)
    while ([DateTime]::UtcNow -lt $dl) {
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 50
    }
    Start-Sleep -Milliseconds 150
}

function New-ResilienceFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), "[package]`nname = `"kode_w15_res`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    $mainRs = "pub fn value() -> i32 {`n    10`n}`n`nfn main() {`n    println!(`"{}`", value());`n}`n"
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), $mainRs, $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave15 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init resilience fixture' | Out-Null
    # Create a real stash entry with STASH_MARKER_W15
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), ($mainRs + "// STASH_MARKER_W15`n"), $script:Utf8NoBom)
    & git -C $Root stash push -m 'wip: w15_stash_pop_test' | Out-Null
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w15-res-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w15-res-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-ResilienceFixture -Root $fixtureRoot
    New-Item -ItemType Directory -Force -Path $prof, $rec | Out-Null
    $settings = @'
{
  "workbench.themeId": "kode-dark",
  "workbench.theme": "dark",
  "workbench.locale": "en-US",
  "workbench.followSystemTheme": false,
  "editor.fontSize": 14,
  "editor.tabSize": 4,
  "editor.wordWrap": false,
  "editor.lineNumbers": true,
  "editor.minimap": false,
  "terminal.confirmClose": "never",
  "lsp.enabled": false,
  "plugins.autoActivate": false,
  "git.autoRefresh": true
}
'@
    [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $settings, $script:Utf8NoBom)
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
    $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $prof, '--renderer', $Renderer, $fixtureRoot))
    $pidVal = $sp.ProcessId
    $hwnd = [IntPtr]::Zero
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
        if ($null -eq (Get-Process -Id $pidVal -ErrorAction SilentlyContinue)) { throw 'kode exited early' }
        $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$pidVal)
        if ($hwnd -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 50
    }
    if ($hwnd -eq [IntPtr]::Zero) { throw 'main window not found' }
    $dpi = [int][KodeVisual.Native]::GetDpiForWindow($hwnd)
    if ($dpi -le 0) { $dpi = 96 }
    $scale = $dpi / 96.0
    [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round(1280 * $scale), [int][Math]::Round(820 * $scale), 0x0016)
    Start-Sleep -Milliseconds 1800
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)

    # ===== 1. Git Stash Pop / Apply =====
    Write-Host '=== 1. Git Stash Pop / Apply ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $cmBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Commit$'
    if ($null -ne $cmBtn) { Click-Element -Hwnd $hwnd -El $cmBtn -SettleMs 420 }
    $elsCm = Wait-Uia -Hwnd $hwnd -TimeoutMs 3500 -Description 'Stashes accordion' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'Stashes')
    }
    $stashAcc = Find-Uia -Elements $elsCm -Type '*' -Pattern 'Stashes'
    if ($null -ne $stashAcc) { Click-Element -Hwnd $hwnd -El $stashAcc -SettleMs 360 }
    $elsSt = @(Get-UiaElements -Hwnd $hwnd)
    $popDirect = Find-Uia -Elements $elsSt -Type 'Button' -Pattern '^Pop stash@\{0\}$'
    $stashRow = $elsSt | Where-Object { $_.Name -match 'w15_stash_pop_test|stash@\{0\}' } | Select-Object -First 1
    $popOk = $false
    $popActionFound = ($null -ne $popDirect)
    if ($null -ne $popDirect) {
        Click-Element -Hwnd $hwnd -El $popDirect -SettleMs 500
    } elseif ($null -ne $stashRow) {
        Click-Element -Hwnd $hwnd -El $stashRow -Button 'right' -SettleMs 320
        $elsMenu = @(Get-UiaElements -Hwnd $hwnd)
        $popBtn = Find-Uia -Elements $elsMenu -Type '*' -Pattern '^(Pop|Apply|Pop Stash|Apply Stash)'
        if ($null -ne $popBtn) {
            $popActionFound = $true
            Click-Element -Hwnd $hwnd -El $popBtn -SettleMs 600
        }
    }
    $pollSw = [System.Diagnostics.Stopwatch]::StartNew()
    $mainText = [System.IO.File]::ReadAllText((Join-Path $fixtureRoot 'src\main.rs'))
    $popOk = $mainText.Contains('STASH_MARKER_W15')
    while (-not $popOk -and $pollSw.ElapsedMilliseconds -lt 2000) {
        Start-Sleep -Milliseconds 150
        $mainText = [System.IO.File]::ReadAllText((Join-Path $fixtureRoot 'src\main.rs'))
        $popOk = $mainText.Contains('STASH_MARKER_W15')
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w15-git-stash-pop.png' -WaitMs 260)
    $stashPing = Ping-Window -Hwnd $hwnd -Label 'stash-pop' -BudgetMs 50
    Add-Check -Name 'w15-git-stash-pop' -Passed ($popActionFound -and $popOk -and $stashPing -le 50) `
        -Detail "rowFound=$($null -ne $stashRow) popActionFound=$popActionFound popOk=$popOk pingMs=$stashPing"

    # ===== 2. Live Splitter Drags (Left sidebar, Bottom dock, Split Editor) =====
    Write-Host '=== 2. Live Splitter Drags ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $projBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Project$'
    if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 300 }
    # Open main.rs and split right
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $mRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs$'
    if ($null -eq $mRow) {
        $src = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$'
        if ($null -ne $src) { Click-Element -Hwnd $hwnd -El $src -Button 'double' -SettleMs 300 }
        $els = @(Get-UiaElements -Hwnd $hwnd)
        $mRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs$'
    }
    if ($null -ne $mRow) { Click-Element -Hwnd $hwnd -El $mRow -Button 'double' -SettleMs 350 }
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $mTab = Find-Uia -Elements $els -Type 'TabItem' -Pattern 'main\.rs'
    if ($null -ne $mTab) {
        Click-Element -Hwnd $hwnd -El $mTab -Button 'right' -SettleMs 260
        $elsM = @(Get-UiaElements -Hwnd $hwnd)
        $spItem = Find-Uia -Elements $elsM -Type 'MenuItem' -Pattern '^Split Right$'
        if ($null -ne $spItem) { Click-Element -Hwnd $hwnd -El $spItem -SettleMs 360 }
    }
    # Open bottom Git panel so bottom splitter is active
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Git$'
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 420 }

    # Drag left sidebar splitter right by +60px
    Drag-Screen -Hwnd $hwnd -X1 ($wr.Left + 308 * $scale) -Y1 ($wr.Top + 260 * $scale) -X2 ($wr.Left + 368 * $scale) -Y2 ($wr.Top + 260 * $scale) -Steps 10
    $pLeft = Ping-Window -Hwnd $hwnd -Label 'drag-left-splitter' -BudgetMs 50

    # Drag bottom dock splitter up by -70px
    Drag-Screen -Hwnd $hwnd -X1 ($wr.Left + 640 * $scale) -Y1 ($wr.Bottom - 260 * $scale) -X2 ($wr.Left + 640 * $scale) -Y2 ($wr.Bottom - 330 * $scale) -Steps 10
    $pBot = Ping-Window -Hwnd $hwnd -Label 'drag-bottom-splitter' -BudgetMs 50

    # Drag center split-editor divider left by -60px
    Drag-Screen -Hwnd $hwnd -X1 ($wr.Left + 824 * $scale) -Y1 ($wr.Top + 220 * $scale) -X2 ($wr.Left + 764 * $scale) -Y2 ($wr.Top + 220 * $scale) -Steps 10
    $pMid = Ping-Window -Hwnd $hwnd -Label 'drag-split-editor' -BudgetMs 50

    [void](Save-Shot -Hwnd $hwnd -FileName 'w15-splitter-drag.png' -WaitMs 280)
    Add-Check -Name 'w15-splitter-drags-responsive' -Passed ($pLeft -le 50 -and $pBot -le 50 -and $pMid -le 50) `
        -Detail "pLeft=${pLeft}ms pBot=${pBot}ms pMid=${pMid}ms"
} finally {
    if ($pidVal -gt 0) { Stop-OwnProcessTree -ProcessId $pidVal }
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    $rtLog = Join-Path $prof 'logs\runtime.log'
    if (Test-Path -LiteralPath $rtLog) {
        Get-Content -LiteralPath $rtLog | ForEach-Object {
            if (-not [string]::IsNullOrWhiteSpace($_)) { $script:RuntimeLogLines.Add($_) }
        }
    }
    $failedCount = @($script:Checks | Where-Object { -not $_.Passed }).Count
    $maxPing = if ($script:Pings.Count -gt 0) { ($script:Pings | ForEach-Object { $_.LatencyMs } | Measure-Object -Maximum).Maximum } else { 0 }
    $manifest = [pscustomobject]@{
        Timestamp       = [DateTime]::UtcNow.ToString('o')
        Exe             = $resolvedExe
        ExeSha256       = $exeHash
        TotalChecks     = $script:Checks.Count
        FailedChecks    = $failedCount
        MaxPingMs       = $maxPing
        RuntimeLogLines = $script:RuntimeLogLines.ToArray()
        Checks          = $script:Checks.ToArray()
        Pings           = $script:Pings.ToArray()
        Shots           = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir 'wave15-resilience-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    foreach ($d in @($fixtureRoot, $prof)) {
        if ($d -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
