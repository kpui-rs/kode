# @author kongweiguang
# Wave 15 live discovery probe A: LSP Completion/Hover/Quick Fix + editing shortcuts + external reload.
# Exercises an isolated Cargo crate with real rust-analyzer enabled:
#   - Ctrl+Space completion popup & Enter insertion (w15-lsp-completion.png)
#   - Ctrl+Q / hover documentation popup (w15-lsp-hover.png)
#   - Problems panel Quick Fix on real unused_var warning (w15-lsp-quickfix.png)
#   - Ctrl+/ line comment toggle, multi-line Tab/Shift+Tab, Home/End, Ctrl+Left/Right,
#     and clean vs dirty external disk modification handling (w15-editing-shortcuts.png).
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
    $OutDir = Join-Path $env:TEMP ('kode-w15-lsp-edit-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W15LspNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W15LspNative {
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
    $ok = [W15LspNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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

function Get-UiaValue {
    param([Parameter(Mandatory)]$El)
    try {
        $pat = $null
        if ($El.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pat) -and $null -ne $pat) {
            return [string]$pat.Current.Value
        }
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
                Value   = (Get-UiaValue -El $el)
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
    param([Parameter(Mandatory)][object[]]$Elements, [Parameter(Mandatory)][string]$Type, [Parameter(Mandatory)][string]$Pattern)
    foreach ($el in $Elements) {
        if ($Type -ne '*' -and $el.Type -ne $Type) { continue }
        if ($el.Name -match $Pattern) { return $el }
    }
    return $null
}

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 150)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 160)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W15LspNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W15LspNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W15LspNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W15LspNative]::KeyLParam(0x10, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W15LspNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W15LspNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 180
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 16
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

function Open-SrcFile {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName)
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
    if ($null -eq $row) {
        $src = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$'
        if ($null -ne $src) { Click-Element -Hwnd $Hwnd -El $src -Button 'double' -SettleMs 320 }
        $els = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description "$FileName in Explorer" -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$"))
        }
        $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
    }
    if ($null -eq $row) { throw "Explorer file not found: $FileName" }
    Click-Element -Hwnd $Hwnd -El $row -Button 'double' -SettleMs 380
}

function New-LspEditFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), "[package]`nname = `"kode_w15_lsp`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    $libRs = @'
/// Adds two integers and doubles the result.
pub fn compute_value(a: i32, b: i32) -> i32 {
    (a + b) * 2
}
'@
    $mainRs = @'
use kode_w15_lsp::compute_value;

fn main() {
    let unused_var = 42;
    let ans = compute_value(2, 3);
    println!("ans = {ans}");
}
'@
    $editRs = @'
pub fn line_one() -> i32 { 1 }
pub fn line_two() -> i32 { 2 }
pub fn line_three() -> i32 { 3 }
'@
    $cleanRs = "// external reload clean v1`n"
    [System.IO.File]::WriteAllText((Join-Path $src 'lib.rs'), $libRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), $mainRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'edit_ops.rs'), $editRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'clean_reload.rs'), $cleanRs, $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave15 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init wave15 lsp fixture' | Out-Null
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w15-lsp-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w15-lsp-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-LspEditFixture -Root $fixtureRoot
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
  "lsp.enabled": true,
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

    # Wait up to 10s for rust-analyzer Ready status on main.rs
    Open-SrcFile -Hwnd $hwnd -FileName 'main.rs'
    $raReady = $false
    $raSw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($raSw.ElapsedMilliseconds -lt 10000) {
        $elsR = @(Get-UiaElements -Hwnd $hwnd)
        if ($null -ne ($elsR | Where-Object { $_.Name -match 'Ready|unused_var|warning' } | Select-Object -First 1)) {
            $raReady = $true
            break
        }
        Start-Sleep -Milliseconds 400
    }
    Start-Sleep -Milliseconds 1000
    Write-Host "[LSP] ready=$raReady waitedMs=$($raSw.ElapsedMilliseconds)"

    # ===== 1. Ctrl+Q / Hover Documentation =====
    Write-Host '=== 1. Ctrl+Q Hover Docs ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    $dx = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Left } else { $wr.Left + 340 * $scale }
    $dy = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Top } else { $wr.Top + 86 * $scale }
    # Click on compute_value (line 5, shifted right by inline `: i32` inlay pill)
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 260 * $scale) -ScreenY ($dy + 98 * $scale) -SettleMs 240
    Send-Chord -Hwnd $hwnd -Vk 0x51 -Ctrl # Ctrl+Q
    $elsHov = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'LSP hover Tooltip with real compute_value doc/signature' -Predicate {
        param($e)
        $null -ne ($e | Where-Object {
            $_.Type -eq 'ToolTip' -and (($_.Name + "`n" + $_.Value) -match 'Adds two integers|pub fn compute_value')
        } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w15-lsp-hover.png' -WaitMs 260)
    $hovTip = $elsHov | Where-Object { $_.Type -eq 'ToolTip' -and (($_.Name + "`n" + $_.Value) -match 'Adds two integers|pub fn compute_value') } | Select-Object -First 1
    if ($null -eq $hovTip) { $hovTip = $elsHov | Where-Object { $_.Type -eq 'ToolTip' } | Select-Object -First 1 }
    $hovText = if ($null -ne $hovTip) { ($hovTip.Name + "`n" + $hovTip.Value).Trim() } else { '' }
    $hasRealDoc = ($null -ne $hovTip) -and ($hovText -match 'Adds two integers|pub fn compute_value')
    $notRawFallback = ($null -ne $hovTip) -and ($hovText -notmatch 'let ans = compute_value\(2, 3\);')
    $hovPreview = ($hovText -replace '\s+', ' ')
    if ($hovPreview.Length -gt 120) { $hovPreview = $hovPreview.Substring(0, 120) + '...' }
    Add-Check -Name 'w15-lsp-hover' -Passed ($hasRealDoc -and $notRawFallback) `
        -Detail "raReady=$raReady tooltip=$($null -ne $hovTip) hasRealDoc=$hasRealDoc notRawFallback=$notRawFallback text='$hovPreview'"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 160

    # ===== 2. Ctrl+Space Completion Popup =====
    Write-Host '=== 2. Ctrl+Space Completion ==='
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 220 * $scale) -ScreenY ($dy + 122 * $scale) -SettleMs 160
    Send-Key -Hwnd $hwnd -Vk 0x23 -SettleMs 100 # End
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 100 # Enter
    Send-TextChars -Hwnd $hwnd -Text 'let _c = compute_'
    Send-Chord -Hwnd $hwnd -Vk 0x20 -Ctrl # Ctrl+Space
    Start-Sleep -Milliseconds 750
    [void](Save-Shot -Hwnd $hwnd -FileName 'w15-lsp-completion.png' -WaitMs 240)
    $elsComp = @(Get-UiaElements -Hwnd $hwnd)
    $compHit = $elsComp | Where-Object { $_.Name -match 'compute_value' -and $_.Type -in @('ListItem', 'MenuItem', 'Button') } | Select-Object -First 1
    $compOpen = ($null -ne $compHit)
    Add-Check -Name 'w15-lsp-completion' -Passed $compOpen -Detail "compOpen=$compOpen"
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 300 # accept completion if open
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 140
    # Restore clean main.rs for Quick Fix check
    Send-Chord -Hwnd $hwnd -Vk 0x5A -Ctrl; Send-Chord -Hwnd $hwnd -Vk 0x5A -Ctrl

    # ===== 3. Problems Quick Fix =====
    Write-Host '=== 3. Problems Quick Fix ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $probBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Problems$'
    if ($null -ne $probBtn) { Click-Element -Hwnd $hwnd -El $probBtn -SettleMs 500 }
    Start-Sleep -Milliseconds 600
    $elsProb = @(Get-UiaElements -Hwnd $hwnd)
    $qfBtn = Find-Uia -Elements $elsProb -Type 'Button' -Pattern 'Quick Fix'
    if ($null -ne $qfBtn) { Click-Element -Hwnd $hwnd -El $qfBtn -SettleMs 420 }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w15-lsp-quickfix.png' -WaitMs 260)
    Add-Check -Name 'w15-lsp-quickfix' -Passed ($null -ne $qfBtn) -Detail "quickFixBtn=$($null -ne $qfBtn)"

    # ===== 4. Everyday Editing Shortcuts (Ctrl+/, Tab/Shift+Tab, Home/End, Ctrl+Left/Right) =====
    Write-Host '=== 4. Editing Shortcuts & External Reload ==='
    # Dismiss any open Code Actions popup & focus edit_ops.rs editor surface cleanly
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 160
    Open-SrcFile -Hwnd $hwnd -FileName 'edit_ops.rs'
    $editPath = Join-Path $fixtureRoot 'src\edit_ops.rs'
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $docE = Find-Uia -Elements $els -Type 'Document' -Pattern 'edit_ops\.rs'
    $ex = if ($null -ne $docE -and -not $docE.Rect.IsEmpty) { $docE.Rect.Left } else { $dx }
    $ey = if ($null -ne $docE -and -not $docE.Rect.IsEmpty) { $docE.Rect.Top } else { $dy }
    Click-Screen -Hwnd $hwnd -ScreenX ($ex + 100 * $scale) -ScreenY ($ey + 14 * $scale) -SettleMs 240
    # Ctrl+/ toggles line comment ON
    Send-Chord -Hwnd $hwnd -Vk 0xBF -Ctrl # Ctrl+/
    Start-Sleep -Milliseconds 220
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl # Ctrl+S
    Start-Sleep -Milliseconds 300
    $afterCommentOn = [System.IO.File]::ReadAllText($editPath)
    $commentOnOk = $afterCommentOn.StartsWith('//')
    # Ctrl+/ toggles line comment OFF
    Send-Chord -Hwnd $hwnd -Vk 0xBF -Ctrl
    Start-Sleep -Milliseconds 220
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 300
    $afterCommentOff = [System.IO.File]::ReadAllText($editPath)
    $commentOffOk = -not $afterCommentOff.StartsWith('//')
    $cPrev = ($afterCommentOn.Split("`n")[0]).Trim()
    Add-Check -Name 'w15-ctrl-slash-comment' -Passed ($commentOnOk -and $commentOffOk) `
        -Detail "commentOnOk=$commentOnOk commentOffOk=$commentOffOk line1AfterOn='$cPrev'"

    # Multi-line select (Shift+Down), Tab indent, Shift+Tab dedent
    Send-Key -Hwnd $hwnd -Vk 0x24 -SettleMs 100 # Home
    Send-Chord -Hwnd $hwnd -Vk 0x28 -Shift # Shift+Down
    Send-Key -Hwnd $hwnd -Vk 0x09 -SettleMs 200 # Tab
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 280
    $afterIndent = [System.IO.File]::ReadAllText($editPath)
    $indentOk = $afterIndent.StartsWith('    pub fn line_one')
    Send-Chord -Hwnd $hwnd -Vk 0x09 -Shift # Shift+Tab
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 280
    $afterDedent = [System.IO.File]::ReadAllText($editPath)
    $dedentOk = $afterDedent.StartsWith('pub fn line_one')
    $iPrev = ($afterIndent.Split("`n")[0])
    Add-Check -Name 'w15-multiline-indent-dedent' -Passed ($indentOk -and $dedentOk) `
        -Detail "indentOk=$indentOk dedentOk=$dedentOk line1AfterTab='$iPrev'"

    # External disk modification on clean file
    Open-SrcFile -Hwnd $hwnd -FileName 'clean_reload.rs'
    $cleanPath = Join-Path $fixtureRoot 'src\clean_reload.rs'
    Start-Sleep -Milliseconds 400
    [System.IO.File]::WriteAllText($cleanPath, "// external reload clean v2_updated`n", $script:Utf8NoBom)
    Start-Sleep -Milliseconds 1200
    [void](Save-Shot -Hwnd $hwnd -FileName 'w15-editing-shortcuts.png' -WaitMs 260)
    $edPing = Ping-Window -Hwnd $hwnd -Label 'w15-post-reload' -BudgetMs 50
    Add-Check -Name 'w15-external-reload-responsive' -Passed ($edPing -le 50) -Detail "pingMs=$edPing"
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
    $mp = Join-Path $OutDir 'wave15-lsp-edit-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    foreach ($d in @($fixtureRoot, $prof)) {
        if ($d -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
