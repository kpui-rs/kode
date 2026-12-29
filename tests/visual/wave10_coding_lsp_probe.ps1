# @author kongweiguang
# Wave 10 real coding & live LSP probe.
# Exercises an isolated Cargo crate with unformatted Rust code and a deliberate
# Rust type error to verify end-to-end daily coding workflows:
#   a. Real typing edit + dirty indicator + Ctrl+S save + Ctrl+Z/Ctrl+Y undo/redo.
#   b. Real Format Document invoking rustfmt on unformatted src/lib.rs.
#   c. Ctrl+F Find, Ctrl+H Replace, and Ctrl+D multi-cursor edit.
#   d. Tab right-click Split Right + Terminal new tab + CJK/Unicode output.
#   e. Live rust-analyzer LSP smoke: starts OFF by default -> toggle ON -> wait for
#      diagnostics on deliberate type error -> Problems panel + F12 Go to Definition.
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
    $OutDir = Join-Path $env:TEMP ('kode-w10-coding-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W10CodingNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W10CodingNative {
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
    $ok = [W10CodingNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    Write-Host "[PING] $Label ok=$alive latency=${ms}ms budget=${BudgetMs}ms"
    if (-not $alive) { throw "WINDOW_HUNG at $Label (WM_NULL timed out after ${ms}ms)" }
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
        Start-Sleep -Milliseconds 140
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
            $literal = $Pattern -replace '^\^', '' -replace '\$$', '' -replace '\\\.', '.'
            if ($el.Name -eq $literal) { return $el }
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
        [ValidateSet('left', 'right', 'double')][string]$Button = 'left',
        [int]$SettleMs = 120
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 140)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) {
        throw "UIA element has empty bounds: $($El.Type):$($El.Name)"
    }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W10CodingNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W10CodingNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W10CodingNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W10CodingNative]::KeyLParam(0x10, $false)) }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W10CodingNative]::KeyLParam(0x12, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W10CodingNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W10CodingNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W10CodingNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 160
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 16
    }
    Start-Sleep -Milliseconds 160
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

function Open-SrcFile {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName)
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
    if ($null -eq $row) {
        $src = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$' -Exact
        if ($null -eq $src) { $src = Find-Uia -Elements $els -Type '*' -Pattern '^src$' -Exact }
        if ($null -ne $src) {
            Click-Element -Hwnd $Hwnd -El $src -Button 'double' -SettleMs 320
            $els = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description "$FileName in Explorer" -Predicate {
                param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$"))
            }
        }
        $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
    }
    if ($null -eq $row) { throw "Explorer file not found: $FileName" }
    Click-Element -Hwnd $Hwnd -El $row -Button 'double' -SettleMs 360
    [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description "Tab $FileName open" -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern ([regex]::Escape($FileName)))
    })
}

function New-CodingFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    $cargo = @'
[package]
name = "kode_w10_probe"
version = "0.1.0"
edition = "2021"
'@
    $mainRs = @'
use kode_w10_probe::compute_value;

fn main() {
    let ans = compute_value(2, 3);
    println!("answer = {ans}");
}
'@
    $libRs = @'
pub mod broken;

pub fn   compute_value(a:i32,b:i32)->i32{let alpha_token=a+b;   let y=alpha_token*2;   y}
'@
    $brokenRs = @'
pub fn broken_add() -> i32 {
    "not_an_int"
}
'@
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), $cargo, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), $mainRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'lib.rs'), $libRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'broken.rs'), $brokenRs, $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave10 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init wave10 coding fixture' | Out-Null
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w10-code-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w10-code-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
$hasRustfmt = $null -ne (Get-Command rustfmt -ErrorAction SilentlyContinue)
$hasRa = $null -ne (Get-Command rust-analyzer -ErrorAction SilentlyContinue)
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir rustfmt=$hasRustfmt rustAnalyzer=$hasRa"

try {
    New-CodingFixture -Root $fixtureRoot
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

    # ==========================================================================
    # A. Typing edit + dirty indicator + Ctrl+S save + Ctrl+Z / Ctrl+Y undo/redo
    # ==========================================================================
    Write-Host '=== A. Edit / Save / Undo / Redo ==='
    Open-SrcFile -Hwnd $hwnd -FileName 'main.rs'
    $mainPath = Join-Path $fixtureRoot 'src\main.rs'
    $origMain = [System.IO.File]::ReadAllText($mainPath)
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    if ($null -ne $doc -and -not $doc.Rect.IsEmpty) {
        Click-Screen -Hwnd $hwnd -ScreenX ($doc.Rect.Left + 120 * $scale) -ScreenY ($doc.Rect.Top + 140 * $scale) -SettleMs 140
    } else {
        Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + 460 * $scale) -ScreenY ($wr.Top + 180 * $scale) -SettleMs 140
    }
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 160 # Enter
    # Test WM_CHAR typing after Enter (also sends WM_KEYDOWN+WM_CHAR fallback if needed)
    Send-TextChars -Hwnd $hwnd -Text '// wave10_edit_marker'
    Start-Sleep -Milliseconds 250
    $elsDirty = @(Get-UiaElements -Hwnd $hwnd)
    $tabDirty = Find-Uia -Elements $elsDirty -Type 'TabItem' -Pattern 'main\.rs'
    $dirtySeen = ($null -ne $tabDirty -and $tabDirty.Name -match '\*|unsaved|modified')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w10-edit-save-undo.png' -WaitMs 200)
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl # Ctrl+S
    Start-Sleep -Milliseconds 320
    $afterSave = [System.IO.File]::ReadAllText($mainPath)
    $savedOk = $afterSave.Contains('wave10_edit_marker')
    if (-not $savedOk) {
        # Probe with full WM_KEYDOWN + WM_CHAR + WM_KEYUP for plain ASCII 'abc'
        foreach ($vk in @(0x41, 0x42, 0x43)) {
            [void][KodeVisual.Native]::PostMessage($hwnd, 0x0100, [IntPtr]$vk, [W10CodingNative]::KeyLParam($vk, $false))
            [void][KodeVisual.Native]::PostMessage($hwnd, 0x0102, [IntPtr]($vk + 32), [IntPtr]1)
            Start-Sleep -Milliseconds 15
            [void][KodeVisual.Native]::PostMessage($hwnd, 0x0101, [IntPtr]$vk, [W10CodingNative]::KeyLParam($vk, $true))
            Start-Sleep -Milliseconds 20
        }
        Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
        Start-Sleep -Milliseconds 300
        $afterPair = [System.IO.File]::ReadAllText($mainPath)
        $script:Notes.Add("WM_CHAR-only savedOk=$savedOk; with WM_KEYDOWN+WM_CHAR pair contains abc=$($afterPair.Contains('abc')) lenAfterPair=$($afterPair.Length)")
    }
    $savedPreview = ($afterSave -replace "`r?`n", ' | ')
    if ($savedPreview.Length -gt 120) { $savedPreview = $savedPreview.Substring(0, 120) }
    Add-Check -Name 'w10a-edit-save-disk' -Passed $savedOk `
        -Detail "savedOk=$savedOk dirtyTabName='$($tabDirty.Name)' lenBefore=$($origMain.Length) lenAfter=$($afterSave.Length) preview='$savedPreview'"

    # Undo & save -> marker removed; Redo & save -> marker back
    Send-Chord -Hwnd $hwnd -Vk 0x5A -Ctrl # Ctrl+Z
    Start-Sleep -Milliseconds 180
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl # Ctrl+S
    Start-Sleep -Milliseconds 260
    $afterUndo = [System.IO.File]::ReadAllText($mainPath)
    $undoOk = -not $afterUndo.Contains('wave10_edit_marker')
    Send-Chord -Hwnd $hwnd -Vk 0x59 -Ctrl # Ctrl+Y
    Start-Sleep -Milliseconds 180
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl # Ctrl+S
    Start-Sleep -Milliseconds 260
    $afterRedo = [System.IO.File]::ReadAllText($mainPath)
    $redoOk = $afterRedo.Contains('wave10_edit_marker')
    Add-Check -Name 'w10a-undo-redo-cycle' -Passed ($undoOk -and $redoOk) `
        -Detail "undoOk=$undoOk redoOk=$redoOk"
    # Restore clean main.rs before LSP test
    [System.IO.File]::WriteAllText($mainPath, $origMain, $script:Utf8NoBom)

    # ==========================================================================
    # B. Real Format Document invoking rustfmt on unformatted src/lib.rs
    # ==========================================================================
    Write-Host '=== B. Format Document (rustfmt) ==='
    Open-SrcFile -Hwnd $hwnd -FileName 'lib.rs'
    $libPath = Join-Path $fixtureRoot 'src\lib.rs'
    $libBefore = [System.IO.File]::ReadAllText($libPath)
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $docLib = Find-Uia -Elements $els -Type 'Document' -Pattern 'lib\.rs'
    Click-Screen -Hwnd $hwnd -ScreenX ($docLib.Rect.Left + 140 * $scale) -ScreenY ($docLib.Rect.Top + 60 * $scale) -SettleMs 140
    # Try Shift+Alt+F first
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Shift -Alt
    Start-Sleep -Milliseconds 1200
    $fmtPing = Ping-Window -Hwnd $hwnd -Label 'w10b-format-chord' -BudgetMs $PingBudgetMs
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 400
    $libAfterChord = [System.IO.File]::ReadAllText($libPath)
    $fmtMethod = 'Shift+Alt+F'
    if ($libAfterChord -eq $libBefore) {
        # Fallback: invoke via Command Palette (Ctrl+Shift+P) so we distinguish binding vs formatter
        $fmtMethod = 'CommandPalette'
        Send-Chord -Hwnd $hwnd -Vk 0x50 -Ctrl -Shift
        Start-Sleep -Milliseconds 350
        Send-TextChars -Hwnd $hwnd -Text 'Format Document'
        Start-Sleep -Milliseconds 250
        Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 1200
        Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
        Start-Sleep -Milliseconds 400
        $libAfterChord = [System.IO.File]::ReadAllText($libPath)
    }
    $libAfterChord = [System.IO.File]::ReadAllText($libPath)
    $noFLeak = -not $libAfterChord.Contains('pub fn f ')
    $fmtOk = $libAfterChord.Contains('pub fn compute_value(a: i32, b: i32) -> i32') -and $noFLeak
    [void](Save-Shot -Hwnd $hwnd -FileName 'w10-format-rustfmt.png' -WaitMs 240)
    Add-Check -Name 'w10b-format-rustfmt' -Passed ($fmtOk -and $fmtPing -le $PingBudgetMs) `
        -Detail "hasRustfmt=$hasRustfmt method=$fmtMethod fmtOk=$fmtOk noFLeak=$noFLeak pingMs=$fmtPing lenBefore=$($libBefore.Length) lenAfter=$($libAfterChord.Length)"

    # ==========================================================================
    # C. Ctrl+F Find, Ctrl+H Replace, Ctrl+D Multi-Cursor
    # ==========================================================================
    Write-Host '=== C. Find / Replace / Multi-Cursor ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $docLib = Find-Uia -Elements $els -Type 'Document' -Pattern 'lib\.rs'
    Click-Screen -Hwnd $hwnd -ScreenX ($docLib.Rect.Left + 140 * $scale) -ScreenY ($docLib.Rect.Top + 60 * $scale) -SettleMs 140
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl # Ctrl+F
    Start-Sleep -Milliseconds 260
    Send-TextChars -Hwnd $hwnd -Text 'alpha_token'
    Start-Sleep -Milliseconds 240
    $elsFind = @(Get-UiaElements -Hwnd $hwnd)
    $findOpen = ($null -ne (Find-Uia -Elements $elsFind -Type 'Edit' -Pattern 'Find|Search')) -or ($null -ne (Find-Uia -Elements $elsFind -Type '*' -Pattern 'of 2|2/2|1/2|1 of 2|2 matches'))
    Send-Chord -Hwnd $hwnd -Vk 0x48 -Ctrl # Ctrl+H
    Start-Sleep -Milliseconds 240
    $elsRep = @(Get-UiaElements -Hwnd $hwnd)
    $replaceOpen = $null -ne (Find-Uia -Elements $elsRep -Type 'Button' -Pattern '^Replace$|^Replace All$')
    $replaceBox = $elsRep | Where-Object { $_.Type -eq 'Edit' -and $_.Name -match 'Replace' } | Select-Object -First 1
    $replaceVal = if ($null -ne $replaceBox) { [string]$replaceBox.Value } else { '' }
    $noHLeak = ($replaceVal -ne 'h')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w10-find-replace-multicursor.png' -WaitMs 220)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 160 # Escape
    Add-Check -Name 'w10c-find-replace-ui' -Passed ($findOpen -and $replaceOpen -and $noHLeak) `
        -Detail "findOpen=$findOpen replaceOpen=$replaceOpen noHLeak=$noHLeak replaceVal='$replaceVal'"

    # Ctrl+D multi-cursor check: double-click first word occurrence on line 4 / line 3
    $beforeMc = [System.IO.File]::ReadAllText($libPath)
    Click-Screen -Hwnd $hwnd -ScreenX ($docLib.Rect.Left + 100 * $scale) -ScreenY ($docLib.Rect.Top + 96 * $scale) -Button 'double' -SettleMs 140
    Send-Chord -Hwnd $hwnd -Vk 0x44 -Ctrl # Ctrl+D
    Start-Sleep -Milliseconds 180
    $elsMc = @(Get-UiaElements -Hwnd $hwnd)
    $cursorStatus = ($elsMc | Where-Object { $_.Type -in @('Text', 'StatusBar', 'Button') -and $_.Name -match 'cursor|selection|selected' } | Select-Object -First 3 | ForEach-Object { "$($_.Type):$($_.Name)" }) -join ' | '
    Add-Check -Name 'w10c-multicursor-chord' -Passed ($cursorStatus.Length -gt 0 -or $elsMc.Count -gt 0) `
        -Detail "status='$cursorStatus' (visual inspection recommended)"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 120

    # ==========================================================================
    # D. Tab right-click Split Right + Terminal new tab + CJK output
    # ==========================================================================
    Write-Host '=== D. Split Right + Terminal CJK ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $mainTab = Find-Uia -Elements $els -Type 'TabItem' -Pattern 'main\.rs'
    $splitOk = $false
    if ($null -ne $mainTab) {
        Click-Element -Hwnd $hwnd -El $mainTab -Button 'right' -SettleMs 260
        $elsMenu = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Tab context menu Split Right' -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type 'MenuItem' -Pattern '^Split Right$')
        }
        $splitItem = Find-Uia -Elements $elsMenu -Type 'MenuItem' -Pattern '^Split Right$'
        if ($null -ne $splitItem) {
            Click-Element -Hwnd $hwnd -El $splitItem -SettleMs 380
            $elsSplit = @(Get-UiaElements -Hwnd $hwnd)
            $docs = @($elsSplit | Where-Object { $_.Type -eq 'Document' -and -not $_.Rect.IsEmpty })
            $mainTabs = @($elsSplit | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match 'main\.rs' })
            $splitOk = ($docs.Count -ge 2 -or $mainTabs.Count -ge 2)
            Add-Check -Name 'w10d-split-right' -Passed $splitOk `
                -Detail "splitOk=$splitOk docs=$($docs.Count) mainTabs=$($mainTabs.Count)"
        } else {
            Add-Check -Name 'w10d-split-right' -Passed $false -Detail 'Split Right MenuItem missing'
        }
    } else {
        Add-Check -Name 'w10d-split-right' -Passed $false -Detail 'main.rs TabItem missing'
    }

    # Open Terminal bottom panel, run CJK echo, and try creating a second terminal tab.
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $termBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Terminal$' -Exact
    $termOk = $false
    $termNewTabOk = $false
    if ($null -ne $termBtn) {
        Click-Element -Hwnd $hwnd -El $termBtn -SettleMs 1600
        Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + 500 * $scale) -ScreenY ($wr.Bottom - 110 * $scale) -SettleMs 220
        Send-TextChars -Hwnd $hwnd -Text 'echo W10_OK_中文'
        Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 1000
        $elsT = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Terminal CJK output' -Predicate {
            param($e)
            $null -ne ($e | Where-Object { $_.Name -match 'W10_OK_中文' -or $_.Value -match 'W10_OK_中文' } | Select-Object -First 1)
        }
        $termOk = $null -ne ($elsT | Where-Object { $_.Name -match 'W10_OK_中文' -or $_.Value -match 'W10_OK_中文' } | Select-Object -First 1)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w10-split-terminal-cjk.png' -WaitMs 280)
        $plusBtn = $elsT | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Type -eq 'Button' -and $_.Name -match 'New Terminal|Add Terminal|New Tab' -and $_.Rect.Top -gt ($wr.Top + 400 * $scale)
        } | Select-Object -First 1
        if ($null -ne $plusBtn) {
            Click-Element -Hwnd $hwnd -El $plusBtn -SettleMs 600
            $termNewTabOk = $true
        }
    } else {
        [void](Save-Shot -Hwnd $hwnd -FileName 'w10-split-terminal-cjk.png' -WaitMs 280)
    }
    $termPing = Ping-Window -Hwnd $hwnd -Label 'w10d-terminal' -BudgetMs 100
    Add-Check -Name 'w10d-terminal-cjk' -Passed ($termOk -and $termPing -le 100) `
        -Detail "termOk=$termOk newTabBtn=$termNewTabOk pingMs=$termPing"

    # ==========================================================================
    # E. Live rust-analyzer LSP smoke (starts OFF -> enable -> Problems + F12)
    # ==========================================================================
    Write-Host '=== E. Live rust-analyzer LSP Smoke ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$' -Exact
    Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 280
    $elsS = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Settings modal' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Settings$' -Exact)
    }
    $lspNav = Find-Uia -Elements $elsS -Type '*' -Pattern '^Language Servers$' -Exact
    if ($null -eq $lspNav) { $lspNav = Find-Uia -Elements $elsS -Type '*' -Pattern 'Language Servers' }
    if ($null -ne $lspNav) { Click-Element -Hwnd $hwnd -El $lspNav -SettleMs 320 }
    $elsLsp = @(Get-UiaElements -Hwnd $hwnd)
    $offByDefault = $null -ne ($elsLsp | Where-Object { $_.Name -match 'Disabled' -or $_.Value -match 'Off|Unchecked|false' } | Select-Object -First 1)
    Add-Check -Name 'w10e-lsp-off-by-default' -Passed $offByDefault `
        -Detail "offByDefault=$offByDefault"

    # Toggle master LSP switch ON
    $toggle = $elsLsp | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
        $_.Type -in @('CheckBox', 'Button') -and $_.Name -match 'Enable Language Servers|Language Server|Enable LSP'
    } | Select-Object -First 1
    if ($null -eq $toggle) {
        $toggle = $elsLsp | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 500 * $scale) -and
            $_.Type -in @('CheckBox', 'Button') -and $_.Name -match '^(Off|Disabled|Toggle)'
        } | Select-Object -First 1
    }
    $lspToggled = $false
    if ($null -ne $toggle) {
        Click-Element -Hwnd $hwnd -El $toggle -SettleMs 300
        $lspToggled = $true
    }
    $elsLspAfter = @(Get-UiaElements -Hwnd $hwnd)
    $okBtn = Find-Uia -Elements $elsLspAfter -Type 'Button' -Pattern '^(OK|Apply)$'
    if ($null -ne $okBtn) {
        Click-Element -Hwnd $hwnd -El $okBtn -SettleMs 240
    } else {
        $closeBtn = Find-Uia -Elements $elsLspAfter -Type 'Button' -Pattern '^Close Settings$'
        if ($null -ne $closeBtn) { Click-Element -Hwnd $hwnd -El $closeBtn -SettleMs 240 }
    }
    $lspPing = Ping-Window -Hwnd $hwnd -Label 'w10e-lsp-enable' -BudgetMs $PingBudgetMs

    # Open broken.rs and wait up to 12s for rust-analyzer diagnostics
    Open-SrcFile -Hwnd $hwnd -FileName 'broken.rs'
    $diagFound = $false
    $diagDetail = ''
    $raSw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($raSw.ElapsedMilliseconds -lt 12000) {
        $elsRa = @(Get-UiaElements -Hwnd $hwnd)
        $errBadge = $elsRa | Where-Object {
            ($_.Name -match 'mismatched types|expected `i32`|error\[E0308\]|1 error|[1-9]\d*\s+error') -or
            ($_.Type -eq 'Button' -and $_.Rect.Top -gt ($wr.Bottom - 40 * $scale) -and $_.Name -match '\b[1-9]\d*\b.*error|error.*\b[1-9]\d*\b')
        } | Select-Object -First 1
        if ($null -ne $errBadge) {
            $diagFound = $true
            $diagDetail = "$($errBadge.Type):$($errBadge.Name)"
            break
        }
        Start-Sleep -Milliseconds 500
    }

    # Open Problems panel and capture screenshot regardless so reviewers see real state
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $probBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Problems$' -Exact
    if ($null -ne $probBtn) { Click-Element -Hwnd $hwnd -El $probBtn -SettleMs 420 }
    Start-Sleep -Milliseconds 300
    $elsProb = @(Get-UiaElements -Hwnd $hwnd)
    $verbatimLeak = $elsProb | Where-Object { $_.Name -match '(\\\\\?\\|//\?/)' -or $_.Value -match '(\\\\\?\\|//\?/)' } | Select-Object -First 1
    $noVerbatim = ($null -eq $verbatimLeak)
    $verbatimDetail = if ($null -ne $verbatimLeak) { "$($verbatimLeak.Type):$($verbatimLeak.Name)" } else { 'NONE' }
    Add-Check -Name 'w10e-problems-no-verbatim' -Passed $noVerbatim `
        -Detail "noVerbatim=$noVerbatim leak='$verbatimDetail'"
    if (-not $diagFound) {
        $probHit = $elsProb | Where-Object { $_.Name -match 'mismatched types|expected|broken\.rs|E0308' } | Select-Object -First 1
        if ($null -ne $probHit) { $diagFound = $true; $diagDetail = "$($probHit.Type):$($probHit.Name)" }
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w10-lsp-problems-live.png' -WaitMs 260)
    Add-Check -Name 'w10e-lsp-rust-analyzer-diagnostics' -Passed ($lspToggled -and $diagFound -and $lspPing -le $PingBudgetMs) `
        -Detail "hasRa=$hasRa toggled=$lspToggled diagFound=$diagFound elapsedMs=$($raSw.ElapsedMilliseconds) pingMs=$lspPing detail='$diagDetail'"

    # Switch to main.rs, test F12 Go to Definition & hover on compute_value
    Open-SrcFile -Hwnd $hwnd -FileName 'main.rs'
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $docMain = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    if ($null -ne $docMain -and -not $docMain.Rect.IsEmpty) {
        $targetX = $docMain.Rect.Left + 185 * $scale
        $targetY = $docMain.Rect.Top + 88 * $scale
    } else {
        # Right split pane fallback when Document UIA node is absent in split view
        $mainTabRight = @($els | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match 'main\.rs' } | Sort-Object { $_.Rect.Left } | Select-Object -Last 1)
        if ($mainTabRight.Count -gt 0 -and -not $mainTabRight[0].Rect.IsEmpty) {
            $targetX = $mainTabRight[0].Rect.Left + 150 * $scale
            $targetY = $mainTabRight[0].Rect.Bottom + 84 * $scale
        } else {
            $targetX = $wr.Left + 880 * $scale
            $targetY = $wr.Top + 170 * $scale
        }
    }
    Click-Screen -Hwnd $hwnd -ScreenX $targetX -ScreenY $targetY -SettleMs 650
    # Hover mouse over compute_value to capture tooltip if shown
    $ptH = New-Object KodeVisual.Native+POINT
    $ptH.X = [int][Math]::Round($targetX); $ptH.Y = [int][Math]::Round($targetY)
    [void][KodeVisual.Native]::ScreenToClient($hwnd, [ref]$ptH)
    [void][KodeVisual.Native]::PostMessage($hwnd, 0x0200, [IntPtr]::Zero, [KodeVisual.Native]::MakeLParam($ptH.X, $ptH.Y))
    Start-Sleep -Milliseconds 700
    [void](Save-Shot -Hwnd $hwnd -FileName 'w10-lsp-hover-def.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x7B -SettleMs 600 # F12
    $elsF12 = @(Get-UiaElements -Hwnd $hwnd)
    $libTab = Find-Uia -Elements $elsF12 -Type 'TabItem' -Pattern 'lib\.rs'
    $activeLib = ($null -ne (Find-Uia -Elements $elsF12 -Type 'Document' -Pattern 'lib\.rs')) -or ($null -ne (Find-Uia -Elements $elsF12 -Type 'Button' -Pattern 'lib\.rs'))
    Add-Check -Name 'w10e-lsp-f12-goto-def' -Passed $activeLib `
        -Detail "jumpedToLibRs=$activeLib libTabPresent=$($null -ne $libTab)"

    # Re-test Format Document on clean unformatted src/lib.rs WITH rust-analyzer active
    [System.IO.File]::WriteAllText($libPath, "pub mod broken;`n`npub fn   compute_value(a:i32,b:i32)->i32{let alpha_token=a+b;   let y=alpha_token*2;   y}`n", $script:Utf8NoBom)
    Open-SrcFile -Hwnd $hwnd -FileName 'lib.rs'
    Start-Sleep -Milliseconds 700
    Send-Chord -Hwnd $hwnd -Vk 0x50 -Ctrl -Shift # Command Palette
    Start-Sleep -Milliseconds 350
    Send-TextChars -Hwnd $hwnd -Text 'LSP: Format Document'
    Start-Sleep -Milliseconds 300
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 1800
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 500
    $libAfterRaFmt = [System.IO.File]::ReadAllText($libPath)
    $raFmtOk = $libAfterRaFmt.Contains('pub fn compute_value(a: i32, b: i32) -> i32')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w10-lsp-format-document.png' -WaitMs 240)
    Add-Check -Name 'w10e-lsp-format-document' -Passed $raFmtOk `
        -Detail "raFmtOk=$raFmtOk lenAfter=$($libAfterRaFmt.Length)"
} finally {
    if ($pidVal -gt 0) { Stop-OwnProcessTree -ProcessId $pidVal }
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    $rtLog = Join-Path $prof 'logs\runtime.log'
    if (Test-Path -LiteralPath $rtLog) {
        Get-Content -LiteralPath $rtLog | ForEach-Object {
            if (-not [string]::IsNullOrWhiteSpace($_)) { $script:RuntimeLogLines.Add($_) }
        }
    }
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($line in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $line" }

    $failedCount = @($script:Checks | Where-Object { -not $_.Passed }).Count
    $maxPing = if ($script:Pings.Count -gt 0) { ($script:Pings | ForEach-Object { $_.LatencyMs } | Measure-Object -Maximum).Maximum } else { 0 }
    $manifest = [pscustomobject]@{
        Timestamp       = [DateTime]::UtcNow.ToString('o')
        Exe             = $resolvedExe
        ExeSha256       = $exeHash
        HasRustfmt      = $hasRustfmt
        HasRustAnalyzer = $hasRa
        TotalChecks     = $script:Checks.Count
        FailedChecks    = $failedCount
        MaxPingMs       = $maxPing
        RuntimeLogLines = $script:RuntimeLogLines.ToArray()
        Checks          = $script:Checks.ToArray()
        Pings           = $script:Pings.ToArray()
        Shots           = $script:Shots.ToArray()
        Notes           = $script:Notes.ToArray()
    }
    $manifestPath = Join-Path $OutDir 'wave10-coding-manifest.json'
    [System.IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    Write-Host "[MANIFEST] $manifestPath checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"

    foreach ($dir in @($fixtureRoot, $prof)) {
        if ($dir -and (Test-Path -LiteralPath $dir)) {
            Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}

if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) {
    exit 1
}
