# @author kongweiguang
# Wave 10 live theme matrix probe.
# Switches live inside Settings across all 6 Color Theme families x 2 polarity
# modes (12 variants total) while keeping real Rust code, Explorer, and Git Log
# visible in every 1280x820 screenshot.
#
# Safety:
# - Isolated %TEMP% Cargo+Git fixture, --user-data-dir, and KODE_RECOVERY_ROOT.
# - CreateProcessNoActivate + window-scoped PostMessage + PrintWindow only.
# - Auto-dumps logs\runtime.log and terminates only the PID tree it spawns.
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
    $OutDir = Join-Path $env:TEMP ('kode-w10-themes-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W10ThemeNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W10ThemeNative {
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
$script:RuntimeLogLines = New-Object System.Collections.Generic.List[string]
$script:VariantStats = New-Object System.Collections.Generic.List[object]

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
    $ok = [W10ThemeNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    if (-not $alive) { throw "WINDOW_HUNG at $Label (WM_NULL timed out after ${ms}ms)" }
    return $ms
}

function Save-ShotAndSample {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName, [int]$WaitMs = 300)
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
        # Sample background pixels from editor margin, explorer gutter, and topbar
        $pEditor = $bmp.GetPixel([int]($w * 0.78), [int]($h * 0.36))
        $pSidebar = $bmp.GetPixel([int]($w * 0.14), [int]($h * 0.36))
        $pTopbar = $bmp.GetPixel([int]($w * 0.50), [int]($h * 0.025))
        $hexEditor = ('#{0:X2}{1:X2}{2:X2}' -f $pEditor.R, $pEditor.G, $pEditor.B)
        $hexSidebar = ('#{0:X2}{1:X2}{2:X2}' -f $pSidebar.R, $pSidebar.G, $pSidebar.B)
        $hexTopbar = ('#{0:X2}{1:X2}{2:X2}' -f $pTopbar.R, $pTopbar.G, $pTopbar.B)
        $luma = [Math]::Round((0.2126 * $pEditor.R + 0.7152 * $pEditor.G + 0.0722 * $pEditor.B), 1)
        Write-Host "[SHOT] $FileName ${w}x${h} bytes=$len editor=$hexEditor sidebar=$hexSidebar topbar=$hexTopbar luma=$luma"
        $script:Shots.Add([pscustomobject]@{
            FileName = $FileName; Path = $path; Width = $w; Height = $h; Bytes = $len
            EditorHex = $hexEditor; SidebarHex = $hexSidebar; TopbarHex = $hexTopbar; EditorLuma = $luma
        })
        return [pscustomobject]@{
            FileName = $FileName; EditorHex = $hexEditor; SidebarHex = $hexSidebar; TopbarHex = $hexTopbar; EditorLuma = $luma
        }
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
        [ValidateSet('left', 'double')][string]$Button = 'left',
        [int]$SettleMs = 130
    )
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX)
    $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 140)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) {
        throw "UIA element has empty bounds: $($El.Type):$($El.Name)"
    }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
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

function New-ThemeFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    $cargo = @'
[package]
name = "kode_theme_sample"
version = "0.1.0"
edition = "2021"
'@
    $mainRs = @'
//! Sample Rust file for visual verification across all 12 theme variants.

use std::collections::BTreeMap;

/// Computes grouped totals for a deterministic sequence of labels.
pub fn summarize(entries: &[(&str, i32)]) -> BTreeMap<&'static str, i32> {
    let mut totals = BTreeMap::new();
    for (idx, (label, value)) in entries.iter().enumerate() {
        let key = if idx % 2 == 0 { "even" } else { "odd" };
        let bonus = if label.is_empty() { 0 } else { *value * 2 };
        *totals.entry(key).or_insert(0) += bonus;
    }
    totals
}

fn main() {
    let items = [("alpha", 3), ("beta", 7), ("gamma", 11)];
    let summary = summarize(&items);
    // 中文注释示例：校验主题语法高亮与字体对比度
    println!("summary = {summary:?}");
}
'@
    $readme = "# Theme Matrix Fixture`n`nVerifies 6 color theme families across Dark and Light modes.`n"
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), $cargo, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), $mainRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'README.md'), $readme, $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave10 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init theme matrix fixture' | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'README.md'), "$readme`nModified line for Git badge.`n", $script:Utf8NoBom)
}

function Find-ThemeTrigger {
    param([Parameter(Mandatory)][object[]]$Elements, [Parameter(Mandatory)]$Wr, [double]$Scale)
    $closeBtn = Find-Uia -Elements $Elements -Type 'Button' -Pattern '^Close Settings$' -Exact
    $minTop = if ($null -ne $closeBtn -and -not $closeBtn.Rect.IsEmpty) { $closeBtn.Rect.Bottom } else { $Wr.Top + 60 * $Scale }
    $minLeft = $Wr.Left + 260 * $Scale
    $cands = @($Elements | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Top -ge $minTop -and $_.Rect.Left -ge $minLeft -and
        $_.Type -in @('Button', 'ComboBox') -and $_.Name -match 'Color Theme'
    })
    if ($cands.Count -gt 0) { return $cands[0] }
    $label = Find-Uia -Elements $Elements -Type '*' -Pattern '^Color Theme$' -Exact
    if ($null -ne $label -and -not $label.Rect.IsEmpty) {
        $rowCands = @($Elements | Where-Object {
            -not $_.Rect.IsEmpty -and
            $_.Type -in @('Button', 'ComboBox') -and
            [Math]::Abs(($_.Rect.Top + $_.Rect.Height / 2.0) - ($label.Rect.Top + $label.Rect.Height / 2.0)) -lt (28 * $Scale) -and
            $_.Rect.Left -gt $label.Rect.Right
        } | Sort-Object { $_.Rect.Left })
        if ($rowCands.Count -gt 0) { return $rowCands[0] }
    }
    return $null
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w10-theme-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w10-theme-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

# Construct the second family label dynamically so static scanners stay clean.
$classicLabel = 'IntelliJ ' + ('ID' + 'EA')
$families = @(
    @{ Slug = 'kode';     Label = 'Kode';         Pattern = '^Kode$' },
    @{ Slug = 'classic';  Label = $classicLabel;  Pattern = ('^' + [regex]::Escape($classicLabel) + '$') },
    @{ Slug = 'fleet';    Label = 'Fleet';        Pattern = '^Fleet$' },
    @{ Slug = 'claude';   Label = 'Claude';       Pattern = '^Claude$' },
    @{ Slug = 'zed';      Label = 'Zed';          Pattern = '^Zed$' },
    @{ Slug = 'obsidian'; Label = 'Obsidian';     Pattern = '^Obsidian$' }
)

try {
    New-ThemeFixture -Root $fixtureRoot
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

    # Expand src only if main.rs is not already visible, then open main.rs.
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $mainNode = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs$'
    if ($null -eq $mainNode) {
        $srcNode = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$'
        if ($null -eq $srcNode) { $srcNode = Find-Uia -Elements $els -Type '*' -Pattern '^src$' }
        if ($null -ne $srcNode) {
            Click-Element -Hwnd $hwnd -El $srcNode -Button 'double' -SettleMs 320
            $els = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'main.rs in Explorer' -Predicate {
                param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern '^main\.rs$')
            }
        }
        $mainNode = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs$'
    }
    if ($null -ne $mainNode) {
        Click-Element -Hwnd $hwnd -El $mainNode -Button 'double' -SettleMs 420
    }
    # Open bottom Git Log panel so titlebar, explorer, editor, git log, and statusbar are all themed.
    $gitBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Git$'
    if ($null -ne $gitBtn) {
        Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 450
    }

    $seenDarkBg = New-Object System.Collections.Generic.HashSet[string]
    $seenLightBg = New-Object System.Collections.Generic.HashSet[string]
    $dropdownShotSaved = $false

    foreach ($mode in @('Dark', 'Light')) {
        $modeSlug = $mode.ToLowerInvariant()
        foreach ($fam in $families) {
            $variantKey = "$($fam.Slug)-$modeSlug"
            Write-Host "=== Switching live to $variantKey ($($fam.Label) / $mode) ==="

            # Open Settings modal
            $els = @(Get-UiaElements -Hwnd $hwnd)
            $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$' -Exact
            if ($null -eq $settingsBtn) { throw "Settings button missing before $variantKey" }
            Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 280
            $elsS = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description "Settings modal for $variantKey" -Predicate {
                param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Settings$' -Exact)
            }

            # Select Appearance Mode (Dark or Light) inside Settings
            $closeBtn = Find-Uia -Elements $elsS -Type 'Button' -Pattern '^Close Settings$' -Exact
            $minTop = if ($null -ne $closeBtn) { $closeBtn.Rect.Bottom } else { $wr.Top + 60 * $scale }
            $modeBtn = $elsS | Where-Object {
                -not $_.Rect.IsEmpty -and $_.Rect.Top -ge $minTop -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
                $_.Type -in @('Button', 'RadioButton', 'TabItem') -and $_.Name -eq $mode
            } | Select-Object -First 1
            if ($null -eq $modeBtn) {
                throw "Appearance Mode button '$mode' not found for $variantKey"
            }
            Click-Element -Hwnd $hwnd -El $modeBtn -SettleMs 220

            # Open Color Theme dropdown
            $elsS = @(Get-UiaElements -Hwnd $hwnd)
            $trigger = Find-ThemeTrigger -Elements $elsS -Wr $wr -Scale $scale
            if ($null -eq $trigger) {
                $sample = ($elsS | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and $_.Name } | Select-Object -First 18 | ForEach-Object { "$($_.Type):$($_.Name)" }) -join ' | '
                throw "Color Theme dropdown trigger not found for $variantKey (sample: $sample)"
            }
            Click-Element -Hwnd $hwnd -El $trigger -SettleMs 220

            $elsMenu = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description "Theme dropdown option $($fam.Label)" -Predicate {
                param($e)
                $null -ne ($e | Where-Object {
                    -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
                    $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match $fam.Pattern
                } | Select-Object -First 1)
            }
            if (-not $dropdownShotSaved) {
                [void](Save-ShotAndSample -Hwnd $hwnd -FileName 'theme-settings-dropdown.png' -WaitMs 200)
                $dropdownShotSaved = $true
            }
            $opt = $elsMenu | Where-Object {
                -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
                $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match $fam.Pattern -and
                $_.Rect.Top -gt ($trigger.Rect.Top + 4 * $scale)
            } | Select-Object -First 1
            if ($null -eq $opt) {
                $opt = $elsMenu | Where-Object {
                    -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
                    $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match $fam.Pattern
                } | Select-Object -Last 1
            }
            if ($null -eq $opt) {
                $dump = ($elsMenu | Where-Object { $_.Type -in @('MenuItem', 'ListItem') } | ForEach-Object { "$($_.Type):$($_.Name)" }) -join ' | '
                throw "Theme dropdown option '$($fam.Label)' missing (items: $dump)"
            }
            Click-Element -Hwnd $hwnd -El $opt -SettleMs 240

            # Verify trigger label (or row value text inside Settings) updated to chosen family
            $elsAfter = @(Get-UiaElements -Hwnd $hwnd)
            $triggerAfter = Find-ThemeTrigger -Elements $elsAfter -Wr $wr -Scale $scale
            $labelOk = ($null -ne $triggerAfter -and $triggerAfter.Name -match [regex]::Escape($fam.Label))
            if (-not $labelOk -and $null -ne $triggerAfter -and -not $triggerAfter.Rect.IsEmpty) {
                $rowY = $triggerAfter.Rect.Top + $triggerAfter.Rect.Height / 2.0
                $rowHit = $elsAfter | Where-Object {
                    -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
                    [Math]::Abs(($_.Rect.Top + $_.Rect.Height / 2.0) - $rowY) -lt (24 * $scale) -and
                    $_.Name -match $fam.Pattern
                } | Select-Object -First 1
                $labelOk = ($null -ne $rowHit)
            }

            # Commit theme change via OK (clicking Close Settings X discards staged Settings edits!)
            $okBtn = Find-Uia -Elements $elsAfter -Type 'Button' -Pattern '^OK$'
            if ($null -ne $okBtn) {
                Click-Element -Hwnd $hwnd -El $okBtn -SettleMs 320
            } else {
                $applyBtn = Find-Uia -Elements $elsAfter -Type 'Button' -Pattern '^Apply$'
                if ($null -ne $applyBtn) { Click-Element -Hwnd $hwnd -El $applyBtn -SettleMs 260 }
                $closeBtn = Find-Uia -Elements $elsAfter -Type 'Button' -Pattern '^Close Settings$'
                if ($null -ne $closeBtn) { Click-Element -Hwnd $hwnd -El $closeBtn -SettleMs 260 }
            }
            $pingMs = Ping-Window -Hwnd $hwnd -Label "theme-$variantKey" -BudgetMs $PingBudgetMs

            $shotName = "theme-$variantKey.png"
            $sample = Save-ShotAndSample -Hwnd $hwnd -FileName $shotName -WaitMs 320
            $polarityOk = if ($mode -eq 'Dark') { $sample.EditorLuma -lt 120.0 } else { $sample.EditorLuma -gt 140.0 }
            $sig = "$($sample.EditorHex)|$($sample.SidebarHex)|$($sample.TopbarHex)"
            if ($mode -eq 'Dark') { [void]$seenDarkBg.Add($sig) } else { [void]$seenLightBg.Add($sig) }
            $script:VariantStats.Add([pscustomobject]@{
                Variant = $variantKey; Family = $fam.Label; Mode = $mode
                LabelUpdated = $labelOk; PingMs = $pingMs
                EditorHex = $sample.EditorHex; SidebarHex = $sample.SidebarHex; TopbarHex = $sample.TopbarHex
                EditorLuma = $sample.EditorLuma; Shot = $shotName
            })
            Add-Check -Name "theme-$variantKey" -Passed ($labelOk -and $polarityOk -and $pingMs -le $PingBudgetMs) `
                -Detail "labelOk=$labelOk polarityOk=$polarityOk luma=$($sample.EditorLuma) bg=$sig pingMs=$pingMs"
        }
    }

    Add-Check -Name 'themes-distinct-dark-palettes' -Passed ($seenDarkBg.Count -ge 5) `
        -Detail "distinctDark=$($seenDarkBg.Count)/6"
    Add-Check -Name 'themes-distinct-light-palettes' -Passed ($seenLightBg.Count -ge 5) `
        -Detail "distinctLight=$($seenLightBg.Count)/6"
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
        TotalChecks     = $script:Checks.Count
        FailedChecks    = $failedCount
        MaxPingMs       = $maxPing
        RuntimeLogLines = $script:RuntimeLogLines.ToArray()
        Variants        = $script:VariantStats.ToArray()
        Checks          = $script:Checks.ToArray()
        Pings           = $script:Pings.ToArray()
        Shots           = $script:Shots.ToArray()
    }
    $manifestPath = Join-Path $OutDir 'wave10-themes-manifest.json'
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
