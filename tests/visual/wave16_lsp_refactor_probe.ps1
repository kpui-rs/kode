# @author kongweiguang
# Wave 16 live discovery probe: LSP Find References (Alt+F7) & Cross-File Rename (Shift+F6).
# Uses an isolated Cargo crate fixture with real rust-analyzer enabled:
#   - Alt+F7 Find References on compute_value -> verify lib.rs + main.rs hits
#     and clicking a lib.rs reference jumps to lib.rs (w16-lsp-references.png).
#   - Shift+F6 Cross-File Rename compute_value -> calc_value -> save all and verify
#     both lib.rs & main.rs updated cleanly on disk + `cargo check` passes (w16-lsp-rename.png).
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
    $OutDir = Join-Path $env:TEMP ('kode-w16-refactor-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W16RefNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W16RefNative {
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
    $ok = [W16RefNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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

function Get-ChildUiaElements {
    param([Parameter(Mandatory)]$ParentElement)
    $all = $ParentElement.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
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

function Find-PeekDialogAndItems {
    param([Parameter(Mandatory)][object[]]$Elements)
    foreach ($el in $Elements) {
        if ($el.Type -ne 'Window') { continue }
        $children = @(Get-ChildUiaElements -ParentElement $el.Element)
        $libItem = $children | Where-Object { $_.Type -eq 'ListItem' -and $_.Name -match 'lib\.rs' } | Select-Object -First 1
        $mainItem = $children | Where-Object { $_.Type -eq 'ListItem' -and $_.Name -match 'main\.rs' } | Select-Object -First 1
        if ($null -ne $libItem -or $null -ne $mainItem -or $el.Name -match '(?i)reference|peek') {
            return [pscustomobject]@{ Dialog = $el; Children = $children; LibItem = $libItem; MainItem = $mainItem }
        }
    }
    return $null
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
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W16RefNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W16RefNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W16RefNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W16RefNative]::KeyLParam(0x10, $false)) }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W16RefNative]::KeyLParam(0x12, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W16RefNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W16RefNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W16RefNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 180
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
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

function New-RefactorFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), "[package]`nname = `"kode_w16_ref`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    $libRs = @'
/// Adds two integers and doubles the result.
pub fn compute_value(a: i32, b: i32) -> i32 {
    (a + b) * 2
}
'@
    $mainRs = @'
use kode_w16_ref::compute_value;

fn main() {
    let ans = compute_value(2, 3);
    println!("ans = {ans}");
}
'@
    [System.IO.File]::WriteAllText((Join-Path $src 'lib.rs'), $libRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), $mainRs, $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave16 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init wave16 refactor fixture' | Out-Null
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w16-ref-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w16-ref-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-RefactorFixture -Root $fixtureRoot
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

    # Open main.rs and wait for rust-analyzer Ready
    Open-SrcFile -Hwnd $hwnd -FileName 'main.rs'
    $raReady = $false
    $raSw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($raSw.ElapsedMilliseconds -lt 12000) {
        $elsR = @(Get-UiaElements -Hwnd $hwnd)
        if ($null -ne ($elsR | Where-Object { $_.Name -match 'Ready' } | Select-Object -First 1)) {
            $raReady = $true; break
        }
        Start-Sleep -Milliseconds 350
    }
    Start-Sleep -Milliseconds 1200
    Write-Host "[LSP] ready=$raReady waitedMs=$($raSw.ElapsedMilliseconds)"

    # ===== 1. Alt+F7 Find References on compute_value =====
    Write-Host '=== 1. Alt+F7 Find References ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    $dx = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Left } else { $wr.Left + 340 * $scale }
    $dy = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Top } else { $wr.Top + 86 * $scale }
    # Click on compute_value (line 4, after inline `: i32` inlay pill)
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 255 * $scale) -ScreenY ($dy + 76 * $scale) -SettleMs 240
    Send-Chord -Hwnd $hwnd -Vk 0x76 -Alt # Alt+F7
    $elsRef = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'Find References Peek Dialog with lib.rs and main.rs ListItems' -Predicate {
        param($e)
        $p = Find-PeekDialogAndItems -Elements $e
        return ($null -ne $p -and $null -ne $p.LibItem -and $null -ne $p.MainItem)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w16-lsp-references.png' -WaitMs 260)
    $refPing = Ping-Window -Hwnd $hwnd -Label 'alt-f7-refs' -BudgetMs 50
    $peekInfo = Find-PeekDialogAndItems -Elements $elsRef
    $peekDlgOpen = ($null -ne $peekInfo)
    $libRef = if ($peekDlgOpen) { $peekInfo.LibItem } else { $null }
    $mainRef = if ($peekDlgOpen) { $peekInfo.MainItem } else { $null }
    $jumpedToLib = $false
    if ($null -ne $libRef) {
        Click-Element -Hwnd $hwnd -El $libRef -SettleMs 420
        $elsAfterJump = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'jump to lib.rs' -Predicate {
            param($e)
            ($null -ne (Find-Uia -Elements $e -Type 'Document' -Pattern 'lib\.rs')) -or ($null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern '^lib\.rs$'))
        }
        $jumpedToLib = ($null -ne (Find-Uia -Elements $elsAfterJump -Type 'Document' -Pattern 'lib\.rs')) -or ($null -ne (Find-Uia -Elements $elsAfterJump -Type 'TabItem' -Pattern '^lib\.rs$'))
    }
    $peekTitle = if ($peekDlgOpen) { $peekInfo.Dialog.Name } else { '' }
    $libLabel = if ($null -ne $libRef) { $libRef.Name } else { '' }
    $mainLabel = if ($null -ne $mainRef) { $mainRef.Name } else { '' }
    Add-Check -Name 'w16-lsp-find-references' -Passed ($peekDlgOpen -and $null -ne $libRef -and $null -ne $mainRef -and $jumpedToLib -and $refPing -le 50) `
        -Detail "raReady=$raReady peekDlg=$peekDlgOpen title='$peekTitle' libRef=$($null -ne $libRef) mainRef=$($null -ne $mainRef) jumpedToLib=$jumpedToLib pingMs=$refPing lib='$libLabel' main='$mainLabel'"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180

    # ===== 2. Shift+F6 Cross-File Rename compute_value -> calc_value =====
    Write-Host '=== 2. Shift+F6 Cross-File Rename ==='
    Open-SrcFile -Hwnd $hwnd -FileName 'main.rs'
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $els -Type 'Document' -Pattern 'main\.rs'
    $dx = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Left } else { $wr.Left + 340 * $scale }
    $dy = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Top } else { $wr.Top + 86 * $scale }
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 255 * $scale) -ScreenY ($dy + 76 * $scale) -SettleMs 240
    Send-Chord -Hwnd $hwnd -Vk 0x75 -Shift # Shift+F6
    $elsRenOpen = Wait-Uia -Hwnd $hwnd -TimeoutMs 5000 -Description 'Rename modal with Rename symbol TextBox' -Predicate {
        param($e)
        $dlg = Find-Uia -Elements $e -Type 'Window' -Pattern '^Rename '
        if ($null -eq $dlg) { return $false }
        $ch = @(Get-ChildUiaElements -ParentElement $dlg.Element)
        return ($null -ne (Find-Uia -Elements $ch -Type 'Edit' -Pattern '^Rename symbol$'))
    }
    $renDlg = Find-Uia -Elements $elsRenOpen -Type 'Window' -Pattern '^Rename '
    $renChildren = if ($null -ne $renDlg) { @(Get-ChildUiaElements -ParentElement $renDlg.Element) } else { @() }
    $renInput = if ($null -ne $renDlg) { Find-Uia -Elements $renChildren -Type 'Edit' -Pattern '^Rename symbol$' } else { $null }
    $initialVal = if ($null -ne $renInput) { $renInput.Value } else { '' }
    $prefillOk = ($initialVal -eq 'compute_value')
    # Check localized pluralization ('1 edit' / '2 edits', no literal 'edit(s)')
    $hasEditParenS = ($null -ne ($renChildren | Where-Object { $_.Name -match 'edit\(s\)' } | Select-Object -First 1))
    $pluralOk = (-not $hasEditParenS)
    # Type calc_value directly (input should start selected; Ctrl+A guards against partial selection)
    if ($null -ne $renInput) {
        Send-Chord -Hwnd $hwnd -Vk 0x41 -Ctrl # Ctrl+A
        Start-Sleep -Milliseconds 60
        Send-TextChars -Hwnd $hwnd -Text 'calc_value'
        Start-Sleep -Milliseconds 220
    }
    $elsRenTyped = @(Get-UiaElements -Hwnd $hwnd)
    $renDlgTyped = Find-Uia -Elements $elsRenTyped -Type 'Window' -Pattern '^Rename '
    $typedVal = ''
    if ($null -ne $renDlgTyped) {
        $chTyped = @(Get-ChildUiaElements -ParentElement $renDlgTyped.Element)
        $inTyped = Find-Uia -Elements $chTyped -Type 'Edit' -Pattern '^Rename symbol$'
        if ($null -ne $inTyped) { $typedVal = $inTyped.Value }
        $hasEditParenS = ($null -ne ($chTyped | Where-Object { $_.Name -match 'edit\(s\)' } | Select-Object -First 1))
        $pluralOk = (-not $hasEditParenS)
    }
    $typedOk = ($typedVal -eq 'calc_value')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w16-lsp-rename.png' -WaitMs 240)
    # Confirm via Enter (falls back to Apply Rename click only if Enter does not dismiss)
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 900
    $elsAfterApply = @(Get-UiaElements -Hwnd $hwnd)
    $dlgStillOpen = $null -ne (Find-Uia -Elements $elsAfterApply -Type 'Window' -Pattern '^Rename ')
    if ($dlgStillOpen) {
        $applyBtn = Find-Uia -Elements $elsAfterApply -Type 'Button' -Pattern '^Apply Rename$'
        if ($null -ne $applyBtn) { Click-Element -Hwnd $hwnd -El $applyBtn -SettleMs 900 }
    }
    # Save all (Ctrl+Shift+S then Ctrl+S)
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl -Shift
    Start-Sleep -Milliseconds 400
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 400
    $libPath = Join-Path $fixtureRoot 'src\lib.rs'
    $mainPath = Join-Path $fixtureRoot 'src\main.rs'
    $libAfter = [System.IO.File]::ReadAllText($libPath)
    $mainAfter = [System.IO.File]::ReadAllText($mainPath)
    $libOk = $libAfter.Contains('pub fn calc_value')
    $mainOk = $mainAfter.Contains('calc_value') -and (-not $mainAfter.Contains('compute_value'))
    $cargoCheckOk = $false
    if ($libOk -and $mainOk) {
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $null = & cargo check --manifest-path (Join-Path $fixtureRoot 'Cargo.toml') 2>&1
            $cargoCheckOk = ($LASTEXITCODE -eq 0)
        } finally {
            $ErrorActionPreference = $prevEap
        }
    }
    $renPing = Ping-Window -Hwnd $hwnd -Label 'shift-f6-rename' -BudgetMs 50
    Add-Check -Name 'w16-lsp-cross-file-rename' -Passed ($prefillOk -and $typedOk -and $pluralOk -and $libOk -and $mainOk -and $cargoCheckOk -and $renPing -le 50) `
        -Detail "prefill='$initialVal' prefillOk=$prefillOk typed='$typedVal' typedOk=$typedOk pluralOk=$pluralOk enterDismissed=$(-not $dlgStillOpen) libOk=$libOk mainOk=$mainOk cargoCheckOk=$cargoCheckOk pingMs=$renPing"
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
    $mp = Join-Path $OutDir 'wave16-refactor-manifest.json'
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
