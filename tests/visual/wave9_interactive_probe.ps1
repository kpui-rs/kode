# @author kongweiguang
# Wave 9 real-world daily-driver interactive depth probe.
# Executes 3 live end-to-end user journeys inside an isolated %TEMP% 2-sub-repo
# fixture and isolated --user-data-dir / KODE_RECOVERY_ROOT:
#   1. Git E2E: stage checkbox -> Commit (1), auto-Staged Diff with real hunks,
#      real commit on disk (verified via git log), live Git Log update &
#      repo-beta switching inside the Repositories pane.
#   2. Settings LSP & Formatting: toggle master LSP ON (non-blocking probe wake,
#      live master status != Disabled) and verify Formatting status badges.
#   3. Explorer, Tabs, Find in Files & Terminal: New File -> F2 rename -> Copy Path
#      (clipboard check), tab right-click MenuItem + middle-click close,
#      Ctrl+Shift+F modal isolation & auto-focused typing, and Terminal execution.
#
# Never steals foreground focus, auto-dumps logs\runtime.log, and terminates only
# the PID tree it spawns.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$WindowTimeoutMs = 15000,
    [int]$PingBudgetMs = 50
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:NativePath = Join-Path $PSScriptRoot 'KodeVisualNative.cs'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

if ([string]::IsNullOrWhiteSpace($Exe)) {
    $Exe = Join-Path $script:RepoRoot 'target\release\kode.exe'
}
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "kode executable not found: $Exe"
}
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w9-probe-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W9ProbeNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W9ProbeNative {
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageTimeoutW(
        IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam,
        uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")]
    public static extern uint MapVirtualKeyW(uint uCode, uint uMapType);
    public static IntPtr KeyLParam(uint vk, bool up) {
        uint sc = MapVirtualKeyW(vk, 0);
        uint lp = 1u | (sc << 16);
        if (up) lp |= 0xC0000000u;
        return (IntPtr)unchecked((int)lp);
    }
}
"@
}
Add-Type -AssemblyName System.Drawing
if (-not ('KodeVisual.Native' -as [type])) {
    Add-Type -Path $script:NativePath
}
[void][KodeVisual.Native]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$script:Checks = New-Object System.Collections.Generic.List[object]
$script:Pings = New-Object System.Collections.Generic.List[object]
$script:Shots = New-Object System.Collections.Generic.List[object]
$script:Notes = New-Object System.Collections.Generic.List[string]
$script:RuntimeLogLines = New-Object System.Collections.Generic.List[string]

function Add-Check {
    param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][bool]$Passed, [Parameter(Mandatory)][string]$Detail)
    $status = if ($Passed) { 'PASS' } else { 'FAIL' }
    Write-Host "[CHECK] $status $Name :: $Detail"
    $script:Checks.Add([pscustomobject]@{ Name = $Name; Passed = $Passed; Detail = $Detail })
}

function Ping-Window {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Label, [int]$BudgetMs = 50)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $res = [IntPtr]::Zero
    $ok = [W9ProbeNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    Write-Host "[PING] $Label ok=$alive latency=${ms}ms budget=${BudgetMs}ms"
    if (-not $alive) { throw "WINDOW_HUNG at $Label (WM_NULL timed out after ${ms}ms)" }
    return $ms
}

function Save-Shot {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName, [int]$WaitMs = 260)
    if ($WaitMs -gt 0) { Start-Sleep -Milliseconds $WaitMs }
    $rect = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $w = [Math]::Max(1, $rect.Right - $rect.Left)
    $h = [Math]::Max(1, $rect.Bottom - $rect.Top)
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $gfx.GetHdc()
    try {
        if (-not [KodeVisual.Native]::PrintWindow($Hwnd, $hdc, 2)) {
            throw "PrintWindow failed for HWND $Hwnd"
        }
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

function Get-UiaValue {
    param([Parameter(Mandatory)]$AutomationEl)
    try {
        $vp = $AutomationEl.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        if ($null -ne $vp) { return [string]$vp.Current.Value }
    } catch { }
    return ''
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
                Value   = Get-UiaValue -AutomationEl $el
                Rect    = $el.Current.BoundingRectangle
            })
        } catch { }
    }
    return $list.ToArray()
}

function Wait-Uia {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][int]$TimeoutMs,
        [Parameter(Mandatory)][string]$Description,
        [Parameter(Mandatory)][scriptblock]$Predicate
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $last = @()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $last = @(Get-UiaElements -Hwnd $Hwnd)
        if (& $Predicate $last) { return $last }
        Start-Sleep -Milliseconds 120
    }
    Write-Host "[WAIT_TIMEOUT] $Description after ${TimeoutMs}ms"
    return $last
}

function Find-Uia {
    param(
        [Parameter(Mandatory)][object[]]$Elements,
        [Parameter(Mandatory)][string]$Type,
        [Parameter(Mandatory)][string]$Pattern,
        [switch]$Exact
    )
    foreach ($el in $Elements) {
        if ($Type -ne '*' -and $el.Type -ne $Type) { continue }
        if ($Exact) {
            if ($el.Name -eq $Pattern) { return $el }
        } else {
            if ($el.Name -match $Pattern) { return $el }
        }
    }
    return $null
}

function Click-Screen {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [double]$ScreenX,
        [double]$ScreenY,
        [ValidateSet('left', 'right', 'middle', 'double')][string]$Button = 'left',
        [int]$SettleMs = 110
    )
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX)
    $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    switch ($Button) {
        'right' {
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lp)
            Start-Sleep -Milliseconds 25
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]::Zero, $lp)
        }
        'middle' {
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0207, [IntPtr]0x0010, $lp)
            Start-Sleep -Milliseconds 25
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0208, [IntPtr]::Zero, $lp)
        }
        'double' {
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
            Start-Sleep -Milliseconds 35
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0203, [IntPtr]1, $lp)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
        }
        default {
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
            Start-Sleep -Milliseconds 25
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
        }
    }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$El,
        [ValidateSet('left', 'right', 'middle', 'double')][string]$Button = 'left',
        [double]$OffsetX = -1,
        [int]$SettleMs = 110
    )
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) {
        throw "UIA element has empty bounds: $($El.Type):$($El.Name)"
    }
    $sx = if ($OffsetX -ge 0) { $r.Left + $OffsetX } else { $r.Left + $r.Width / 2.0 }
    Click-Screen -Hwnd $Hwnd -ScreenX $sx -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W9ProbeNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W9ProbeNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W9ProbeNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W9ProbeNative]::KeyLParam(0x10, $false)) }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W9ProbeNative]::KeyLParam(0x12, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 60
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W9ProbeNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W9ProbeNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W9ProbeNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 140
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 14
    }
    Start-Sleep -Milliseconds 150
}

function Clear-Hover {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$Wr, [double]$Scale)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($Wr.Left + ($Wr.Right - $Wr.Left) * 0.62)
    $pt.Y = [int][Math]::Round($Wr.Top + 16 * $Scale)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y))
    Start-Sleep -Milliseconds 120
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
    $deadline = [DateTime]::UtcNow.AddSeconds(3)
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 50
    }
    Start-Sleep -Milliseconds 150
}

function Find-RepoAlphaInExplorer {
    param([Parameter(Mandatory)][object[]]$Elements, [double]$LeftLimit = 99999.0)
    $hit = $Elements | Where-Object {
        ($_.Type -in @('TreeItem', 'Button')) -and
        $_.Name -eq 'repo-alpha' -and
        ($_.Rect.IsEmpty -or $_.Rect.Left -lt $LeftLimit)
    } | Select-Object -First 1
    return $hit
}

function Ensure-ProjectExplorerOpen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$LeftLimit = 99999.0)
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $alpha = Find-RepoAlphaInExplorer -Elements $els -LeftLimit $LeftLimit
    if ($null -ne $alpha) {
        Write-Host "[EXPLORER] repo-alpha visible type=$($alpha.Type) rect=$($alpha.Rect)"
        return $els
    }
    $projBtn = Find-Uia -Elements $els -Type 'Button' -Pattern 'Project' -Exact
    if ($null -ne $projBtn) {
        Click-Element -Hwnd $Hwnd -El $projBtn -SettleMs 360
        $els = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'Project explorer repo-alpha visible' -Predicate {
            param($e)
            $null -ne (Find-RepoAlphaInExplorer -Elements $e -LeftLimit $LeftLimit)
        }
        $alphaAfter = Find-RepoAlphaInExplorer -Elements $els -LeftLimit $LeftLimit
        if ($null -ne $alphaAfter) {
            Write-Host "[EXPLORER] repo-alpha opened type=$($alphaAfter.Type) rect=$($alphaAfter.Rect)"
        } else {
            $leftDump = ($els | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -lt $LeftLimit -and $_.Name } | Select-Object -First 10 | ForEach-Object { "$($_.Type):$($_.Name)" }) -join ' | '
            Write-Host "[EXPLORER] repo-alpha NOT FOUND; left-pane sample: $leftDump"
        }
    }
    return $els
}

function New-Wave9Fixture {
    param([Parameter(Mandatory)][string]$Root)
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    $specs = @(
        @{
            Dir = 'repo-alpha'
            Files = @(
                @{ Name = 'clean_alpha.rs'; Init = "pub fn clean_alpha() -> i32 { 1 }`n"; Mod = $null },
                @{ Name = 'modified_alpha.rs'; Init = "pub fn modified_alpha() -> i32 {`n    let v = 1;`n    v`n}`n"; Mod = "pub fn modified_alpha() -> i32 {`n    let v = 42;`n    v + 1`n}`n" }
            )
            Untracked = @{ Name = 'untracked_alpha.rs'; Body = "pub fn untracked_alpha() {}`n" }
        },
        @{
            Dir = 'repo-beta'
            Files = @(
                @{ Name = 'clean_beta.ts'; Init = "export const cleanBeta = 1;`n"; Mod = $null },
                @{ Name = 'modified_beta.ts'; Init = "export const modifiedBeta = 1;`n"; Mod = "export const modifiedBeta = 99;`n" }
            )
            Untracked = @{ Name = 'untracked_beta.md'; Body = "# Untracked Beta Notes`n" }
        }
    )
    foreach ($s in $specs) {
        $rp = Join-Path $Root $s.Dir
        New-Item -ItemType Directory -Force -Path $rp | Out-Null
        & git -C $rp init -b main | Out-Null
        & git -C $rp config user.name 'Wave9 Probe' | Out-Null
        & git -C $rp config user.email 'probe@kode.invalid' | Out-Null
        & git -C $rp config core.autocrlf false | Out-Null
        foreach ($f in $s.Files) {
            [System.IO.File]::WriteAllText((Join-Path $rp $f.Name), $f.Init, $script:Utf8NoBom)
        }
        & git -C $rp add -A | Out-Null
        & git -C $rp commit -m "chore: init $($s.Dir)" | Out-Null
        foreach ($f in $s.Files) {
            if ($null -ne $f.Mod) {
                [System.IO.File]::WriteAllText((Join-Path $rp $f.Name), $f.Mod, $script:Utf8NoBom)
            }
        }
        [System.IO.File]::WriteAllText((Join-Path $rp $s.Untracked.Name), $s.Untracked.Body, $script:Utf8NoBom)
    }
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w9-fixture-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w9-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-Wave9Fixture -Root $fixtureRoot
    $repoAlpha = Join-Path $fixtureRoot 'repo-alpha'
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
    Start-Sleep -Milliseconds 2000
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
    Write-Host "[WINDOW] hwnd=$hwnd dpi=$dpi scale=$scale size=$($wr.Right - $wr.Left)x$($wr.Bottom - $wr.Top)"
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)

    # ==========================================================================
    # JOURNEY 1 — Real Git End-to-End Flow
    # ==========================================================================
    Write-Host '=== JOURNEY 1: Real Git E2E ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $commitBtnRail = Find-Uia -Elements $els -Type 'Button' -Pattern 'Commit' -Exact
    if ($null -ne $commitBtnRail) { Click-Element -Hwnd $hwnd -El $commitBtnRail -SettleMs 420 }
    $elsCm = Wait-Uia -Hwnd $hwnd -TimeoutMs 5000 -Description 'Commit panel dirty files' -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'modified_alpha\.rs')
    }
    $modRow = Find-Uia -Elements $elsCm -Type 'TreeItem' -Pattern 'modified_alpha\.rs'
    if ($null -eq $modRow) { $modRow = Find-Uia -Elements $elsCm -Type 'Button' -Pattern 'modified_alpha\.rs' }
    if ($null -eq $modRow) { $modRow = Find-Uia -Elements $elsCm -Type '*' -Pattern 'modified_alpha\.rs' }

    # 1a) Check checkbox for modified_alpha.rs and verify Commit (1) updates.
    $stageClicked = $false
    if ($null -ne $modRow) {
        $cbEls = @($elsCm | Where-Object {
            $_.Type -eq 'CheckBox' -and -not $_.Rect.IsEmpty -and
            $_.Rect.Left -lt ($wr.Left + 140 * $scale) -and
            [Math]::Abs($_.Rect.Top - $modRow.Rect.Top) -le 12 * $scale
        })
        if ($cbEls.Count -gt 0) {
            Click-Element -Hwnd $hwnd -El $cbEls[0] -SettleMs 280
            $stageClicked = $true
        } else {
            Click-Screen -Hwnd $hwnd -ScreenX ($modRow.Rect.Left - 14 * $scale) -ScreenY ($modRow.Rect.Top + $modRow.Rect.Height / 2.0) -SettleMs 280
            $stageClicked = $true
        }
    }
    $elsAfterStage = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Commit (1) after staging checkbox' -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Commit \(1\)$')
    }
    $commit1Btn = Find-Uia -Elements $elsAfterStage -Type 'Button' -Pattern '^Commit \(1\)$'
    if ($null -eq $commit1Btn -and $null -ne $modRow) {
        Click-Element -Hwnd $hwnd -El $modRow -OffsetX (12 * $scale) -SettleMs 280
        $elsAfterStage = @(Get-UiaElements -Hwnd $hwnd)
        $commit1Btn = Find-Uia -Elements $elsAfterStage -Type 'Button' -Pattern '^Commit \(1\)$'
    }
    Add-Check -Name 'j1-commit-checkbox-updates-count' -Passed ($null -ne $commit1Btn) -Detail ("stageClicked=$stageClicked commitBtn=" + $(if($commit1Btn){$commit1Btn.Name}else{'NOT_FOUND'}))

    # 1b) Click staged modified_alpha.rs -> assert Diff auto-opens in Staged (HEAD <-> Index) mode with real hunks.
    if ($null -ne $modRow) {
        Click-Element -Hwnd $hwnd -El $modRow -OffsetX (95 * $scale) -SettleMs 650
        $elsDiff = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Staged Diff tab opened' -Predicate {
            param($e)
            $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern 'Diff.*modified_alpha\.rs')
        }
        $diffTab = Find-Uia -Elements $elsDiff -Type 'TabItem' -Pattern 'Diff.*modified_alpha\.rs'
        $stagedBtn = Find-Uia -Elements $elsDiff -Type 'Button' -Pattern '^(Staged|Unstage Hunk|Revert Hunk)$'
        $nonzeroStats = Find-Uia -Elements $elsDiff -Type '*' -Pattern '(\+[1-9]\d*\s*-[0-9]+|\+[0-9]+\s*-[1-9]\d*)'
        $zeroOnlyStats = Find-Uia -Elements $elsDiff -Type '*' -Pattern '\+0\s*-0'
        Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
        $null = Save-Shot -Hwnd $hwnd -FileName 'w9-git-diff-live.png' -WaitMs 300
        $stagedOk = ($null -ne $diffTab) -and ($null -eq $zeroOnlyStats) -and ($null -ne $stagedBtn -or $null -ne $nonzeroStats)
        Add-Check -Name 'j1-diff-tab-opened' -Passed $stagedOk -Detail ("diffTab=" + $(if($diffTab){$diffTab.Name}else{'NONE'}) + " stagedBtn=" + $(if($stagedBtn){$stagedBtn.Name}else{'NONE'}) + " zeroStats=$($null -ne $zeroOnlyStats) nonzeroStats=" + $(if($nonzeroStats){$nonzeroStats.Name}else{'NONE'}))
    } else {
        Add-Check -Name 'j1-diff-tab-opened' -Passed $false -Detail 'modified_alpha.rs row missing'
    }

    # 1c) Focus Commit message TextBox, type message, click Commit (1), verify git log on disk.
    $elsMsg = @(Get-UiaElements -Hwnd $hwnd)
    $msgBox = $elsMsg | Where-Object {
        ($_.Type -in @('Edit', 'Document', 'Text')) -and $_.Name -match 'Commit message' -and -not $_.Rect.IsEmpty
    } | Select-Object -First 1
    if ($null -eq $msgBox) {
        $msgBox = $elsMsg | Where-Object { $_.Name -eq 'Commit message' -and -not $_.Rect.IsEmpty } | Select-Object -First 1
    }
    $commitMsg = 'feat: interactive commit check'
    $commitCreated = $false
    $headSubject = ''
    if ($null -ne $msgBox) {
        Click-Element -Hwnd $hwnd -El $msgBox -SettleMs 180
        Send-TextChars -Hwnd $hwnd -Text $commitMsg
        Start-Sleep -Milliseconds 220
        $elsGo = @(Get-UiaElements -Hwnd $hwnd)
        $goBtn = Find-Uia -Elements $elsGo -Type 'Button' -Pattern '^Commit \(1\)$'
        if ($null -ne $goBtn) {
            Click-Element -Hwnd $hwnd -El $goBtn -SettleMs 420
            $deadline = [DateTime]::UtcNow.AddSeconds(6)
            while ([DateTime]::UtcNow -lt $deadline) {
                $headSubject = ([string](& git -C $repoAlpha log -n 1 --format=%s 2>$null | Select-Object -First 1)).Trim()
                if ($headSubject -eq $commitMsg) { $commitCreated = $true; break }
                Start-Sleep -Milliseconds 250
            }
        }
    }
    Add-Check -Name 'j1-real-commit-on-disk' -Passed $commitCreated -Detail ("expected='$commitMsg' actual='$headSubject' msgBox=" + $(if($msgBox){"$($msgBox.Type):$($msgBox.Name)"}else{'NONE'}))

    # 1d) Open Git Log, verify live new commit on repo-alpha (capture w9-git-log-repo-alpha.png),
    #     then click repo-beta strictly inside Git Log Repositories pane (capture w9-git-log-after-commit.png).
    $elsLog = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = Find-Uia -Elements $elsLog -Type 'Button' -Pattern 'Git' -Exact
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 450 }
    $elsLog2 = Wait-Uia -Hwnd $hwnd -TimeoutMs 4500 -Description 'Git Log shows new commit on repo-alpha' -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'feat: interactive commit check')
    }
    $newCommitVisible = ($null -ne (Find-Uia -Elements $elsLog2 -Type '*' -Pattern 'feat: interactive commit check'))
    Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
    $null = Save-Shot -Hwnd $hwnd -FileName 'w9-git-log-repo-alpha.png' -WaitMs 400
    [void](Ping-Window -Hwnd $hwnd -Label 'j1-git-log-open' -BudgetMs $PingBudgetMs)
    $betaRepo = $elsLog2 | Where-Object {
        ($_.Type -in @('ListItem', 'Button')) -and
        -not $_.Rect.IsEmpty -and
        $_.Rect.Top -gt ($wr.Top + 360 * $scale) -and
        $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and
        $_.Name -notmatch '^Switch branch' -and
        $_.Name -match '\brepo-beta\b'
    } | Select-Object -First 1
    $switchedBeta = $false
    if ($null -ne $betaRepo) {
        Click-Element -Hwnd $hwnd -El $betaRepo -SettleMs 1200
        $elsBeta = @(Get-UiaElements -Hwnd $hwnd)
        $switchedBeta = ($null -ne (Find-Uia -Elements $elsBeta -Type '*' -Pattern 'chore: init repo-beta'))
    }
    Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
    $null = Save-Shot -Hwnd $hwnd -FileName 'w9-git-log-after-commit.png' -WaitMs 500
    Add-Check -Name 'j1-git-log-repo-switch' -Passed ($newCommitVisible -and $null -ne $betaRepo -and $switchedBeta) -Detail ("newCommitVisible=$newCommitVisible betaRepo=" + $(if($betaRepo){"$($betaRepo.Type):$($betaRepo.Name)"}else{'NONE'}) + " betaLoaded=$switchedBeta")
    # Close Git Log dock so workspace stays roomy for Journeys 2 & 3.
    $elsCloseLog = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtnClose = Find-Uia -Elements $elsCloseLog -Type 'Button' -Pattern 'Git' -Exact
    if ($null -ne $gitBtnClose) { Click-Element -Hwnd $hwnd -El $gitBtnClose -SettleMs 220 }

    # ==========================================================================
    # JOURNEY 2 — Real LSP & Formatting Interactive Flow
    # ==========================================================================
    Write-Host '=== JOURNEY 2: LSP & Formatting ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern 'Settings' -Exact
    if ($null -ne $settingsBtn) {
        Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 380
        $elsSet = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Settings opened' -Predicate {
            param($e)
            $null -ne (Find-Uia -Elements $e -Type 'ListItem' -Pattern '^Language Servers$')
        }
        $lspNav = Find-Uia -Elements $elsSet -Type 'ListItem' -Pattern '^Language Servers$'
        if ($null -ne $lspNav) {
            Click-Element -Hwnd $hwnd -El $lspNav -OffsetX 40 -SettleMs 350
            $elsLsp = @(Get-UiaElements -Hwnd $hwnd)
            $masterToggle = $elsLsp | Where-Object {
                ($_.Type -in @('Button', 'CheckBox')) -and
                -not $_.Rect.IsEmpty -and
                $_.Name -match 'Enable Language Servers|LSP' -and
                $_.Rect.Left -gt ($wr.Left + 520 * $scale)
            } | Select-Object -First 1
            $toggledOn = $false
            if ($null -ne $masterToggle) {
                Click-Element -Hwnd $hwnd -El $masterToggle -SettleMs 250
                $toggledOn = $true
            }
            # Wait up to 4s for async probe wake to update LSP master status != Disabled / Checking.
            function Find-LspMasterStatus {
                param([Parameter(Mandatory)][object[]]$Els)
                $m = $Els | Where-Object {
                    ($_.Name -match 'LSP master status') -or
                    ($_.Type -eq 'StatusBar' -and $_.Rect.Top -lt 700 -and ($_.Name -match 'Checking|Ready|Running|Enabled|Disabled' -or $_.Value -match 'Checking|Ready|Running|Enabled|Disabled'))
                } | Select-Object -First 1
                return $m
            }
            $elsLspSettled = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'LSP master status settled' -Predicate {
                param($e)
                $ms = Find-LspMasterStatus -Els $e
                if ($null -eq $ms) { return $false }
                $txt = if (-not [string]::IsNullOrWhiteSpace($ms.Value)) { $ms.Value } else { $ms.Name }
                return (-not [string]::IsNullOrWhiteSpace($txt) -and $txt -notmatch '^Disabled$' -and $txt -notmatch 'Checking')
            }
            $masterStatusEl = Find-LspMasterStatus -Els $elsLspSettled
            $masterStatusVal = if ($null -ne $masterStatusEl) {
                if (-not [string]::IsNullOrWhiteSpace($masterStatusEl.Value)) { $masterStatusEl.Value } else { $masterStatusEl.Name }
            } else { 'NOT_FOUND' }
            $lspPing = Ping-Window -Hwnd $hwnd -Label 'j2-lsp-master-on' -BudgetMs $PingBudgetMs
            Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
            $null = Save-Shot -Hwnd $hwnd -FileName 'w9-settings-lsp-on.png' -WaitMs 260
            $statusLive = ($null -ne $masterStatusEl -and $masterStatusVal -ne 'Disabled' -and $masterStatusVal -ne 'NOT_FOUND')
            Add-Check -Name 'j2-lsp-toggle-responsive' -Passed ($toggledOn -and $lspPing -lt $PingBudgetMs -and $statusLive) -Detail "toggled=$toggledOn pingMs=$lspPing masterStatus='$masterStatusVal' role=$(if($masterStatusEl){$masterStatusEl.Type}else{'NONE'})"
        } else {
            Add-Check -Name 'j2-lsp-toggle-responsive' -Passed $false -Detail 'Language Servers nav missing'
        }

        # Navigate to Editor > Formatting and verify formatter status badges via UIA.
        $elsNav2 = @(Get-UiaElements -Hwnd $hwnd)
        $fmtNav = Find-Uia -Elements $elsNav2 -Type 'ListItem' -Pattern '^Formatting$'
        if ($null -ne $fmtNav) {
            Click-Element -Hwnd $hwnd -El $fmtNav -OffsetX 40 -SettleMs 420
            $elsFmt = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Formatting status badges' -Predicate {
                param($e)
                @($e | Where-Object { $_.Value -match '^(Installed|Not Installed)$' -or $_.Name -match 'status$' }).Count -ge 2
            }
            Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
            $null = Save-Shot -Hwnd $hwnd -FileName 'w9-settings-formatting.png' -WaitMs 260
            $fmtBadges = @($elsFmt | Where-Object { $_.Value -match '^(Installed|Not Installed)$' -or $_.Name -match '(rustfmt|prettier|ruff|black|gofmt|clang-format)' })
            Add-Check -Name 'j2-formatting-page-opened' -Passed ($fmtBadges.Count -ge 2) -Detail ("badges=$($fmtBadges.Count) sample=[" + (($fmtBadges | Select-Object -First 4 | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join ', ') + ']')
        } else {
            Add-Check -Name 'j2-formatting-page-opened' -Passed $false -Detail 'Formatting nav missing'
        }
        $cancelBtn = Find-Uia -Elements @(Get-UiaElements -Hwnd $hwnd) -Type 'Button' -Pattern 'Cancel' -Exact
        if ($null -ne $cancelBtn) { Click-Element -Hwnd $hwnd -El $cancelBtn -SettleMs 320 } else { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 320 }
        Start-Sleep -Milliseconds 300
    } else {
        Add-Check -Name 'j2-lsp-toggle-responsive' -Passed $false -Detail 'Settings button missing'
    }

    # ==========================================================================
    # JOURNEY 3 — Explorer, Tabs, Find in Files & Terminal
    # ==========================================================================
    Write-Host '=== JOURNEY 3: Explorer, Tabs, Find in Files & Terminal ==='
    $leftLimit = $wr.Left + 340 * $scale
    $elsExp = Ensure-ProjectExplorerOpen -Hwnd $hwnd -LeftLimit $leftLimit
    $alphaDir = Find-RepoAlphaInExplorer -Elements $elsExp -LeftLimit $leftLimit

    # 3a) Right-click repo-alpha -> New File -> created_w9.rs + Enter
    $createdPath = Join-Path $repoAlpha 'created_w9.rs'
    $renamedPath = Join-Path $repoAlpha 'renamed_w9.rs'
    $newFileOk = $false
    if ($null -ne $alphaDir) {
        Click-Element -Hwnd $hwnd -El $alphaDir -Button right -OffsetX 45 -SettleMs 280
        $elsCtx = @(Get-UiaElements -Hwnd $hwnd)
        # Explorer context menu items now emit SemanticRole::MenuItem (208x28) inside the popup; skip the 22x22 toolbar button and Welcome button.
        $newFileBtn = $elsCtx | Where-Object {
            $_.Type -eq 'MenuItem' -and
            $_.Name -eq 'New File' -and
            -not $_.Rect.IsEmpty -and
            $_.Rect.Left -ge $alphaDir.Rect.Left -and $_.Rect.Left -lt $leftLimit -and
            $_.Rect.Top -ge $alphaDir.Rect.Top
        } | Select-Object -First 1
        if ($null -ne $newFileBtn) {
            Click-Element -Hwnd $hwnd -El $newFileBtn -SettleMs 320
            Send-TextChars -Hwnd $hwnd -Text 'created_w9.rs'
            Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 600
            $newFileOk = Test-Path -LiteralPath $createdPath
        }
    }
    Add-Check -Name 'j3-explorer-new-file-on-disk' -Passed $newFileOk -Detail "exists=$newFileOk path=$createdPath"

    # 3b) F2 rename -> renamed_w9.rs + Enter
    $renameOk = $false
    if ($newFileOk) {
        function Find-ExplorerFileRow {
            param([Parameter(Mandatory)][object[]]$Els, [Parameter(Mandatory)][string]$FileName)
            $pat = [regex]::Escape($FileName)
            return ($Els | Where-Object {
                ($_.Type -in @('TreeItem', 'Button', 'ListItem')) -and
                $_.Name -match $pat -and
                -not $_.Rect.IsEmpty -and
                $_.Rect.Left -lt $leftLimit -and
                $_.Rect.Top -gt ($wr.Top + 90 * $scale)
            } | Select-Object -First 1)
        }
        $elsRen = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'created_w9.rs row visible' -Predicate {
            param($e)
            $null -ne (Find-ExplorerFileRow -Els $e -FileName 'created_w9.rs')
        }
        $createdRow = Find-ExplorerFileRow -Els $elsRen -FileName 'created_w9.rs'
        if ($null -eq $createdRow) {
            $aRow = Find-RepoAlphaInExplorer -Elements $elsRen -LeftLimit $leftLimit
            if ($null -ne $aRow) { Click-Element -Hwnd $hwnd -El $aRow -OffsetX 45 -SettleMs 300 }
            $elsRen = Wait-Uia -Hwnd $hwnd -TimeoutMs 2000 -Description 'created_w9.rs after expand' -Predicate {
                param($e)
                $null -ne (Find-ExplorerFileRow -Els $e -FileName 'created_w9.rs')
            }
            $createdRow = Find-ExplorerFileRow -Els $elsRen -FileName 'created_w9.rs'
        }
        if ($null -ne $createdRow) {
            Click-Element -Hwnd $hwnd -El $createdRow -OffsetX 45 -SettleMs 260
            Send-Key -Hwnd $hwnd -Vk 0x71 -SettleMs 360 # VK_F2
            # PostMessage does not update GetKeyState(VK_CONTROL), so clear deterministically with End + Backspace.
            Send-Key -Hwnd $hwnd -Vk 0x23 -SettleMs 60 # VK_END
            for ($bk = 0; $bk -lt 20; $bk++) {
                Send-Key -Hwnd $hwnd -Vk 0x08 -SettleMs 18 # VK_BACK
            }
            Send-TextChars -Hwnd $hwnd -Text 'renamed_w9.rs'
            Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 550
            $renameOk = Test-Path -LiteralPath $renamedPath
        }
    }
    Add-Check -Name 'j3-explorer-f2-rename-on-disk' -Passed $renameOk -Detail ("exists=$renameOk path=$renamedPath createdRow=" + $(if($createdRow){$createdRow.Rect}else{'NONE'}))

    # 3c) Right-click renamed_w9.rs -> Copy Path -> verify clipboard ends with renamed_w9.rs
    $copyOk = $false
    $clipText = ''
    if ($renameOk) {
        try { Set-Clipboard -Value '' } catch { }
        $elsCp = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'renamed_w9.rs row visible' -Predicate {
            param($e)
            $null -ne (Find-ExplorerFileRow -Els $e -FileName 'renamed_w9.rs')
        }
        $renamedRow = Find-ExplorerFileRow -Els $elsCp -FileName 'renamed_w9.rs'
        if ($null -ne $renamedRow) {
            Click-Element -Hwnd $hwnd -El $renamedRow -Button right -OffsetX 45 -SettleMs 280
            $elsCtx2 = @(Get-UiaElements -Hwnd $hwnd)
            $copyPathBtn = $elsCtx2 | Where-Object {
                $_.Type -eq 'MenuItem' -and
                $_.Name -eq 'Copy Path' -and
                -not $_.Rect.IsEmpty -and
                $_.Rect.Left -lt $leftLimit
            } | Select-Object -First 1
            if ($null -ne $copyPathBtn) {
                Click-Element -Hwnd $hwnd -El $copyPathBtn -SettleMs 260
                try { $clipText = ([string](Get-Clipboard -Raw -ErrorAction SilentlyContinue)).Trim() } catch { }
                $copyOk = $clipText.EndsWith('renamed_w9.rs')
            } else {
                Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 140
            }
        }
    }
    Add-Check -Name 'j3-explorer-copy-path-clipboard' -Passed $copyOk -Detail "clipboard='$clipText'"

    # 3d) Ensure 3+ tabs open -> right-click tab (capture OPEN menu!) -> Esc -> middle-click close
    $elsExp = Ensure-ProjectExplorerOpen -Hwnd $hwnd -LeftLimit $leftLimit
    foreach ($fn in @('clean_alpha.rs', 'untracked_alpha.rs')) {
        $elsOp = @(Get-UiaElements -Hwnd $hwnd)
        $r = $elsOp | Where-Object { ($_.Type -in @('TreeItem', 'Button')) -and $_.Name -eq $fn -and ($_.Rect.IsEmpty -or $_.Rect.Left -lt $leftLimit) } | Select-Object -First 1
        if ($null -eq $r) {
            $aRow = Find-RepoAlphaInExplorer -Elements $elsOp -LeftLimit $leftLimit
            if ($null -ne $aRow) { Click-Element -Hwnd $hwnd -El $aRow -OffsetX 45 -SettleMs 280 }
            $elsOp = @(Get-UiaElements -Hwnd $hwnd)
            $r = $elsOp | Where-Object { ($_.Type -in @('TreeItem', 'Button')) -and $_.Name -eq $fn -and ($_.Rect.IsEmpty -or $_.Rect.Left -lt $leftLimit) } | Select-Object -First 1
        }
        if ($null -ne $r) { Click-Element -Hwnd $hwnd -El $r -OffsetX 45 -SettleMs 260 }
    }
    $elsTabsBefore = @(Get-UiaElements -Hwnd $hwnd)
    $tabsBefore = @($elsTabsBefore | Where-Object { $_.Type -eq 'TabItem' -and -not $_.Rect.IsEmpty })
    $tabMenuOk = $false
    $midClosed = $false
    if ($tabsBefore.Count -ge 2) {
        $menuTab = $tabsBefore | Where-Object { $_.Name -match 'clean_alpha|Diff' } | Select-Object -First 1
        if ($null -eq $menuTab) { $menuTab = $tabsBefore[0] }
        Click-Element -Hwnd $hwnd -El $menuTab -Button right -SettleMs 260
        $elsTabMenu = Wait-Uia -Hwnd $hwnd -TimeoutMs 2000 -Description 'Tab context menu open' -Predicate {
            param($e)
            $null -ne (Find-Uia -Elements $e -Type 'MenuItem' -Pattern '^(Close|Copy Path|Close Others)')
        }
        $tmItem = Find-Uia -Elements $elsTabMenu -Type 'MenuItem' -Pattern '^(Close|Copy Path|Close Others)'
        $tabMenuOk = ($null -ne $tmItem)
        $null = Save-Shot -Hwnd $hwnd -FileName 'w9-tab-context-menu.png' -WaitMs 220
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180

        $elsPreMid = @(Get-UiaElements -Hwnd $hwnd)
        $tabsPreMid = @($elsPreMid | Where-Object { $_.Type -eq 'TabItem' -and -not $_.Rect.IsEmpty })
        $closeTarget = $tabsPreMid | Where-Object { $_.Name -eq 'clean_alpha.rs' } | Select-Object -First 1
        if ($null -eq $closeTarget) { $closeTarget = $tabsPreMid[0] }
        Click-Element -Hwnd $hwnd -El $closeTarget -Button middle -SettleMs 320
        $tabsAfter = @(@(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'TabItem' -and -not $_.Rect.IsEmpty })
        $midClosed = ($tabsAfter.Count -lt $tabsPreMid.Count)
    }
    Add-Check -Name 'j3-tab-context-menu' -Passed $tabMenuOk -Detail "tabMenuOpen=$tabMenuOk tabsBefore=$($tabsBefore.Count)"
    Add-Check -Name 'j3-tab-middle-click-close' -Passed $midClosed -Detail "tabsBefore=$($tabsBefore.Count) midClosed=$midClosed"

    # 3e) Keep left dock on Project, press Ctrl+Shift+F -> verify dock did NOT switch, type directly -> real matches!
    $null = Ensure-ProjectExplorerOpen -Hwnd $hwnd -LeftLimit $leftLimit
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl -Shift
    $elsFindOpen = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Find in Files modal query TextBox' -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type 'TextBox' -Pattern '^Find in Files query$') -or
        $null -ne (Find-Uia -Elements $e -Type 'Edit' -Pattern '^Find in Files query$')
    }
    $alphaStill = Find-RepoAlphaInExplorer -Elements $elsFindOpen -LeftLimit $leftLimit
    $projHdr = $elsFindOpen | Where-Object { $_.Name -eq 'Project' -and $_.Rect.Left -lt $leftLimit -and $_.Rect.Top -lt ($wr.Top + 120 * $scale) } | Select-Object -First 1
    $leftStillProject = ($null -ne $alphaStill -or $null -ne $projHdr)
    # Type directly with NO manual click to prove auto-focus!
    Send-TextChars -Hwnd $hwnd -Text 'modified_alpha'
    $elsFindRes = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Find in Files matches for modified_alpha' -Predicate {
        param($e)
        $null -ne ($e | Where-Object { $_.Name -match '\b[1-9]\d*\s+match(es)?\b' -or $_.Value -match '\b[1-9]\d*\s+match(es)?\b' -or $_.Name -match 'repo-alpha/modified_alpha\.rs' } | Select-Object -First 1)
    }
    $matchSummary = $elsFindRes | Where-Object { $_.Name -match '\b[1-9]\d*\s+match(es)?\b' -or $_.Value -match '\b[1-9]\d*\s+match(es)?\b' -or $_.Name -match 'repo-alpha/modified_alpha\.rs' } | Select-Object -First 1
    Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
    $null = Save-Shot -Hwnd $hwnd -FileName 'w9-find-in-files-results.png' -WaitMs 260
    Add-Check -Name 'j3-find-in-files-results' -Passed ($leftStillProject -and $null -ne $matchSummary) -Detail ("leftStillProject=$leftStillProject alphaType=" + $(if($alphaStill){$alphaStill.Type}else{'NONE'}) + " matchSummary=" + $(if($matchSummary){"$($matchSummary.Type):$($matchSummary.Name)"}else{'NONE'}))
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 200

    # 3f) Open Terminal -> send 'echo KODE_W9_OK' + Enter -> w9-terminal-exec.png
    $elsTerm = @(Get-UiaElements -Hwnd $hwnd)
    $termBtn = Find-Uia -Elements $elsTerm -Type 'Button' -Pattern 'Terminal' -Exact
    $termOk = $false
    if ($null -ne $termBtn) {
        Click-Element -Hwnd $hwnd -El $termBtn -SettleMs 600
        $elsT2 = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'Terminal document ready' -Predicate {
            param($e)
            $null -ne (Find-Uia -Elements $e -Type 'Document' -Pattern '^Terminal$')
        }
        $termDoc = Find-Uia -Elements $elsT2 -Type 'Document' -Pattern '^Terminal$'
        if ($null -ne $termDoc) {
            Start-Sleep -Milliseconds 700
            Click-Element -Hwnd $hwnd -El $termDoc -SettleMs 200
            Send-TextChars -Hwnd $hwnd -Text 'echo KODE_W9_OK'
            Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 900
            $termPing = Ping-Window -Hwnd $hwnd -Label 'j3-terminal-exec' -BudgetMs 200
            $termOk = ($termPing -lt 200)
        }
        Clear-Hover -Hwnd $hwnd -Wr $wr -Scale $scale
        $null = Save-Shot -Hwnd $hwnd -FileName 'w9-terminal-exec.png' -WaitMs 300
    }
    Add-Check -Name 'j3-terminal-exec' -Passed $termOk -Detail "termBtn=$($null -ne $termBtn) ok=$termOk"
} finally {
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    Stop-OwnProcessTree -ProcessId $pidVal
    $rtLog = Join-Path $prof 'logs\runtime.log'
    if (Test-Path -LiteralPath $rtLog) {
        foreach ($ln in @(Get-Content -LiteralPath $rtLog -ErrorAction SilentlyContinue)) {
            $script:RuntimeLogLines.Add([string]$ln)
        }
        Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
        $script:RuntimeLogLines | Select-Object -First 10 | ForEach-Object { Write-Host "  $_" }
    } else {
        Write-Host '[RUNTIME_LOG] lines=0'
    }
    Remove-Item -LiteralPath $prof -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $fixtureRoot -Recurse -Force -ErrorAction SilentlyContinue
    $left = @(Get-Process -Name 'kode' -ErrorAction SilentlyContinue).Count
    Write-Host "[CLEANUP] KODE_PROCS_LEFT=$left"
}

$failedChecks = @($script:Checks | Where-Object { -not $_.Passed })
$maxPing = if ($script:Pings.Count -gt 0) { ($script:Pings | Measure-Object -Property LatencyMs -Maximum).Maximum } else { 0 }
$manifest = [pscustomobject]@{
    Timestamp       = [DateTime]::UtcNow.ToString('o')
    Exe             = $resolvedExe
    ExeSha256       = $exeHash
    TotalChecks     = $script:Checks.Count
    FailedChecks    = $failedChecks.Count
    MaxPingMs       = $maxPing
    RuntimeLogLines = $script:RuntimeLogLines
    Checks          = $script:Checks
    Pings           = $script:Pings
    Shots           = $script:Shots
    Notes           = $script:Notes
}
$manifestPath = Join-Path $OutDir 'wave9-probe-manifest.json'
[System.IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
Write-Host "[SUMMARY] checks=$($script:Checks.Count) failed=$($failedChecks.Count) runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
Write-Host "[MANIFEST] $manifestPath"
if ($failedChecks.Count -gt 0) {
    foreach ($f in $failedChecks) { Write-Host "[FAIL_ITEM] $($f.Name) :: $($f.Detail)" }
    exit 1
}
