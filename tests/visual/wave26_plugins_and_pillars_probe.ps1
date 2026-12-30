# @author kongweiguang
# Wave 26 Live E2E Probe covering:
#   1. User Plugin Architecture (Settings -> Plugins, Command Palette live sync,
#      Status Bar item, live Enable/Disable toggle + settings.jsonc persistence)
#      -> w26-plugins-settings.png, w26-plugins-command-palette.png, w26-plugins-disabled.png
#   2. 4-Pillar Spot Proof:
#      - Search & Replace real regex capture-group replace (\w+)_old -> $1_new
#        verifying alpha_new / beta_new (NOT literal $1_new) on disk
#        -> w26-search-regex-replace.png
#      - Integrated Terminal split pane + Find highlights + Escape profile picker
#        -> w26-terminal-split-find.png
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
    $OutDir = Join-Path $env:TEMP ('kode-w26-probe-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W26Native' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W26Native {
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
    $ok = [W26Native]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W26Native]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W26Native]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W26Native]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W26Native]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W26Native]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W26Native]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W26Native]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W26Native]::KeyLParam(0x11, $true)) }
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

function Open-SettingsPlugins {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    Send-Chord -Hwnd $Hwnd -Vk 0xBC -Ctrl
    $elsSet = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'Settings modal open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Search settings|^Plugins$' } | Select-Object -First 1)
    }
    $plugNav = $elsSet | Where-Object { $_.Name -match '^Plugins$' -and $_.Type -in @('Button', 'ListItem', 'TabItem', 'TreeItem') } | Select-Object -First 1
    if ($null -ne $plugNav) {
        Click-Element -Hwnd $Hwnd -El $plugNav -SettleMs 420
    }
    return (Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'Plugins page visible' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Reload Plugins|Open Plugins Folder' } | Select-Object -First 1)
    })
}

function Select-PluginsFilterChip {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$ChipName)
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $chip = $els | Where-Object { $_.Type -in @('Button', 'ToggleButton', 'TabItem') -and $_.Name -eq $ChipName } | Select-Object -First 1
    if ($null -ne $chip) {
        Click-Element -Hwnd $Hwnd -El $chip -SettleMs 320
    }
    return @(Get-UiaElements -Hwnd $Hwnd)
}

function Find-HelloExtensionToggle {
    param([Parameter(Mandatory)]$Els)
    $cand = $Els | Where-Object {
        $_.Type -in @('ToggleButton', 'Button', 'CheckBox') -and $_.Name -match '^(Toggle|Enable|Disable).*Hello Extension'
    } | Select-Object -First 1
    if ($null -ne $cand) { return $cand }
    $row = $Els | Where-Object { $_.Type -eq 'ListItem' -and $_.Name -match 'Hello Extension' } | Select-Object -First 1
    if ($null -eq $row) { return $null }
    return ($Els | Where-Object {
        $_.Type -in @('ToggleButton', 'Button', 'CheckBox') -and
        [Math]::Abs(($_.Rect.Top + $_.Rect.Height / 2.0) - ($row.Rect.Top + $row.Rect.Height / 2.0)) -lt 28 -and
        $_.Rect.Left -gt $row.Rect.Left
    } | Sort-Object { $_.Rect.Left } -Descending | Select-Object -First 1)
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

$wsDir = Join-Path $env:TEMP ('kode-w26-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w26-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$plugDir = Join-Path $prof 'plugins\hello-ext'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$pidVal = 0
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash ws=$wsDir prof=$prof out=$OutDir"

try {
    New-Item -ItemType Directory -Force -Path $wsDir, $prof, $rec, $plugDir | Out-Null

    # Real external user plugin manifest (schema_version = 1)
    $pluginToml = @"
schema_version = 1
id = "hello-ext"
name = "Hello Extension"
version = "0.1.0"
description = "Wave 26 live E2E verification extension"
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

    # Workspace fixture for regex capture-group replace and terminal checks
    $regexFile = Join-Path $wsDir 'regex_target.rs'
    [System.IO.File]::WriteAllText($regexFile, "pub fn alpha_old() -> i32 { 1 }`npub fn beta_old() -> i32 { 2 }`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $wsDir 'README.md'), "# Wave 26 E2E Fixture`n", $script:Utf8NoBom)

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

    # ===== 1A. Settings -> Plugins: filter chips, Built-in + User Hello Extension, action buttons =====
    $elsPlug = Open-SettingsPlugins -Hwnd $hwnd
    $hasFilterAll = $null -ne ($elsPlug | Where-Object { $_.Name -match '^All$' } | Select-Object -First 1)
    $hasFilterInstalled = $null -ne ($elsPlug | Where-Object { $_.Name -match '^Installed$' } | Select-Object -First 1)
    $hasFilterBuiltin = $null -ne ($elsPlug | Where-Object { $_.Name -match '^Built-in$' } | Select-Object -First 1)
    $hasFilterUser = $null -ne ($elsPlug | Where-Object { $_.Name -match '^User$' } | Select-Object -First 1)
    $hasReload = $null -ne ($elsPlug | Where-Object { $_.Name -match 'Reload Plugins' } | Select-Object -First 1)
    $hasOpenFolder = $null -ne ($elsPlug | Where-Object { $_.Name -match 'Open Plugins Folder' } | Select-Object -First 1)
    $elsUser = Select-PluginsFilterChip -Hwnd $hwnd -ChipName 'User'
    $hasHello = $null -ne ($elsUser | Where-Object { $_.Name -match 'Hello Extension' } | Select-Object -First 1)
    $noStaleExplorer = $null -eq ($elsUser | Where-Object { $_.Name -match 'kode\.explorer|File Explorer' } | Select-Object -First 1)
    $pPlug = Ping-Window -Hwnd $hwnd -Label 'plugins-settings' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w26-plugins-settings.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 250
    Add-Check -Name 'w26-plugins-settings' -Passed ($hasHello -and $noStaleExplorer -and $hasFilterAll -and $hasFilterInstalled -and $hasFilterBuiltin -and $hasFilterUser -and $hasReload -and $hasOpenFolder -and $pPlug -le 50) `
        -Detail "hello=$hasHello noStaleExplorer=$noStaleExplorer filters=$hasFilterAll/$hasFilterInstalled/$hasFilterBuiltin/$hasFilterUser reload=$hasReload openFolder=$hasOpenFolder pingMs=$pPlug"

    # ===== 1B. Status Bar item + Command Palette live discovery =====
    $elsSb = @(Get-UiaElements -Hwnd $hwnd)
    $hasStatusExt = $null -ne ($elsSb | Where-Object { $_.Rect.Top -gt ($wr.Top + ($Height - 36) * $scale) -and $_.Name -match 'EXT:OK|Hello Extension' } | Select-Object -First 1)
    $cmdVisibleOn = Test-CommandPaletteContains -Hwnd $hwnd -Query 'Hello Extension' -ExpectedPattern 'Hello Extension:\s*Ping' -ShotName 'w26-plugins-command-palette.png'
    Add-Check -Name 'w26-plugins-live-command' -Passed $cmdVisibleOn -Detail "cmdVisibleOn=$cmdVisibleOn statusItemVisible=$hasStatusExt"

    # ===== 1C. Toggle OFF -> disappears live & persists plugins.disabled -> Toggle ON -> reappears =====
    [void](Open-SettingsPlugins -Hwnd $hwnd)
    $elsPlug2 = Select-PluginsFilterChip -Hwnd $hwnd -ChipName 'User'
    $toggleOff = Find-HelloExtensionToggle -Els $elsPlug2
    $cmdGoneOff = $false
    $persistedOff = $false
    $cmdRestoredOn = $false
    if ($null -ne $toggleOff) {
        Click-Element -Hwnd $hwnd -El $toggleOff -SettleMs 450
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 320
        $cmdGoneOff = -not (Test-CommandPaletteContains -Hwnd $hwnd -Query 'Hello Extension' -ExpectedPattern 'Hello Extension:\s*Ping' -ShotName 'w26-plugins-disabled.png')
        if (Test-Path -LiteralPath $settingsPath) {
            $persistedOff = ([System.IO.File]::ReadAllText($settingsPath) -match 'hello-ext')
        }
        # Toggle back ON and confirm command returns
        [void](Open-SettingsPlugins -Hwnd $hwnd)
        $elsPlug3 = Select-PluginsFilterChip -Hwnd $hwnd -ChipName 'User'
        $toggleOn = Find-HelloExtensionToggle -Els $elsPlug3
        if ($null -ne $toggleOn) {
            Click-Element -Hwnd $hwnd -El $toggleOn -SettleMs 450
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 320
            $cmdRestoredOn = Test-CommandPaletteContains -Hwnd $hwnd -Query 'Hello Extension' -ExpectedPattern 'Hello Extension:\s*Ping'
        }
    } else {
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    }
    Add-Check -Name 'w26-plugins-toggle-lifecycle' -Passed ($null -ne $toggleOff -and $cmdGoneOff -and $persistedOff -and $cmdRestoredOn) `
        -Detail "toggleFound=$($null -ne $toggleOff) toggleName=$(if($null -ne $toggleOff){$toggleOff.Name}else{'<none>'}) cmdGoneOff=$cmdGoneOff persistedOff=$persistedOff cmdRestoredOn=$cmdRestoredOn"

    # ===== 2A. Search & Replace real regex capture-group replace (\w+)_old -> $1_new =====
    Send-Chord -Hwnd $hwnd -Vk 0x48 -Ctrl -Shift
    Start-Sleep -Milliseconds 500
    $elsSr = @(Get-UiaElements -Hwnd $hwnd)
    $regexToggle = $elsSr | Where-Object { $_.Type -in @('Button', 'ToggleButton', 'CheckBox') -and $_.Name -eq '.*' -and $_.Rect.Top -lt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    if ($null -ne $regexToggle) { Click-Element -Hwnd $hwnd -El $regexToggle -SettleMs 220 }
    $queryBox = $elsSr | Where-Object { $_.Type -in @('TextBox', 'Edit') -and $_.Name -match 'Search|Find' -and $_.Rect.Top -lt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    if ($null -ne $queryBox) { Click-Element -Hwnd $hwnd -El $queryBox -SettleMs 180 }
    # Type incomplete regex first -> verify ZERO global error toast
    Send-TextChars -Hwnd $hwnd -Text '(\w+'
    Start-Sleep -Milliseconds 450
    $elsBadRx = @(Get-UiaElements -Hwnd $hwnd)
    $noErrorToast = $null -eq ($elsBadRx | Where-Object { $_.Name -match 'search engine failed|could not start' } | Select-Object -First 1)
    Send-TextChars -Hwnd $hwnd -Text ')_old'
    Start-Sleep -Milliseconds 550
    $elsSr2 = @(Get-UiaElements -Hwnd $hwnd)
    $replaceBox = $elsSr2 | Where-Object { $_.Name -match '^Replace:' -and $_.Rect.Top -lt ($wr.Top + 420 * $scale) } | Select-Object -First 1
    $includeBox = $elsSr2 | Where-Object { $_.Name -match '^Include:' -and $_.Rect.Top -lt ($wr.Top + 420 * $scale) } | Select-Object -First 1
    $replaceBeforeInclude = ($null -eq $includeBox) -or ($null -ne $replaceBox -and $replaceBox.Rect.Top -lt $includeBox.Rect.Top)
    if ($null -ne $replaceBox) {
        Click-Element -Hwnd $hwnd -El $replaceBox -SettleMs 200
    } else {
        # Fallback: click inside Replace field row directly below Find row
        $abBtn = $elsSr2 | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Preserve Case|^AB$' } | Select-Object -First 1
        if ($null -ne $abBtn) {
            Click-Screen -Hwnd $hwnd -ScreenX ($abBtn.Rect.Left - 180 * $scale) -ScreenY ($abBtn.Rect.Top + $abBtn.Rect.Height / 2.0) -SettleMs 200
        }
    }
    Send-TextChars -Hwnd $hwnd -Text '$1_new'
    Start-Sleep -Milliseconds 500
    [void](Save-Shot -Hwnd $hwnd -FileName 'w26-search-regex-replace.png' -WaitMs 260)
    $replaceAllBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Replace All' } | Select-Object -First 1
    if ($null -ne $replaceAllBtn) {
        Click-Element -Hwnd $hwnd -El $replaceAllBtn -SettleMs 450
        $confirmBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Confirm Replace' } | Select-Object -First 1
        if ($null -ne $confirmBtn) { Click-Element -Hwnd $hwnd -El $confirmBtn -SettleMs 600 }
    }
    $elsAfterRep = @(Get-UiaElements -Hwnd $hwnd)
    $noBadGrammar = $null -eq ($elsAfterRep | Where-Object { $_.Name -match '\b1 files\b' } | Select-Object -First 1)
    $afterDisk = [System.IO.File]::ReadAllText($regexFile)
    $hasAlphaNew = $afterDisk.Contains('alpha_new')
    $hasBetaNew = $afterDisk.Contains('beta_new')
    $noLiteralVar = -not $afterDisk.Contains('$1_new')
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    Add-Check -Name 'w26-search-regex-replace' -Passed ($hasAlphaNew -and $hasBetaNew -and $noLiteralVar -and $noErrorToast -and $replaceBeforeInclude -and $noBadGrammar) `
        -Detail "regexBtn=$($null -ne $regexToggle) replaceBox=$($null -ne $replaceBox) replaceAboveInc=$replaceBeforeInclude noErrToast=$noErrorToast no1Files=$noBadGrammar alphaNew=$hasAlphaNew betaNew=$hasBetaNew noLiteral=$noLiteralVar"

    # ===== 2B. Terminal split pane + Find highlights + Escape profile picker =====
    $elsPreT = @(Get-UiaElements -Hwnd $hwnd)
    $termRail = $elsPreT | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Terminal$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $termRail) { Click-Element -Hwnd $hwnd -El $termRail -SettleMs 1100 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x7B -Alt; Start-Sleep -Milliseconds 1100 }
    $elsT = Wait-Uia -Hwnd $hwnd -TimeoutMs 8000 -Description 'Terminal open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Split Right|Split Terminal|Restart' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1)
    }
    Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.40) * $scale) -ScreenY ($wr.Top + ($Height - 110) * $scale) -SettleMs 300
    Send-TextChars -Hwnd $hwnd -Text '1..30 | ForEach-Object { "W26MATCH_$_" }'
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 1100
    $splitBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Split Right|Split Terminal' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $didSplit = $false
    if ($null -ne $splitBtn) { Click-Element -Hwnd $hwnd -El $splitBtn -SettleMs 900; $didSplit = $true }
    # Click back into left pane (pwsh 1) so Find highlights live matches in its buffer
    Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.25) * $scale) -ScreenY ($wr.Top + ($Height - 110) * $scale) -SettleMs 250
    $findBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Find$' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $findOpen = $false
    if ($null -ne $findBtn) {
        Click-Element -Hwnd $hwnd -El $findBtn -SettleMs 300
        Send-TextChars -Hwnd $hwnd -Text 'W26MATCH_'
        Start-Sleep -Milliseconds 420
        $elsTf = @(Get-UiaElements -Hwnd $hwnd)
        $findOpen = $null -ne ($elsTf | Where-Object { $_.Name -match 'Next Match|Previous Match|Close Find' } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w26-terminal-split-find.png' -WaitMs 260)
    # Test Escape dismissal of Shell Profile picker
    $profileBtn = @(Get-UiaElements -Hwnd $hwnd) | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Shell Profile' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $profileEscOk = $false
    if ($null -ne $profileBtn) {
        Click-Element -Hwnd $hwnd -El $profileBtn -SettleMs 320
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 250
        $elsAfterEsc = @(Get-UiaElements -Hwnd $hwnd)
        $profileEscOk = $null -eq ($elsAfterEsc | Where-Object { $_.Type -eq 'Menu' -and $_.Name -match 'Profile|Shell' } | Select-Object -First 1)
    }
    $pTerm = Ping-Window -Hwnd $hwnd -Label 'terminal-split-find' -BudgetMs 50
    Add-Check -Name 'w26-terminal-split-find' -Passed ($didSplit -and $findOpen -and $profileEscOk -and $pTerm -le 50) `
        -Detail "split=$didSplit findOpen=$findOpen profileEscOk=$profileEscOk pingMs=$pTerm"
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
    $mp = Join-Path $OutDir 'wave26-probe-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    foreach ($d in @($wsDir, $prof)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
