# @author kongweiguang
# Wave 20 live interaction probe covering 4 real daily-driver workflows on an
# isolated Git-initialized Rust fixture:
#   1. Shift+Click extend selection + Shift+Up/Down sticky goal-X + Ctrl+Up/Down
#      non-hijack (selection stays 0 when pressing Ctrl+Down).
#   2. Alt+Up / Alt+Down Move Line Up/Down persisted via Ctrl+S on disk.
#   3. Gutter Diff Hunk Popover live: edit tracked file -> click Git gutter diff
#      marker (or press F7) -> verify inline popover opens immediately with buttons
#      (Stage Hunk / Revert Hunk / Prev / Next / Show Full Diff) -> capture
#      w20-gutter-popup.png -> Revert Hunk restores line!
#   4. Branch-Checkout MissingOnDisk Sync: open a file existing only on branch
#      `feature-x` -> switch back to `main` via Git Branch Popup -> verify the
#      deleted-on-disk recovery banner (Save to Restore / Close Tab) appears
#      immediately (w20-checkout-missing.png).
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
$script:LauncherPath = Join-Path $script:RepoRoot 'scripts\launch-kode-isolated.ps1'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

if ([string]::IsNullOrWhiteSpace($Exe)) { $Exe = Join-Path $script:RepoRoot 'target\release\kode.exe' }
if (-not (Test-Path -LiteralPath $Exe)) { throw "kode executable not found: $Exe" }
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w20-interact-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W20IntNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W20IntNative {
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
    $ok = [W20IntNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    if (-not $alive) { throw "WINDOW_HUNG at $Label" }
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
    param([AllowEmptyCollection()][object[]]$Elements, [Parameter(Mandatory)][string]$Type, [Parameter(Mandatory)][string]$Pattern)
    if ($null -eq $Elements -or $Elements.Count -eq 0) { return $null }
    foreach ($el in $Elements) {
        if ($Type -ne '*' -and $el.Type -ne $Type) { continue }
        if ($el.Name -match $Pattern) { return $el }
    }
    return $null
}

function To-ClientLp {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    return [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
}

function Send-KeyDown {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W20IntNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
}

function Send-KeyUp {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W20IntNative]::KeyLParam($Vk, $true))
    Start-Sleep -Milliseconds 25
}

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'double')][string]$Button = 'left', [switch]$Shift, [int]$SettleMs = 180)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    if ($Shift) { Send-KeyDown -Hwnd $Hwnd -Vk 0x10 }
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    if ($Button -eq 'double') {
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
    if ($Shift) { Send-KeyUp -Hwnd $Hwnd -Vk 0x10 }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 200)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    Send-KeyDown -Hwnd $Hwnd -Vk $Vk
    Send-KeyUp -Hwnd $Hwnd -Vk $Vk
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { Send-KeyDown -Hwnd $Hwnd -Vk 0x11 }
    if ($Shift) { Send-KeyDown -Hwnd $Hwnd -Vk 0x10 }
    if ($Alt)   { Send-KeyDown -Hwnd $Hwnd -Vk 0x12 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { Send-KeyUp -Hwnd $Hwnd -Vk 0x12 }
    if ($Shift) { Send-KeyUp -Hwnd $Hwnd -Vk 0x10 }
    if ($Ctrl)  { Send-KeyUp -Hwnd $Hwnd -Vk 0x11 }
    Start-Sleep -Milliseconds 180
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
    }
    Start-Sleep -Milliseconds 160
}

function Get-SelectedCount {
    param([Parameter(Mandatory)][object[]]$Elements)
    $hit = $Elements | Where-Object { $_.Name -match '\((\d+)\s+selected\)' } | Select-Object -First 1
    if ($null -ne $hit -and $hit.Name -match '\((\d+)\s+selected\)') { return [int]$Matches[1] }
    return 0
}

function Open-FixtureFile {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName)
    $row = $null
    for ($i = 0; $i -lt 14; $i++) {
        $els = @(Get-UiaElements -Hwnd $Hwnd)
        $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
        if ($null -ne $row) { break }
        Start-Sleep -Milliseconds 180
    }
    if ($null -eq $row) { throw "Explorer file not found: $FileName" }
    Click-Element -Hwnd $Hwnd -El $row -Button 'double' -SettleMs 380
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

function New-Wave20Fixture {
    param([Parameter(Mandatory)][string]$Root)
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    $mainRs = @'
pub fn sample() {
    let first_line_value = 11;
    let second = 22;
    let third_line_value = 33;
    let fourth = 44;
    let fifth = 55;
    println!("{first_line_value} {second} {third_line_value} {fourth} {fifth}");
}
'@
    [System.IO.File]::WriteAllText((Join-Path $Root 'main.rs'), $mainRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'move_lines.rs'), "fn order() {`n    let a = 1;`n    let b = 2;`n    let c = 3;`n}`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'gutter_demo.rs'), "pub fn tracked() -> i32 {`n    100`n}`n", $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave20 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init wave20 main branch' | Out-Null
    # Create feature-x branch with feature_only.rs so checkout back to main triggers MissingOnDisk
    & git -C $Root checkout -b feature-x | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'feature_only.rs'), "pub fn only_on_feature() -> &'static str {`n    `"feature_x_alive`"`n}`n", $script:Utf8NoBom)
    & git -C $Root add feature_only.rs | Out-Null
    & git -C $Root commit -m 'feat: add feature_only.rs' | Out-Null
}

function Start-IsolatedKode {
    param([Parameter(Mandatory)][string]$UserDataDir, [Parameter(Mandatory)][string]$Workspace)
    if (Test-Path -LiteralPath $script:LauncherPath) {
        $prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
        try {
            $raw = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $script:LauncherPath `
                -Exe $resolvedExe -UserDataDir $UserDataDir -Renderer $Renderer -Workspace $Workspace
            if ($raw -match 'PID=(\d+)') { return [int]$Matches[1] }
        } catch { }
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    }
    $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $UserDataDir, '--renderer', $Renderer, $Workspace))
    return [int]$sp.ProcessId
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w20-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w20-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-Wave20Fixture -Root $fixtureRoot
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
    $pidVal = Start-IsolatedKode -UserDataDir $prof -Workspace $fixtureRoot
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
    Start-Sleep -Milliseconds 1500
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)

    # ===== 1. Shift+Click, Shift+Up/Down sticky goal-X & Ctrl+Up/Down non-hijack =====
    Write-Host '=== 1. Shift+Click, Shift+Up/Down & Ctrl+Up/Down ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'main.rs'
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    $dx = $doc.Rect.Left; $dy = $doc.Rect.Top
    # Click line 2 col ~10, Shift+Click line 4 -> multi-line selection
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 145 * $scale) -ScreenY ($dy + 34 * $scale) -SettleMs 160
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 145 * $scale) -ScreenY ($dy + 78 * $scale) -Shift -SettleMs 200
    $shiftClickSel = Get-SelectedCount -Elements @(Get-UiaElements -Hwnd $hwnd)

    # Click line 2 col ~20 (long line), Shift+Down twice across shorter line 3 to longer line 4
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 220 * $scale) -ScreenY ($dy + 34 * $scale) -SettleMs 160
    Send-Chord -Hwnd $hwnd -Vk 0x28 -Shift # Shift+Down
    Send-Chord -Hwnd $hwnd -Vk 0x28 -Shift # Shift+Down
    $shiftDownSel = Get-SelectedCount -Elements @(Get-UiaElements -Hwnd $hwnd)

    # Clear selection with Escape + Right arrow, verify 0 selected, then verify Ctrl+Down/Up do NOT extend selection
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 80
    Send-Key -Hwnd $hwnd -Vk 0x27 -SettleMs 100
    $clearedSel = Get-SelectedCount -Elements @(Get-UiaElements -Hwnd $hwnd)
    Send-Chord -Hwnd $hwnd -Vk 0x28 -Ctrl # Ctrl+Down
    $ctrlDownSel = Get-SelectedCount -Elements @(Get-UiaElements -Hwnd $hwnd)
    Send-Chord -Hwnd $hwnd -Vk 0x26 -Ctrl # Ctrl+Up
    $ctrlUpSel = Get-SelectedCount -Elements @(Get-UiaElements -Hwnd $hwnd)
    Add-Check -Name 'w20-pointer-mods-and-goal-x' -Passed ($shiftClickSel -gt 20 -and $shiftDownSel -gt 20 -and $clearedSel -eq 0 -and $ctrlDownSel -eq 0 -and $ctrlUpSel -eq 0) `
        -Detail "shiftClickSel=$shiftClickSel shiftDownSel=$shiftDownSel clearedSel=$clearedSel ctrlDownSel=$ctrlDownSel ctrlUpSel=$ctrlUpSel"

    # ===== 2. Alt+Up / Alt+Down Move Line Up/Down =====
    Write-Host '=== 2. Alt+Up / Alt+Down Move Line ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'move_lines.rs'
    $mvPath = Join-Path $fixtureRoot 'move_lines.rs'
    $elsMv = @(Get-UiaElements -Hwnd $hwnd)
    $docMv = Find-Uia -Elements $elsMv -Type 'Document' -Pattern 'move_lines\.rs'
    # Click line 2 (`    let a = 1;`), Alt+Down -> moves below `let b = 2;`, save & verify
    Click-Screen -Hwnd $hwnd -ScreenX ($docMv.Rect.Left + 120 * $scale) -ScreenY ($docMv.Rect.Top + 34 * $scale) -SettleMs 160
    Send-Chord -Hwnd $hwnd -Vk 0x28 -Alt # Alt+Down
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 260
    $afterDown = [System.IO.File]::ReadAllText($mvPath)
    $downOk = ($afterDown.IndexOf('let b = 2;') -lt $afterDown.IndexOf('let a = 1;'))
    # Alt+Up moves it back above `let b = 2;`, save & verify
    Send-Chord -Hwnd $hwnd -Vk 0x26 -Alt # Alt+Up
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 260
    $afterUp = [System.IO.File]::ReadAllText($mvPath)
    $upOk = ($afterUp.IndexOf('let a = 1;') -lt $afterUp.IndexOf('let b = 2;'))
    Add-Check -Name 'w20-alt-move-line' -Passed ($downOk -and $upOk) -Detail "downOk=$downOk upOk=$upOk"

    # ===== 3. Gutter Diff Hunk Popover Live =====
    Write-Host '=== 3. Gutter Diff Hunk Popover ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'gutter_demo.rs'
    $gdPath = Join-Path $fixtureRoot 'gutter_demo.rs'
    Start-Sleep -Milliseconds 700 # allow async HEAD blob fetch
    $elsGd = @(Get-UiaElements -Hwnd $hwnd)
    $docGd = Find-Uia -Elements $elsGd -Type 'Document' -Pattern 'gutter_demo\.rs'
    # Edit line 2 (`    100` -> `    200`) and save
    Click-Screen -Hwnd $hwnd -ScreenX ($docGd.Rect.Left + 140 * $scale) -ScreenY ($docGd.Rect.Top + 34 * $scale) -SettleMs 160
    Send-Key -Hwnd $hwnd -Vk 0x23 -SettleMs 60 # End
    for ($bk = 0; $bk -lt 3; $bk++) { Send-Key -Hwnd $hwnd -Vk 0x08 -SettleMs 25 }
    Send-TextChars -Hwnd $hwnd -Text '200'
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 600 # wait for gutter diff recompute
    # Click the Git gutter hunk marker button (exact UIA name 'Git Hunk'), falling back to physical offset
    $elsHunk = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Git Hunk gutter marker' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern 'Git Hunk')
    }
    $hunkBtn = Find-Uia -Elements $elsHunk -Type 'Button' -Pattern 'Git Hunk'
    if ($null -ne $hunkBtn) {
        Click-Element -Hwnd $hwnd -El $hunkBtn -SettleMs 320
    } else {
        Click-Screen -Hwnd $hwnd -ScreenX ($docGd.Rect.Left + 62 * $scale) -ScreenY ($docGd.Rect.Top + 34 * $scale) -SettleMs 320
    }
    $elsPop = Wait-Uia -Hwnd $hwnd -TimeoutMs 1800 -Description 'gutter diff popover after bar click' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Stage Hunk|Revert Hunk|Show Full Diff' } | Select-Object -First 1)
    }
    $popOpen = $null -ne ($elsPop | Where-Object { $_.Name -match 'Stage Hunk|Revert Hunk|Show Full Diff' } | Select-Object -First 1)
    if (-not $popOpen) {
        Send-Key -Hwnd $hwnd -Vk 0x76 -SettleMs 320 # F7 next hunk
        $elsPop = @(Get-UiaElements -Hwnd $hwnd)
        $popOpen = $null -ne ($elsPop | Where-Object { $_.Name -match 'Stage Hunk|Revert Hunk|Show Full Diff' } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w20-gutter-popup.png' -WaitMs 220)
    $stageBtn = Find-Uia -Elements $elsPop -Type 'Button' -Pattern 'Stage Hunk'
    $revertBtn = Find-Uia -Elements $elsPop -Type 'Button' -Pattern 'Revert'
    $revertedOk = $false
    if ($null -ne $revertBtn) {
        Click-Element -Hwnd $hwnd -El $revertBtn -SettleMs 420
        Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
        Start-Sleep -Milliseconds 260
        $revertedOk = [System.IO.File]::ReadAllText($gdPath).Contains('100')
    }
    Add-Check -Name 'w20-gutter-diff-popover' -Passed ($popOpen -and $null -ne $stageBtn -and $null -ne $revertBtn -and $revertedOk) `
        -Detail "hunkBtn=$($null -ne $hunkBtn) popOpen=$popOpen stageBtn=$($null -ne $stageBtn) revertBtn=$($null -ne $revertBtn) revertedOk=$revertedOk"

    # ===== 4. Branch-Checkout MissingOnDisk Sync =====
    Write-Host '=== 4. Branch Checkout MissingOnDisk Sync ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'feature_only.rs'
    # Open Branch popup via top-bar `feature-x` button, click `main`, then Checkout submenu
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
    $elsTop = @(Get-UiaElements -Hwnd $hwnd)
    $branchTrigger = $elsTop | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'feature-x' -and $_.Rect.Top -lt ($wr.Top + 60 * $scale) } | Select-Object -First 1
    $branchAfter = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
    if ($null -ne $branchTrigger) {
        Click-Element -Hwnd $hwnd -El $branchTrigger -SettleMs 380
        $elsBr = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'main branch row in Branch popup' -Predicate {
            param($e) $null -ne ($e | Where-Object { $_.Name -match '^main(\s|$)' -and $_.Rect.Top -gt ($wr.Top + 60 * $scale) -and $_.Rect.Left -gt ($wr.Left + 160 * $scale) } | Select-Object -First 1)
        }
        $mainRow = $elsBr | Where-Object { $_.Type -in @('Button', 'ListItem', 'MenuItem', 'TreeItem') -and $_.Name -match '^main(\s|$)' -and $_.Rect.Top -gt ($wr.Top + 60 * $scale) -and $_.Rect.Left -gt ($wr.Left + 160 * $scale) } | Select-Object -First 1
        if ($null -ne $mainRow) {
            Click-Element -Hwnd $hwnd -El $mainRow -SettleMs 340
            $branchAfter = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
            if ($branchAfter -ne 'main') {
                $elsSub = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'main submenu Checkout' -Predicate {
                    param($e) $null -ne (Find-Uia -Elements $e -Type '*' -Pattern '^Checkout$|^Checkout Branch$')
                }
                $chkItem = $elsSub | Where-Object { -not $_.Rect.IsEmpty -and $_.Type -eq 'MenuItem' -and $_.Name -match '^Checkout$|^Checkout Branch$' } | Select-Object -First 1
                if ($null -eq $chkItem) {
                    $chkItem = $elsSub | Where-Object { -not $_.Rect.IsEmpty -and $_.Type -in @('ListItem', 'Button') -and $_.Name -match '^Checkout$|^Checkout Branch$' } | Select-Object -First 1
                }
                if ($null -ne $chkItem) { Click-Element -Hwnd $hwnd -El $chkItem -SettleMs 280 }
                $pollSw = [System.Diagnostics.Stopwatch]::StartNew()
                $branchAfter = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
                while ($branchAfter -ne 'main' -and $pollSw.ElapsedMilliseconds -lt 2500) {
                    Start-Sleep -Milliseconds 150
                    $branchAfter = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
                }
            }
        }
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    }
    $elsMiss = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Save to Restore banner after branch checkout' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Save to Restore$')
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w20-checkout-missing.png' -WaitMs 220)
    $hasRestore = $null -ne (Find-Uia -Elements $elsMiss -Type 'Button' -Pattern '^Save to Restore$')
    $hasClose = $null -ne (Find-Uia -Elements $elsMiss -Type 'Button' -Pattern '^Close Tab$')
    $chkPing = Ping-Window -Hwnd $hwnd -Label 'post-checkout-missing' -BudgetMs 50
    Add-Check -Name 'w20-checkout-missing-on-disk' -Passed ($branchAfter -eq 'main' -and $hasRestore -and $hasClose -and $chkPing -le 50) `
        -Detail "branchTrigger=$($null -ne $branchTrigger) branchAfter='$branchAfter' restoreBtn=$hasRestore closeBtn=$hasClose pingMs=$chkPing"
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
    $mp = Join-Path $OutDir 'wave20-interaction-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    foreach ($d in @($fixtureRoot, $prof)) {
        if ($d -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
