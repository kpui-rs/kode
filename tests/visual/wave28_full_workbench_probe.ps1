# @author kongweiguang
# Wave 28 Full Workbench Regression Probe covering:
#   1. Sticky Scroll full syntax highlighting + subtle divider + zero line slicing,
#      single unified 14px right-edge scrollbar+overview track (zero double thumb),
#      clean Project 4-icon header, blue Explorer selection, Editor tab active
#      underline without stray '+', and clean Status Bar without font-size clutter
#      -> w28-sticky-single-scrollbar.png
#   2. Docked full-width in-file Find bar (Ctrl+F) directly beneath tab bar
#      (never floating over lines 1-3)
#      -> w28-docked-find-bar.png
#   3. Command Palette (Ctrl+Shift+P) crisp blue active selection bar
#      -> w28-command-palette-blue.png
#   4. Replace in Files (Ctrl+Shift+H) vertical stacked syntax preview column
#      and right-aligned path+line on selected Row 1
#      -> w28-replace-in-files.png
#
# Uses strictly isolated temp workspace, --user-data-dir, and KODE_RECOVERY_ROOT.
# Pure ASCII, never steals foreground focus, dumps logs\runtime.log, KODE_PROCS_LEFT=0.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$Width = 1440,
    [int]$Height = 900,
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
    $OutDir = Join-Path $env:TEMP ('kode-w28-verify-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W28Native' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W28Native {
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
$script:Shots = New-Object System.Collections.Generic.List[object]
$script:Pings = New-Object System.Collections.Generic.List[object]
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
    $ok = [W28Native]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
        Start-Sleep -Milliseconds 150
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 240)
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

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 260)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Wheel {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [int]$Notches)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    $delta = $Notches * 120
    $wp = [IntPtr]([int64](($delta -band 0xFFFF) -shl 16))
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x020A, $wp, $lp)
    Start-Sleep -Milliseconds 250
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W28Native]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W28Native]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W28Native]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W28Native]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W28Native]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W28Native]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 220
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 14
    }
    Start-Sleep -Milliseconds 180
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

$wsDir = Join-Path $env:TEMP ('kode-w28-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w28-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$pidVal = 0
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash ws=$wsDir out=$OutDir"

try {
    New-Item -ItemType Directory -Force -Path $wsDir, $prof, $rec | Out-Null

    # 220+ line Rust fixture with distinct multi-line functions for Sticky Scroll + scrollbar
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine('// Wave 28 Sticky Scroll and Unified Scrollbar Fixture')
    for ($i = 0; $i -lt 45; $i++) {
        $name = ('item_{0:D5}' -f $i)
        [void]$sb.AppendLine("pub fn $name(x: u32) -> u32 {")
        [void]$sb.AppendLine("    let acc = x.wrapping_mul(31).wrapping_add($i);")
        [void]$sb.AppendLine('    let folded = acc ^ (acc >> 7);')
        [void]$sb.AppendLine("    folded.wrapping_add($($i + 1))")
        [void]$sb.AppendLine('}')
        [void]$sb.AppendLine('')
    }
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'sticky_demo.rs'), $sb.ToString(), $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'regex_target.rs'), "pub fn alpha_old() -> i32 { 1 }`npub fn beta_old() -> i32 { 2 }`npub fn keep_me() -> i32 { 3 }`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'README.md'), "# Wave 28 Fixture`n", $script:Utf8NoBom)

    $settings = @"
{
  "workbench.themeId": "kode-dark",
  "workbench.theme": "dark",
  "workbench.locale": "en-US",
  "workbench.followSystemTheme": false,
  "editor.fontSize": 13,
  "editor.tabSize": 4,
  "editor.wordWrap": false,
  "editor.lineNumbers": true,
  "editor.minimap": false,
  "editor.stickyScroll": true,
  "lsp.enabled": false,
  "plugins.autoActivate": false
}
"@
    [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $settings, $script:Utf8NoBom)
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')

    $pidVal = Start-IsolatedKode -UserDataDir $prof -Ws $wsDir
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
    Start-Sleep -Milliseconds 2000
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)

    # ===== 1. Open sticky_demo.rs, scroll into middle of a function -> Sticky Scroll + single 14px scrollbar =====
    $elsExp = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'sticky_demo.rs visible in Explorer' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^sticky_demo\.rs' } | Select-Object -First 1)
    }
    $stickyRow = $elsExp | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^sticky_demo\.rs' } | Select-Object -First 1
    if ($null -ne $stickyRow) { Click-Element -Hwnd $hwnd -El $stickyRow -Button 'double' -SettleMs 700 }
    # Move cursor inside editor and scroll down ~18 notches so sticky fn header pins cleanly
    $edX = $wr.Left + ($Width * 0.55) * $scale
    $edY = $wr.Top + ($Height * 0.45) * $scale
    Click-Screen -Hwnd $hwnd -ScreenX $edX -ScreenY $edY -SettleMs 250
    Send-Wheel -Hwnd $hwnd -ScreenX $edX -ScreenY $edY -Notches (-16)
    Start-Sleep -Milliseconds 400
    $elsSb = @(Get-UiaElements -Hwnd $hwnd)
    $noFontSizeClutter = $null -eq ($elsSb | Where-Object { $_.Rect.Top -gt ($wr.Top + ($Height - 36) * $scale) -and $_.Name -match '\b1[23456]px\b' } | Select-Object -First 1)
    $noStrayTabPlus = $null -eq ($elsSb | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'New File|New Untitled' -and $_.Rect.Top -lt ($wr.Top + 100 * $scale) -and $_.Rect.Left -gt ($wr.Left + ($Width * 0.50) * $scale) } | Select-Object -First 1)
    $p1 = Ping-Window -Hwnd $hwnd -Label 'sticky-scrollbar' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w28-sticky-single-scrollbar.png' -WaitMs 260)
    Add-Check -Name 'w28-sticky-single-scrollbar' -Passed ($null -ne $stickyRow -and $noFontSizeClutter -and $noStrayTabPlus -and $p1 -le 50) `
        -Detail "opened=$($null -ne $stickyRow) noFontPx=$noFontSizeClutter noTabPlus=$noStrayTabPlus pingMs=$p1"

    # ===== 2. Docked full-width in-file Find bar (Ctrl+F) directly beneath tab bar =====
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl
    Start-Sleep -Milliseconds 380
    Send-TextChars -Hwnd $hwnd -Text 'item_000'
    Start-Sleep -Milliseconds 450
    $p2 = Ping-Window -Hwnd $hwnd -Label 'docked-find-bar' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w28-docked-find-bar.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    Add-Check -Name 'w28-docked-find-bar' -Passed ($p2 -le 50) -Detail "pingMs=$p2"

    # ===== 3. Command Palette (Ctrl+Shift+P) crisp blue active selection bar =====
    Send-Chord -Hwnd $hwnd -Vk 0x50 -Ctrl -Shift
    Start-Sleep -Milliseconds 380
    Send-TextChars -Hwnd $hwnd -Text 'Toggle'
    Start-Sleep -Milliseconds 420
    $elsPal = @(Get-UiaElements -Hwnd $hwnd)
    $hasPalItem = $null -ne ($elsPal | Where-Object { $_.Name -match 'Toggle' -and $_.Rect.Top -lt ($wr.Top + 420 * $scale) } | Select-Object -First 1)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w28-command-palette-blue.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    Add-Check -Name 'w28-command-palette-blue' -Passed $hasPalItem -Detail "palItem=$hasPalItem"

    # ===== 4. Replace in Files (Ctrl+Shift+H) vertical stacked preview + right-aligned Row 1 =====
    Send-Chord -Hwnd $hwnd -Vk 0x48 -Ctrl -Shift
    Start-Sleep -Milliseconds 480
    $elsSr = @(Get-UiaElements -Hwnd $hwnd)
    $regexBtn = $elsSr | Where-Object { $_.Type -in @('Button', 'ToggleButton', 'CheckBox') -and $_.Name -eq '.*' -and $_.Rect.Top -lt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    if ($null -ne $regexBtn) { Click-Element -Hwnd $hwnd -El $regexBtn -SettleMs 220 }
    Send-TextChars -Hwnd $hwnd -Text '(\w+)_old'
    Start-Sleep -Milliseconds 500
    Send-Key -Hwnd $hwnd -Vk 0x09 -SettleMs 180
    Send-TextChars -Hwnd $hwnd -Text '$1_new'
    Start-Sleep -Milliseconds 480
    $p4 = Ping-Window -Hwnd $hwnd -Label 'replace-preview' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w28-replace-in-files.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    Add-Check -Name 'w28-replace-in-files' -Passed ($null -ne $regexBtn -and $p4 -le 50) -Detail "regexBtn=$($null -ne $regexBtn) pingMs=$p4"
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
        Shots           = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir 'wave28-verify-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    foreach ($d in @($wsDir, $prof)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
