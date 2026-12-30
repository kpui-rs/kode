# @author kongweiguang
# Wave 27 1:1 Visual & Live E2E Probe covering:
#   1. Settings shell (Appearance): full-bleed blue selection bar, classic left-aligned
#      form rows & checkboxes, [OK] [Cancel] [Apply] -> w27-settings-appearance.png
#   2. Settings -> Plugins master-detail: Installed + Bundled collapsible groups,
#      Hello Extension selected + auto-synced right detail pane (Overview | Additional Info
#      underline tabs), Reload + gear menu -> w27-settings-plugins.png
#   3. Live plugin lifecycle: Ctrl+Shift+P Command Palette + EXT:OK status bar pill ->
#      toggle OFF (gone live + persisted) -> toggle ON (restored)
#      -> w27-plugins-command-palette.png, w27-plugins-disabled.png
#   4. Compact 7-row Replace in Files (Ctrl+Shift+H): inline regex (\w+ -> zero error toast,
#      complete (\w+)_old -> $1_new, dense single-line matches, syntax-highlighted preview,
#      disk replace produces alpha_new / beta_new + green success toast
#      -> w27-replace-in-files.png
#   5. Single-row Terminal header + floating Shell Profile dropdown + full-bleed canvas
#      + bottom-right window-anchored toast overlaying Terminal dock
#      -> w27-terminal-profile-and-toast.png
#   6. Split Terminal + auto-scrolled active amber/gold Find match highlight
#      -> w27-terminal-split-find.png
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
    $OutDir = Join-Path $env:TEMP ('kode-w27-verify-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W27Native' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W27Native {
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
    $ok = [W27Native]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [int]$SettleMs = 240)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [int]$SettleMs = 260)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W27Native]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W27Native]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W27Native]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W27Native]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W27Native]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W27Native]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W27Native]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W27Native]::KeyLParam(0x11, $true)) }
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

function Open-Settings {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    Send-Chord -Hwnd $Hwnd -Vk 0xBC -Ctrl
    [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'Settings modal open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Search settings|^Appearance$' } | Select-Object -First 1)
    })
    # Allow modal layout to fully settle before querying clickable bounds
    Start-Sleep -Milliseconds 700
    return @(Get-UiaElements -Hwnd $Hwnd)
}

function Open-PluginsPage {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $elsSet = Open-Settings -Hwnd $Hwnd
    $plugNav = $elsSet | Where-Object { $_.Name -eq 'Plugins' -and $_.Type -in @('Button', 'ListItem', 'TabItem', 'TreeItem') } | Select-Object -First 1
    if ($null -ne $plugNav) { Click-Element -Hwnd $Hwnd -El $plugNav -SettleMs 700 }
    return (Wait-Uia -Hwnd $Hwnd -TimeoutMs 3500 -Description 'Plugins master-detail visible' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Overview|Additional Info|Reload' } | Select-Object -First 1)
    })
}

function Select-HelloExtensionRow {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$Els)
    $row = $Els | Where-Object { $_.Type -in @('ListItem', 'Button') -and $_.Name -match 'Hello Extension' -and $_.Name -notmatch '^(Toggle|Enable|Disable)' } | Select-Object -First 1
    if ($null -ne $row) {
        Click-Element -Hwnd $Hwnd -El $row -SettleMs 320
        return @(Get-UiaElements -Hwnd $Hwnd)
    }
    return $Els
}

function Find-HelloExtensionToggle {
    param([Parameter(Mandatory)]$Els)
    $cand = $Els | Where-Object { $_.Type -in @('ToggleButton', 'Button', 'CheckBox') -and $_.Name -match '^(Toggle|Enable|Disable).*Hello Extension' } | Select-Object -First 1
    if ($null -ne $cand) { return $cand }
    return ($Els | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^(Disable|Enable)$' } | Select-Object -First 1)
}

function Test-CommandPaletteContains {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Query, [Parameter(Mandatory)][string]$ExpectedPattern, [string]$ShotName = '')
    Send-Chord -Hwnd $Hwnd -Vk 0x50 -Ctrl -Shift
    Start-Sleep -Milliseconds 350
    Send-TextChars -Hwnd $Hwnd -Text $Query
    Start-Sleep -Milliseconds 420
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $found = $null -ne ($els | Where-Object { $_.Name -match $ExpectedPattern } | Select-Object -First 1)
    if (-not [string]::IsNullOrWhiteSpace($ShotName)) {
        [void](Save-Shot -Hwnd $Hwnd -FileName $ShotName -WaitMs 220)
    }
    Send-Key -Hwnd $Hwnd -Vk 0x1B -SettleMs 220
    return $found
}

$wsDir = Join-Path $env:TEMP ('kode-w27-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w27-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$plugDir = Join-Path $prof 'plugins\hello-ext'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$pidVal = 0
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash ws=$wsDir prof=$prof out=$OutDir"

try {
    New-Item -ItemType Directory -Force -Path $wsDir, $prof, $rec, $plugDir | Out-Null

    $pluginToml = @"
schema_version = 1
id = "hello-ext"
name = "Hello Extension"
version = "0.1.0"
description = "Wave 27 master-detail live E2E verification extension"
author = "kongweiguang"
capabilities = ["ui.contribution", "commands.register"]

[[commands]]
id = "hello-ext.ping"
title = "Hello Extension: Ping"

[[status_bar_items]]
id = "hello-ext.status"
text = "EXT:OK"
tooltip = "Hello Extension status"
"@
    [System.IO.File]::WriteAllText((Join-Path $plugDir 'plugin.toml'), $pluginToml, $script:Utf8NoBom)

    $regexFile = Join-Path $wsDir 'regex_target.rs'
    [System.IO.File]::WriteAllText($regexFile, "pub fn alpha_old() -> i32 { 1 }`npub fn beta_old() -> i32 { 2 }`npub fn keep_me() -> i32 { 3 }`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'README.md'), "# Wave 27 1:1 Fixture`n", $script:Utf8NoBom)

    $settingsPath = Join-Path $prof 'settings.jsonc'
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
  "plugins.autoActivate": true
}
"@
    [System.IO.File]::WriteAllText($settingsPath, $settings, $script:Utf8NoBom)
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

    # ===== 1. Settings -> Appearance (full-bleed blue selection bar + classic form rows) =====
    $elsApp = Open-Settings -Hwnd $hwnd
    $hasAppOk = $null -ne ($elsApp | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^OK$' } | Select-Object -First 1)
    $hasAppCancel = $null -ne ($elsApp | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Cancel$' } | Select-Object -First 1)
    $hasAppApply = $null -ne ($elsApp | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Apply$' } | Select-Object -First 1)
    $pApp = Ping-Window -Hwnd $hwnd -Label 'settings-appearance' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w27-settings-appearance.png' -WaitMs 260)
    Add-Check -Name 'w27-settings-appearance' -Passed ($hasAppOk -and $hasAppCancel -and $hasAppApply -and $pApp -le 50) -Detail "ok=$hasAppOk cancel=$hasAppCancel apply=$hasAppApply pingMs=$pApp"

    # ===== 2. Settings -> Plugins master-detail (Installed + Bundled + Overview | Additional Info) =====
    $elsFreshApp = @(Get-UiaElements -Hwnd $hwnd)
    $plugNav = $elsFreshApp | Where-Object { $_.Name -eq 'Plugins' -and $_.Type -in @('Button', 'ListItem', 'TabItem', 'TreeItem') } | Select-Object -First 1
    if ($null -ne $plugNav) { Click-Element -Hwnd $hwnd -El $plugNav -SettleMs 700 }
    $elsPlug = Wait-Uia -Hwnd $hwnd -TimeoutMs 3500 -Description 'Plugins master-detail visible' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Overview|Additional Info|Reload' } | Select-Object -First 1)
    }
    $elsPlug = Select-HelloExtensionRow -Hwnd $hwnd -Els $elsPlug
    $hasOverview = $null -ne ($elsPlug | Where-Object { $_.Name -match '^Overview$' } | Select-Object -First 1)
    $hasAddInfo = $null -ne ($elsPlug | Where-Object { $_.Name -match '^Additional Info$' } | Select-Object -First 1)
    $hasInstalledGrp = $null -ne ($elsPlug | Where-Object { $_.Name -match 'Installed' } | Select-Object -First 1)
    $hasBundledGrp = $null -ne ($elsPlug | Where-Object { $_.Name -match 'Bundled' } | Select-Object -First 1)
    $hasHello = $null -ne ($elsPlug | Where-Object { $_.Name -match 'Hello Extension' } | Select-Object -First 1)
    $hasReload = $null -ne ($elsPlug | Where-Object { $_.Name -match 'Reload' } | Select-Object -First 1)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w27-settings-plugins.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 250
    Add-Check -Name 'w27-settings-plugins' -Passed ($hasHello -and $hasOverview -and $hasAddInfo -and $hasInstalledGrp -and $hasBundledGrp -and $hasReload) `
        -Detail "hello=$hasHello installed=$hasInstalledGrp bundled=$hasBundledGrp overview=$hasOverview addInfo=$hasAddInfo reload=$hasReload"

    # ===== 3. Plugin live Command Palette + EXT:OK status bar + Toggle OFF/ON =====
    $elsSb = @(Get-UiaElements -Hwnd $hwnd)
    $hasStatusExt = $null -ne ($elsSb | Where-Object { $_.Rect.Top -gt ($wr.Top + ($Height - 36) * $scale) -and $_.Name -match 'EXT:OK|Hello Extension' } | Select-Object -First 1)
    $cmdOn = Test-CommandPaletteContains -Hwnd $hwnd -Query 'Hello Extension' -ExpectedPattern 'Hello Extension:\s*Ping' -ShotName 'w27-plugins-command-palette.png'
    $elsP2 = Open-PluginsPage -Hwnd $hwnd
    $elsP2 = Select-HelloExtensionRow -Hwnd $hwnd -Els $elsP2
    $toggleOff = Find-HelloExtensionToggle -Els $elsP2
    $cmdGoneOff = $false
    $persistedOff = $false
    $cmdRestoredOn = $false
    if ($null -ne $toggleOff) {
        Click-Element -Hwnd $hwnd -El $toggleOff -SettleMs 420
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 300
        $cmdGoneOff = -not (Test-CommandPaletteContains -Hwnd $hwnd -Query 'Hello Extension' -ExpectedPattern 'Hello Extension:\s*Ping' -ShotName 'w27-plugins-disabled.png')
        if (Test-Path -LiteralPath $settingsPath) { $persistedOff = ([System.IO.File]::ReadAllText($settingsPath) -match 'hello-ext') }
        $elsP3 = Open-PluginsPage -Hwnd $hwnd
        $elsP3 = Select-HelloExtensionRow -Hwnd $hwnd -Els $elsP3
        $toggleOn = Find-HelloExtensionToggle -Els $elsP3
        if ($null -ne $toggleOn) {
            Click-Element -Hwnd $hwnd -El $toggleOn -SettleMs 420
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 300
            $cmdRestoredOn = Test-CommandPaletteContains -Hwnd $hwnd -Query 'Hello Extension' -ExpectedPattern 'Hello Extension:\s*Ping'
        }
    } else {
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    }
    Add-Check -Name 'w27-plugins-lifecycle' -Passed ($cmdOn -and $hasStatusExt -and $null -ne $toggleOff -and $cmdGoneOff -and $persistedOff -and $cmdRestoredOn) `
        -Detail "cmdOn=$cmdOn statusExt=$hasStatusExt toggle=$($null -ne $toggleOff) goneOff=$cmdGoneOff persisted=$persistedOff restored=$cmdRestoredOn"

    # ===== 4. Compact 7-row Replace in Files (Ctrl+Shift+H) -> keep success toast for step 5! =====
    Send-Chord -Hwnd $hwnd -Vk 0x48 -Ctrl -Shift
    Start-Sleep -Milliseconds 480
    $elsSr = @(Get-UiaElements -Hwnd $hwnd)
    $regexBtn = $elsSr | Where-Object { $_.Type -in @('Button', 'ToggleButton', 'CheckBox') -and $_.Name -eq '.*' -and $_.Rect.Top -lt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    if ($null -ne $regexBtn) { Click-Element -Hwnd $hwnd -El $regexBtn -SettleMs 220 }
    Send-TextChars -Hwnd $hwnd -Text '(\w+'
    Start-Sleep -Milliseconds 420
    $elsBadRx = @(Get-UiaElements -Hwnd $hwnd)
    $noErrToast = $null -eq ($elsBadRx | Where-Object { $_.Name -match 'search engine failed|could not start' } | Select-Object -First 1)
    Send-TextChars -Hwnd $hwnd -Text ')_old'
    Start-Sleep -Milliseconds 520
    # Tab should move straight from Find -> Replace in the compact 7-row layout
    Send-Key -Hwnd $hwnd -Vk 0x09 -SettleMs 180
    Send-TextChars -Hwnd $hwnd -Text '$1_new'
    Start-Sleep -Milliseconds 480
    [void](Save-Shot -Hwnd $hwnd -FileName 'w27-replace-in-files.png' -WaitMs 260)
    $replaceAllBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Replace All' } | Select-Object -First 1
    if ($null -ne $replaceAllBtn) {
        Click-Element -Hwnd $hwnd -El $replaceAllBtn -SettleMs 420
        $confirmBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Confirm Replace' } | Select-Object -First 1
        if ($null -ne $confirmBtn) { Click-Element -Hwnd $hwnd -El $confirmBtn -SettleMs 480 }
    }
    $afterDisk = [System.IO.File]::ReadAllText($regexFile)
    $repOk = ($afterDisk.Contains('alpha_new') -and $afterDisk.Contains('beta_new') -and (-not $afterDisk.Contains('$1_new')))
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    Add-Check -Name 'w27-replace-in-files' -Passed ($repOk -and $noErrToast) -Detail "regexBtn=$($null -ne $regexBtn) noErrToast=$noErrToast diskOk=$repOk"

    # ===== 5. Single-row Terminal + floating Shell Profile dropdown + bottom-right Toast overlay =====
    $elsPreT = @(Get-UiaElements -Hwnd $hwnd)
    $termRail = $elsPreT | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Terminal$' -and $_.Rect.Left -lt ($wr.Left + 60 * $scale) } | Select-Object -First 1
    if ($null -ne $termRail) { Click-Element -Hwnd $hwnd -El $termRail -SettleMs 950 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x7B -Alt; Start-Sleep -Milliseconds 950 }
    $elsT = Wait-Uia -Hwnd $hwnd -TimeoutMs 8000 -Description 'Terminal open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Shell Profile|Split Right|Split Terminal' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1)
    }
    $profileBtn = $elsT | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match 'Shell Profile' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $profileOpen = $false
    if ($null -ne $profileBtn) {
        Click-Element -Hwnd $hwnd -El $profileBtn -SettleMs 320
        $elsProf = @(Get-UiaElements -Hwnd $hwnd)
        $profileOpen = $null -ne ($elsProf | Where-Object { $_.Name -match 'PowerShell|Command Prompt|Settings' -and $_.Rect.Top -gt ($wr.Top + 300 * $scale) } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w27-terminal-profile-and-toast.png' -WaitMs 220)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 240
    $pTerm1 = Ping-Window -Hwnd $hwnd -Label 'terminal-profile' -BudgetMs 50
    Add-Check -Name 'w27-terminal-profile-popover' -Passed ($null -ne $profileBtn -and $profileOpen -and $pTerm1 -le 50) -Detail "profileBtn=$($null -ne $profileBtn) profileOpen=$profileOpen pingMs=$pTerm1"

    # ===== 6. Split Terminal + auto-scrolled active amber/gold Find match highlight =====
    Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.40) * $scale) -ScreenY ($wr.Top + ($Height - 110) * $scale) -SettleMs 280
    Send-TextChars -Hwnd $hwnd -Text '1..30 | ForEach-Object { "W26MATCH_$_" }'
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 1100
    $splitBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Split|Split Right' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $didSplit = $false
    if ($null -ne $splitBtn) { Click-Element -Hwnd $hwnd -El $splitBtn -SettleMs 900; $didSplit = $true }
    # Click back into left pane and run Find for W26MATCH_
    Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.25) * $scale) -ScreenY ($wr.Top + ($Height - 110) * $scale) -SettleMs 260
    $findBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Find$' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $findOpen = $false
    if ($null -ne $findBtn) {
        Click-Element -Hwnd $hwnd -El $findBtn -SettleMs 300
        Send-TextChars -Hwnd $hwnd -Text 'W26MATCH_'
        Start-Sleep -Milliseconds 480
        $elsTf = @(Get-UiaElements -Hwnd $hwnd)
        $findOpen = $null -ne ($elsTf | Where-Object { $_.Name -match 'Next Match|Previous Match|Close Find' } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w27-terminal-split-find.png' -WaitMs 260)
    $pTerm2 = Ping-Window -Hwnd $hwnd -Label 'terminal-split-find' -BudgetMs 50
    Add-Check -Name 'w27-terminal-split-find' -Passed ($didSplit -and $findOpen -and $pTerm2 -le 50) -Detail "split=$didSplit findOpen=$findOpen pingMs=$pTerm2"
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
    $mp = Join-Path $OutDir 'wave27-verify-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    foreach ($d in @($wsDir, $prof)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
