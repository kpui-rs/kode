# @author kongweiguang
# Wave 18 live discovery probe: mouse selection (double/triple/drag), clipboard
# round-trip, and multi-layer Escape unwind (LIFO focus restoration).
# Uses an isolated temp Rust fixture (lsp.enabled = false for deterministic timing):
#   1. Double-click `compute_value` -> verify status bar `(13 selected)` & Ctrl+C
#      clipboard == `compute_value` (w18-double-click-word.png).
#   2. Triple-click line 2 -> verify whole line selected & Ctrl+C matches full line.
#   3. Mouse drag selection across line 5 -> Ctrl+C -> move to end -> Ctrl+V ->
#      Ctrl+S -> verify pasted text persisted on disk (w18-drag-copy-paste.png).
#   4. Multi-layer Escape unwind: Find bar (Ctrl+F) + Editor Context Menu / Settings
#      (Ctrl+,) -> step-by-step Escape closes LIFO and returns focus directly to
#      the active editor so typing inserts cleanly (w18-escape-unwind.png).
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
    $OutDir = Join-Path $env:TEMP ('kode-w18-sel-esc-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W18SelNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W18SelNative {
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
Add-Type -AssemblyName System.Windows.Forms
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
    $ok = [W18SelNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'double', 'triple', 'right')][string]$Button = 'left', [int]$SettleMs = 200)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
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
        'triple' {
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
            Start-Sleep -Milliseconds 30
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0203, [IntPtr]1, $lp)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
            Start-Sleep -Milliseconds 30
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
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

function Drag-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$X1, [double]$Y1, [double]$X2, [double]$Y2, [int]$Steps = 10, [int]$SettleMs = 200)
    $lp1 = To-ClientLp -Hwnd $Hwnd -ScreenX $X1 -ScreenY $Y1
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp1)
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp1)
    Start-Sleep -Milliseconds 30
    for ($i = 1; $i -le $Steps; $i++) {
        $t = $i / [double]$Steps
        $sx = $X1 + ($X2 - $X1) * $t
        $sy = $Y1 + ($Y2 - $Y1) * $t
        $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $sx -ScreenY $sy
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]1, $lp)
        Start-Sleep -Milliseconds 18
    }
    $lp2 = To-ClientLp -Hwnd $Hwnd -ScreenX $X2 -ScreenY $Y2
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp2)
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W18SelNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W18SelNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W18SelNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W18SelNative]::KeyLParam(0x10, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W18SelNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W18SelNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 220
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
    }
    Start-Sleep -Milliseconds 160
}

function Get-ClipboardSafe {
    try { return [string][System.Windows.Forms.Clipboard]::GetText() } catch { return '' }
}

function Set-ClipboardSafe {
    param([string]$Text)
    try {
        if ([string]::IsNullOrEmpty($Text)) { [System.Windows.Forms.Clipboard]::Clear() }
        else { [System.Windows.Forms.Clipboard]::SetText($Text) }
    } catch { }
}

function Get-StatusSelected {
    param([Parameter(Mandatory)][object[]]$Elements)
    $hit = $Elements | Where-Object { $_.Name -match 'selected' } | Select-Object -First 1
    if ($null -ne $hit) { return $hit.Name }
    return ''
}

function Test-FindBarOpen {
    param([Parameter(Mandatory)][object[]]$Elements, [double]$MaxBottom)
    $findBoxPattern = '^(Find(\u2026|\.\.\.)?|' + [char]0x67E5 + [char]0x627E + '(\u2026|\.\.\.))$'
    $findBtnPattern = 'Next match|Previous match|Match case|Close Find'
    return ($null -ne ($Elements | Where-Object {
        $_.Type -in @('Button', 'Edit', 'ToggleButton', 'Group', 'Pane', 'Text') -and
        -not $_.Rect.IsEmpty -and
        $_.Rect.Top -lt $MaxBottom -and
        ($_.Name -match $findBoxPattern -or $_.Name -match $findBtnPattern)
    } | Select-Object -First 1))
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

$fixtureRoot = Join-Path $env:TEMP ('kode-w18-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w18-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$prevClip = Get-ClipboardSafe
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    $srcDir = Join-Path $fixtureRoot 'src'
    New-Item -ItemType Directory -Force -Path $srcDir, $prof, $rec | Out-Null
    $mainRs = @'
// Wave 18 selection and escape fixture
pub fn compute_value(a: i32, b: i32) -> i32 {
    let alpha = a + b;
    let beta = alpha * 2;
    let token = "drag_copy_target";
    println!("{token}:{beta}");
    beta
}
'@
    $mainPath = Join-Path $srcDir 'main.rs'
    [System.IO.File]::WriteAllText((Join-Path $fixtureRoot 'Cargo.toml'), "[package]`nname = `"kode_w18`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText($mainPath, $mainRs, $script:Utf8NoBom)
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
  "plugins.autoActivate": false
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
    Start-Sleep -Milliseconds 1400
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)

    # Open src/main.rs via Explorer (wait briefly for async folder expansion)
    $mainItem = $null
    for ($try = 0; $try -lt 15; $try++) {
        $els = @(Get-UiaElements -Hwnd $hwnd)
        $mainItem = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs(\s.*)?$'
        if ($null -ne $mainItem) { break }
        if ($try -eq 0 -or $try -eq 5) {
            $srcItem = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$'
            if ($null -ne $srcItem) {
                Click-Screen -Hwnd $hwnd -ScreenX ($srcItem.Rect.Left + $srcItem.Rect.Width / 2.0) -ScreenY ($srcItem.Rect.Top + $srcItem.Rect.Height / 2.0) -Button 'double' -SettleMs 320
                continue
            }
        }
        Start-Sleep -Milliseconds 180
    }
    if ($null -eq $mainItem) { throw 'src/main.rs not found in Explorer' }
    Click-Screen -Hwnd $hwnd -ScreenX ($mainItem.Rect.Left + $mainItem.Rect.Width / 2.0) -ScreenY ($mainItem.Rect.Top + $mainItem.Rect.Height / 2.0) -Button 'double' -SettleMs 420

    $els = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    if ($null -eq $doc -or $doc.Rect.IsEmpty) { throw 'main.rs Document rect missing' }
    $dx = $doc.Rect.Left
    $dy = $doc.Rect.Top

    # Line 2: `pub fn compute_value(a: i32, b: i32) -> i32 {` (~23px/line, ~8.4px/char at 14px)
    # Use gutter offset ~60px -> `compute_value` starts at char 7 (~119px..228px)
    $line2Y = $dy + 34 * $scale
    $wordX = $dx + 150 * $scale
    $line5Y = $dy + 100 * $scale

    # ===== 1. Double-click word select =====
    Write-Host '=== 1. Double-click word select ==='
    Set-ClipboardSafe -Text ''
    Click-Screen -Hwnd $hwnd -ScreenX $wordX -ScreenY $line2Y -Button 'double' -SettleMs 240
    $elsDbl = @(Get-UiaElements -Hwnd $hwnd)
    $statusDbl = Get-StatusSelected -Elements $elsDbl
    Send-Chord -Hwnd $hwnd -Vk 0x43 -Ctrl # Ctrl+C
    $clipDbl = Get-ClipboardSafe
    [void](Save-Shot -Hwnd $hwnd -FileName 'w18-double-click-word.png' -WaitMs 220)
    $dblPass = ($clipDbl -eq 'compute_value') -and ($statusDbl -match '13 selected')
    Add-Check -Name 'w18-double-click-word' -Passed $dblPass `
        -Detail "clip='$clipDbl' status='$statusDbl'"

    # Wait past Win32 double-click window so triple-click starts a fresh click streak
    Start-Sleep -Milliseconds 650

    # ===== 2. Triple-click line select =====
    Write-Host '=== 2. Triple-click line select ==='
    Set-ClipboardSafe -Text ''
    Click-Screen -Hwnd $hwnd -ScreenX $wordX -ScreenY $line2Y -Button 'triple' -SettleMs 240
    $elsTri = @(Get-UiaElements -Hwnd $hwnd)
    $statusTri = Get-StatusSelected -Elements $elsTri
    Send-Chord -Hwnd $hwnd -Vk 0x43 -Ctrl # Ctrl+C
    $clipTri = (Get-ClipboardSafe).TrimEnd("`r", "`n")
    $expectedLine2 = 'pub fn compute_value(a: i32, b: i32) -> i32 {'
    $triPass = ($clipTri -eq $expectedLine2) -and ($statusTri -match 'selected')
    Add-Check -Name 'w18-triple-click-line' -Passed $triPass `
        -Detail "clip='$clipTri' status='$statusTri'"

    # ===== 3. Mouse drag selection + Ctrl+C / Ctrl+V round-trip =====
    Write-Host '=== 3. Mouse drag selection + Ctrl+C / Ctrl+V ==='
    Set-ClipboardSafe -Text ''
    # Drag across line 5 (`    let token = "drag_copy_target";`) around `"drag_copy_target"`
    Drag-Screen -Hwnd $hwnd -X1 ($dx + 145 * $scale) -Y1 $line5Y -X2 ($dx + 320 * $scale) -Y2 $line5Y -Steps 12 -SettleMs 240
    $elsDrag = @(Get-UiaElements -Hwnd $hwnd)
    $statusDrag = Get-StatusSelected -Elements $elsDrag
    Send-Chord -Hwnd $hwnd -Vk 0x43 -Ctrl # Ctrl+C
    $clipDrag = Get-ClipboardSafe
    [void](Save-Shot -Hwnd $hwnd -FileName 'w18-drag-copy-paste.png' -WaitMs 220)
    # Move to end of file (Ctrl+End), newline, paste, save
    Send-Chord -Hwnd $hwnd -Vk 0x23 -Ctrl # Ctrl+End
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 100
    Send-TextChars -Hwnd $hwnd -Text '// PASTED:'
    Send-Chord -Hwnd $hwnd -Vk 0x56 -Ctrl # Ctrl+V
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl # Ctrl+S
    Start-Sleep -Milliseconds 320
    $afterPaste = [System.IO.File]::ReadAllText($mainPath)
    $line5Intact = $afterPaste.Contains('let token = "drag_copy_target";')
    $pastedAtEof = $afterPaste.TrimEnd("`r", "`n").EndsWith("// PASTED:$clipDrag")
    $dragOk = (-not [string]::IsNullOrEmpty($clipDrag)) -and $line5Intact -and $pastedAtEof
    Add-Check -Name 'w18-drag-copy-paste' -Passed $dragOk `
        -Detail "clip='$clipDrag' status='$statusDrag' line5Intact=$line5Intact pastedAtEof=$pastedAtEof"

    # ===== 4. Multi-layer Escape unwind (LIFO) =====
    Write-Host '=== 4. Multi-layer Escape unwind ==='
    $findMaxBottom = $dy + 140 * $scale
    # Layer 1: Find bar (Ctrl+F)
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl # Ctrl+F
    Start-Sleep -Milliseconds 300
    $elsF1 = @(Get-UiaElements -Hwnd $hwnd)
    $findOpen1 = Test-FindBarOpen -Elements $elsF1 -MaxBottom $findMaxBottom

    # Layer 2: Editor Context Menu on top of Find bar
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 200 * $scale) -ScreenY ($dy + 180 * $scale) -Button 'right' -SettleMs 280
    $elsM = @(Get-UiaElements -Hwnd $hwnd)
    $menuOpen = ($null -ne ($elsM | Where-Object { $_.Type -eq 'MenuItem' } | Select-Object -First 1))

    # Escape #1 -> closes Menu ONLY, Find bar stays open!
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    $elsE1 = @(Get-UiaElements -Hwnd $hwnd)
    $menuAfterE1 = ($null -ne ($elsE1 | Where-Object { $_.Type -eq 'MenuItem' } | Select-Object -First 1))
    $findAfterE1 = Test-FindBarOpen -Elements $elsE1 -MaxBottom $findMaxBottom

    # Layer 3: Settings Modal (Ctrl+,) on top of Find bar
    Send-Chord -Hwnd $hwnd -Vk 0xBC -Ctrl
    Start-Sleep -Milliseconds 400
    $elsSet = @(Get-UiaElements -Hwnd $hwnd)
    $setOpen = ($null -ne ($elsSet | Where-Object { $_.Name -match 'Settings –|Search settings' } | Select-Object -First 1))

    # Escape #2 -> closes Settings ONLY, Find bar stays open!
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 260
    $elsE2 = @(Get-UiaElements -Hwnd $hwnd)
    $setAfterE2 = ($null -ne ($elsE2 | Where-Object { $_.Name -match 'Settings –|Search settings' } | Select-Object -First 1))
    $findAfterE2 = Test-FindBarOpen -Elements $elsE2 -MaxBottom $findMaxBottom

    # Escape #3 -> closes Find bar!
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 260
    $elsE3 = @(Get-UiaElements -Hwnd $hwnd)
    $findAfterE3 = Test-FindBarOpen -Elements $elsE3 -MaxBottom $findMaxBottom

    # Verify keyboard focus returned directly to active Editor AND Ctrl+End lands at EOF!
    Send-Chord -Hwnd $hwnd -Vk 0x23 -Ctrl # Ctrl+End
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 100
    Send-TextChars -Hwnd $hwnd -Text '// ESC_FOCUS_OK'
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl # Ctrl+S
    Start-Sleep -Milliseconds 300
    $afterEsc = [System.IO.File]::ReadAllText($mainPath)
    $focusOk = $afterEsc.Contains('let token = "drag_copy_target";') -and $afterEsc.TrimEnd("`r", "`n").EndsWith('// ESC_FOCUS_OK')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w18-escape-unwind.png' -WaitMs 240)
    $escPass = $findOpen1 -and $menuOpen -and (-not $menuAfterE1) -and $findAfterE1 -and $setOpen -and (-not $setAfterE2) -and $findAfterE2 -and (-not $findAfterE3) -and $focusOk
    Add-Check -Name 'w18-escape-unwind' -Passed $escPass `
        -Detail "find1=$findOpen1 menu=$menuOpen e1(menuClosed=$(-not $menuAfterE1),findKept=$findAfterE1) set=$setOpen e2(setClosed=$(-not $setAfterE2),findKept=$findAfterE2) e3(findClosed=$(-not $findAfterE3)) focusOk=$focusOk"
} finally {
    Set-ClipboardSafe -Text $prevClip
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
    $mp = Join-Path $OutDir 'wave18-sel-esc-manifest.json'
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
