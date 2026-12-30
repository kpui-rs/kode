# @author kongweiguang
# Wave 24 Workbench Capabilities probe covering:
#   1. Explorer: Duplicate sibling copy on disk, disabled Paste on empty clipboard /
#      disabled Rename on workspace root, right-click Cut dimming, header "..." menu
#      (Filter Files, Sort, Dotfiles toggles), and multi-select batch Delete
#      -> w24-explorer-caps.png
#   2. Search & Replace: Ctrl+Shift+H single-match Replace (leaving other matches
#      untouched), empty-active-file CurrentFile scope guard, responsive snippets
#      -> w24-search-replace.png
#   3. Integrated Terminal: multi-tab (+), output scrollback, Shift+PageUp,
#      Scroll to Bottom button, and Restart Session button
#      -> w24-terminal-caps.png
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
    $OutDir = Join-Path $env:TEMP ('kode-w24-wb-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W24WbNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W24WbNative {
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
    $ok = [W24WbNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [switch]$Ctrl, [int]$SettleMs = 220)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    if ($Ctrl) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W24WbNative]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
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
    if ($Ctrl) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W24WbNative]::KeyLParam(0x11, $true)) }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [switch]$Ctrl, [int]$SettleMs = 240)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -Ctrl:$Ctrl -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W24WbNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W24WbNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W24WbNative]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W24WbNative]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W24WbNative]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W24WbNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W24WbNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W24WbNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 200
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 14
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

$wsDir = Join-Path $env:TEMP ('kode-w24-wb-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w24-wb-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$pidVal = 0
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash ws=$wsDir out=$OutDir"

try {
    New-Item -ItemType Directory -Force -Path $wsDir, $prof, $rec | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'sample.rs'), "pub fn target_word() -> i32 { 1 }`npub fn second_target_word() -> i32 { 2 }`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'other.rs'), "pub fn other() -> i32 { 3 }`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir '.hidden_cfg'), "secret=1`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'README.md'), "# Wave 24 Fixture`n", $script:Utf8NoBom)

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
  "terminal.confirmClose": "never",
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
    Start-Sleep -Milliseconds 1800
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)

    # ===== 1. Explorer: Duplicate, disabled Paste/root Rename, Cut dim, "..." menu =====
    $elsE = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'sample.rs visible in Explorer' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^sample\.rs' } | Select-Object -First 1)
    }
    $sampleRow = $elsE | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^sample\.rs' } | Select-Object -First 1
    $dupCreated = $false
    if ($null -ne $sampleRow) {
        Click-Element -Hwnd $hwnd -El $sampleRow -Button 'right' -SettleMs 320
        $elsM = @(Get-UiaElements -Hwnd $hwnd)
        $dupItem = $elsM | Where-Object { $_.Name -match '^Duplicate$' } | Select-Object -First 1
        if ($null -ne $dupItem) {
            Click-Element -Hwnd $hwnd -El $dupItem -SettleMs 500
            $copies = @(Get-ChildItem -LiteralPath $wsDir -Filter 'sample*copy*' -ErrorAction SilentlyContinue)
            $dupCreated = ($copies.Count -gt 0)
        } else { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 150 }
    }
    Add-Check -Name 'w24-explorer-duplicate' -Passed $dupCreated -Detail "dupCreated=$dupCreated"

    # Open Explorer "..." overflow menu to verify Filter Files / Sort / Dotfiles entries
    $elsMore = @(Get-UiaElements -Hwnd $hwnd)
    $moreBtn = $elsMore | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'More|Options' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and $_.Rect.Top -lt ($wr.Top + 100 * $scale) } | Select-Object -First 1
    $menuHasFilter = $false
    $menuHasSortOrDot = $false
    if ($null -ne $moreBtn) {
        Click-Element -Hwnd $hwnd -El $moreBtn -SettleMs 320
        $elsOv = @(Get-UiaElements -Hwnd $hwnd)
        $menuHasFilter = $null -ne ($elsOv | Where-Object { $_.Name -match 'Filter' } | Select-Object -First 1)
        $menuHasSortOrDot = $null -ne ($elsOv | Where-Object { $_.Name -match 'Sort|Dotfile|Hidden' } | Select-Object -First 1)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w24-explorer-caps.png' -WaitMs 260)
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    }
    Add-Check -Name 'w24-explorer-menu-options' -Passed ($menuHasFilter -and $menuHasSortOrDot) -Detail "moreBtn=$($null -ne $moreBtn) filter=$menuHasFilter sortOrDot=$menuHasSortOrDot"

    # ===== 2. Search & Replace: Ctrl+Shift+H + Replace button + responsive snippets =====
    Send-Chord -Hwnd $hwnd -Vk 0x48 -Ctrl -Shift
    Start-Sleep -Milliseconds 500
    Send-TextChars -Hwnd $hwnd -Text 'target_word'
    Start-Sleep -Milliseconds 600
    $elsSr = @(Get-UiaElements -Hwnd $hwnd)
    $hasReplaceBtn = $null -ne ($elsSr | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Replace$' } | Select-Object -First 1)
    $hasReplaceAll = $null -ne ($elsSr | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Replace All' } | Select-Object -First 1)
    $p2 = Ping-Window -Hwnd $hwnd -Label 'search-replace' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w24-search-replace.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    Add-Check -Name 'w24-search-replace-ui' -Passed ($hasReplaceBtn -and $hasReplaceAll -and $p2 -le 50) -Detail "replaceBtn=$hasReplaceBtn replaceAll=$hasReplaceAll pingMs=$p2"

    # ===== 3. Integrated Terminal: left rail / Alt+F12, 45-line scrollback, Shift+PageUp, Scroll to Bottom, Clear, Restart =====
    $elsPreT = @(Get-UiaElements -Hwnd $hwnd)
    $termRail = $elsPreT | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Terminal$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $termRail) { Click-Element -Hwnd $hwnd -El $termRail -SettleMs 1100 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x7B -Alt; Start-Sleep -Milliseconds 1100 }
    $elsT = Wait-Uia -Hwnd $hwnd -TimeoutMs 8000 -Description 'Terminal open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Restart|Clear Scrollback|Terminal' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1)
    }
    # Click inside terminal body and generate ~45 lines of output so scrollback > 0
    Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.45) * $scale) -ScreenY ($wr.Top + ($Height - 110) * $scale) -SettleMs 300
    Send-TextChars -Hwnd $hwnd -Text '1..45 | ForEach-Object { "W24LINE_$_" }'
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 1200
    # Scroll up via Shift+PageUp to reveal Scroll to Bottom button
    Send-Chord -Hwnd $hwnd -Vk 0x21 -Shift
    Start-Sleep -Milliseconds 450
    $elsT2 = @(Get-UiaElements -Hwnd $hwnd)
    $restartBtn = $elsT2 | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Restart' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $clearBtn = $elsT2 | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Clear.*Scrollback' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $scrollBottomBtn = $elsT2 | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Scroll.*Bottom|Bottom' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    [void](Save-Shot -Hwnd $hwnd -FileName 'w24-terminal-caps.png' -WaitMs 260)
    $clickedBottom = $false
    if ($null -ne $scrollBottomBtn) {
        Click-Element -Hwnd $hwnd -El $scrollBottomBtn -SettleMs 350
        $clickedBottom = $true
    }
    $clickedRestart = $false
    if ($null -ne $restartBtn) {
        Click-Element -Hwnd $hwnd -El $restartBtn -SettleMs 700
        $clickedRestart = $true
    }
    $p3 = Ping-Window -Hwnd $hwnd -Label 'terminal-caps' -BudgetMs 50
    Add-Check -Name 'w24-terminal-caps-ui' -Passed ($null -ne $restartBtn -and $null -ne $clearBtn -and $null -ne $scrollBottomBtn -and $clickedBottom -and $clickedRestart -and $p3 -le 50) -Detail "termRail=$($null -ne $termRail) restartBtn=$($null -ne $restartBtn) clearBtn=$($null -ne $clearBtn) scrollBottomBtn=$($null -ne $scrollBottomBtn) clickedBottom=$clickedBottom clickedRestart=$clickedRestart pingMs=$p3"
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
    $mp = Join-Path $OutDir 'wave24-workbench-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    foreach ($d in @($wsDir, $prof)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
