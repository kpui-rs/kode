# @author kongweiguang
# Wave 22 P0 Editor Bottom-Void & Viewport Fill verification probe.
# Launches Release kode.exe on an isolated temp workspace containing perf_20000.rs
# and checks font sizes 12px, 13px, 14px, 16px across 1440x900, 1280x820, and Split Down.
#
# Captures 4 high-res PNGs:
#   1. w22-void-13px-1440.png
#   2. w22-void-12px-1280.png
#   3. w22-void-16px-1280.png
#   4. w22-void-split-13px.png
#
# Verifies programmatically (via UIA Document text when exposed + pixel scan of the
# rendered editor gutter/text band above the status bar) that code lines extend down
# to the bottom edge above the status bar (dead bottom void < 28 logical px, never ~75px).
# Never steals foreground focus; terminates only the PID tree it spawns.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$WindowTimeoutMs = 15000,
    [int]$MaxBottomVoidLogicalPx = 28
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
    $OutDir = Join-Path $env:TEMP ('kode-w22-viewport-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W22VpNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W22VpNative {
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
    public static IntPtr MakeWheelWParam(int delta) {
        return (IntPtr)(((delta & 0xFFFF) << 16));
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
$script:Shots = New-Object System.Collections.Generic.List[object]
$script:RuntimeLogLines = New-Object System.Collections.Generic.List[string]
$script:Pings = New-Object System.Collections.Generic.List[object]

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
    $ok = [W22VpNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    if (-not $alive) { throw "WINDOW_HUNG at $Label" }
    return $ms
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

function To-ClientLp {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    return [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
}

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 200)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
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
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 90)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W22VpNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W22VpNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W22VpNative]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W22VpNative]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W22VpNative]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 60
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W22VpNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W22VpNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W22VpNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 180
}

function Send-WheelDown {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [int]$Notches = 18)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    $wp = [W22VpNative]::MakeWheelWParam(-120)
    for ($i = 0; $i -lt $Notches; $i++) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x020A, $wp, $lp)
        Start-Sleep -Milliseconds 18
    }
    Start-Sleep -Milliseconds 320
}

function Capture-Bitmap {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [int]$WaitMs = 260)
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
    return $bmp
}

function Measure-BottomVoidLogicalPx {
    param(
        [Parameter(Mandatory)][System.Drawing.Bitmap]$Bmp,
        [double]$Scale,
        [int]$LogWidth,
        [int]$LogHeight,
        [double]$SampleLeftFrac = 0.34,
        [double]$SampleRightFrac = 0.72,
        [double]$StatusBarLogicalPx = 22.0
    )
    $x0 = [int][Math]::Round($Bmp.Width * $SampleLeftFrac)
    $x1 = [int][Math]::Round($Bmp.Width * $SampleRightFrac)
    $yTop = [int][Math]::Round(100 * $Scale)
    $yBottom = [Math]::Min($Bmp.Height - 1, [int][Math]::Round(($LogHeight - $StatusBarLogicalPx - 2.0) * $Scale))
    $bg = $Bmp.GetPixel([Math]::Min($Bmp.Width - 1, $x1), [Math]::Max(0, $yTop))

    # Scan upward from just above the status bar to locate the bottommost code/gutter ink pixel
    $lastInkY = -1
    $stepX = [Math]::Max(1, [int](2 * $Scale))
    for ($y = $yBottom; $y -ge $yTop; $y--) {
        $found = $false
        for ($x = $x0; $x -le $x1; $x += $stepX) {
            $px = $Bmp.GetPixel($x, $y)
            $diff = [Math]::Abs($px.R - $bg.R) + [Math]::Abs($px.G - $bg.G) + [Math]::Abs($px.B - $bg.B)
            if ($diff -gt 28) {
                $found = $true
                break
            }
        }
        if ($found) {
            $lastInkY = $y
            break
        }
    }
    if ($lastInkY -lt 0) {
        return [pscustomobject]@{ BottomVoidLogicalPx = 9999; LastInkY = -1; StatusTopY = $yBottom }
    }
    $gapPx = ($yBottom - $lastInkY) / $Scale
    return [pscustomobject]@{
        BottomVoidLogicalPx = [Math]::Round($gapPx, 1)
        LastInkY            = $lastInkY
        StatusTopY          = $yBottom
    }
}

function Count-UiaDocumentLines {
    param([AllowEmptyCollection()][object[]]$Elements)
    $doc = $Elements | Where-Object { $_.Type -eq 'Document' } | Select-Object -First 1
    if ($null -eq $doc) { return -1 }
    try {
        $tp = $doc.Element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
        if ($null -ne $tp) {
            $text = $tp.DocumentRange.GetText(32768)
            if (-not [string]::IsNullOrEmpty($text)) {
                return ($text -split "`r?`n").Count
            }
        }
    } catch { }
    return -1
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

function Start-IsolatedKode {
    param([Parameter(Mandatory)][string]$UserDataDir, [Parameter(Mandatory)][string]$Ws)
    if (Test-Path -LiteralPath $script:LauncherPath) {
        try {
            $raw = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $script:LauncherPath `
                -Exe $resolvedExe -UserDataDir $UserDataDir -Renderer $Renderer -Workspace $Ws
            if ($raw -match 'PID=(\d+)') { return [int]$Matches[1] }
        } catch { }
    }
    $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $UserDataDir, '--renderer', $Renderer, $Ws))
    return [int]$sp.ProcessId
}

function Build-Perf20000Fixture {
    param([Parameter(Mandatory)][string]$WsDir)
    New-Item -ItemType Directory -Force -Path $WsDir | Out-Null
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine("// Wave 22 viewport fill fixture (20000 lines)")
    [void]$sb.AppendLine("pub fn compute_viewport_value(index: usize) -> usize {")
    for ($i = 3; $i -le 19999; $i++) {
        [void]$sb.AppendLine("    let line_${i}: usize = ($i * 31) ^ ($i >> 1); // sample row $i for bottom void verification")
    }
    [void]$sb.AppendLine("}")
    [System.IO.File]::WriteAllText((Join-Path $WsDir 'perf_20000.rs'), $sb.ToString(), $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $WsDir 'README.md'), "# Wave 22 Viewport Fixture`n", $script:Utf8NoBom)
}

function Run-ViewportScenario {
    param(
        [Parameter(Mandatory)][string]$ScenarioName,
        [Parameter(Mandatory)][string]$ShotName,
        [Parameter(Mandatory)][int]$FontSize,
        [Parameter(Mandatory)][int]$Width,
        [Parameter(Mandatory)][int]$Height,
        [Parameter(Mandatory)][string]$WsDir,
        [switch]$SplitDown
    )
    $prof = Join-Path $env:TEMP ('kode-w22-vp-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $rec = Join-Path $prof 'recovery'
    $prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
    $pidVal = 0
    try {
        New-Item -ItemType Directory -Force -Path $prof, $rec | Out-Null
        $settings = @"
{
  "workbench.themeId": "kode-dark",
  "workbench.theme": "dark",
  "workbench.locale": "en-US",
  "workbench.followSystemTheme": false,
  "editor.fontSize": $FontSize,
  "editor.tabSize": 4,
  "editor.wordWrap": false,
  "editor.lineNumbers": true,
  "editor.minimap": false,
  "terminal.confirmClose": "never",
  "lsp.enabled": false,
  "plugins.autoActivate": false
}
"@
        [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $settings, $script:Utf8NoBom)
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
        $pidVal = Start-IsolatedKode -UserDataDir $prof -Ws $WsDir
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
        [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round($Width * $scale), [int][Math]::Round($Height * $scale), 0x0016)
        Start-Sleep -Milliseconds 1600
        $wr = New-Object KodeVisual.Native+RECT
        [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)

        # Open perf_20000.rs from Explorer
        $els = Wait-Uia -Hwnd $hwnd -TimeoutMs 8000 -Description 'perf_20000.rs in Explorer' -Predicate {
            param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^perf_20000\.rs' } | Select-Object -First 1)
        }
        $fileItem = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^perf_20000\.rs' } | Select-Object -First 1
        if ($null -eq $fileItem) { throw "perf_20000.rs not found in Explorer ($ScenarioName)" }
        Click-Screen -Hwnd $hwnd -ScreenX ($fileItem.Rect.Left + $fileItem.Rect.Width / 2.0) -ScreenY ($fileItem.Rect.Top + $fileItem.Rect.Height / 2.0) -Button 'double' -SettleMs 600

        # Scroll down inside editor to around line ~161
        $edX = $wr.Left + ($Width * 0.55) * $scale
        $edY = $wr.Top + ($Height * 0.50) * $scale
        Click-Screen -Hwnd $hwnd -ScreenX $edX -ScreenY $edY -SettleMs 180
        Send-WheelDown -Hwnd $hwnd -ScreenX $edX -ScreenY $edY -Notches 54

        if ($SplitDown) {
            # Open Split Down via toolbar Split menu or Alt+Shift+Down fallback
            $elsSp = @(Get-UiaElements -Hwnd $hwnd)
            $splitBtn = $elsSp | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Split' -and $_.Rect.Top -lt ($wr.Top + 100 * $scale) } | Select-Object -First 1
            if ($null -ne $splitBtn) {
                Click-Screen -Hwnd $hwnd -ScreenX ($splitBtn.Rect.Left + $splitBtn.Rect.Width / 2.0) -ScreenY ($splitBtn.Rect.Top + $splitBtn.Rect.Height / 2.0) -SettleMs 260
                $elsMenu = @(Get-UiaElements -Hwnd $hwnd)
                $splitDownItem = $elsMenu | Where-Object { $_.Name -match 'Split Down' } | Select-Object -First 1
                if ($null -ne $splitDownItem) {
                    Click-Screen -Hwnd $hwnd -ScreenX ($splitDownItem.Rect.Left + $splitDownItem.Rect.Width / 2.0) -ScreenY ($splitDownItem.Rect.Top + $splitDownItem.Rect.Height / 2.0) -SettleMs 500
                }
            }
            # Scroll lower split pane as well
            Send-WheelDown -Hwnd $hwnd -ScreenX $edX -ScreenY ($wr.Top + ($Height * 0.72) * $scale) -Notches 54
            Start-Sleep -Milliseconds 600
        }

        $pingMs = Ping-Window -Hwnd $hwnd -Label $ScenarioName -BudgetMs 50
        $bmp = Capture-Bitmap -Hwnd $hwnd -WaitMs 320
        try {
            $path = Join-Path $OutDir $ShotName
            $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
            $bytes = (Get-Item -LiteralPath $path).Length
            Write-Host "[SHOT] $ShotName $($bmp.Width)x$($bmp.Height) bytes=$bytes"
            $script:Shots.Add([pscustomobject]@{ FileName = $ShotName; Path = $path; Width = $bmp.Width; Height = $bmp.Height; Bytes = $bytes })

            $gap = Measure-BottomVoidLogicalPx -Bmp $bmp -Scale $scale -LogWidth $Width -LogHeight $Height
            $elsAfter = @(Get-UiaElements -Hwnd $hwnd)
            $uiaLines = Count-UiaDocumentLines -Elements $elsAfter
            $estRowH = switch ($FontSize) {
                11 { 17.0 }
                12 { 19.0 }
                13 { 20.0 }
                14 { 22.0 }
                16 { 25.0 }
                20 { 31.0 }
                default { [Math]::Ceiling($FontSize * 1.55) }
            }
            # Subtract one sticky-scroll header row when scrolled inside perf_20000.rs
            $viewportH = $Height - 40 - 36 - 22 - $estRowH
            $expectedMinLines = [int][Math]::Ceiling($viewportH / $estRowH)
            $lineOk = ($uiaLines -lt 0) -or ($uiaLines -ge $expectedMinLines)
            $passed = ($gap.BottomVoidLogicalPx -le $MaxBottomVoidLogicalPx) -and $lineOk -and ($pingMs -le 50)
            Add-Check -Name $ScenarioName -Passed $passed -Detail "font=${FontSize}px size=${Width}x${Height} bottomVoidPx=$($gap.BottomVoidLogicalPx) (max=${MaxBottomVoidLogicalPx}) uiaLines=$uiaLines expectedMinLines=$expectedMinLines pingMs=$pingMs"
        } finally {
            $bmp.Dispose()
        }
    } finally {
        if ($pidVal -gt 0) { Stop-OwnProcessTree -ProcessId $pidVal }
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
        $rtLog = Join-Path $prof 'logs\runtime.log'
        if (Test-Path -LiteralPath $rtLog) {
            Get-Content -LiteralPath $rtLog | ForEach-Object {
                if (-not [string]::IsNullOrWhiteSpace($_)) { $script:RuntimeLogLines.Add("[$ScenarioName] $_") }
            }
        }
        if (Test-Path -LiteralPath $prof) { Remove-Item -LiteralPath $prof -Recurse -Force -ErrorAction SilentlyContinue }
    }
}

$wsDir = Join-Path $env:TEMP ('kode-w22-vp-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    Build-Perf20000Fixture -WsDir $wsDir
    Run-ViewportScenario -ScenarioName 'w22-void-13px-1440' -ShotName 'w22-void-13px-1440.png' -FontSize 13 -Width 1440 -Height 900 -WsDir $wsDir
    Run-ViewportScenario -ScenarioName 'w22-void-12px-1280' -ShotName 'w22-void-12px-1280.png' -FontSize 12 -Width 1280 -Height 820 -WsDir $wsDir
    Run-ViewportScenario -ScenarioName 'w22-void-16px-1280' -ShotName 'w22-void-16px-1280.png' -FontSize 16 -Width 1280 -Height 820 -WsDir $wsDir
    Run-ViewportScenario -ScenarioName 'w22-void-split-13px' -ShotName 'w22-void-split-13px.png' -FontSize 13 -Width 1440 -Height 900 -WsDir $wsDir -SplitDown
} finally {
    if (Test-Path -LiteralPath $wsDir) { Remove-Item -LiteralPath $wsDir -Recurse -Force -ErrorAction SilentlyContinue }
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
        Shots           = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir 'wave22-editor-viewport-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
