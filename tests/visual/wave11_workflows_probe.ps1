# @author kongweiguang
# Wave 11 live workflows probe.
# Verifies real desktop daily-driver workflows inside an isolated %TEMP% Cargo+Git
# fixture and isolated --user-data-dir / KODE_RECOVERY_ROOT:
#   1. Git Branch Live: create feat/w11-live-branch -> verify on disk & pill -> switch back to main.
#   2. Diff Hunk Live: 2-hunk unstaged file -> Stage Hunk -> Revert Hunk -> verify git diff on disk.
#   3. Navigation: Ctrl+Shift+P Command Palette, Ctrl+G Go to Line 18, gutter fold chevron.
#   4. 125% & 150% UI Zoom: verify Settings OK/Cancel remain inside window bounds.
#   5. Session Persistence Across Restart: Claude + Light + 125% zoom + 2 tabs restored on relaunch.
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
if (-not (Test-Path -LiteralPath $Exe)) { throw "kode executable not found: $Exe" }
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w11-workflows-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W11WfNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W11WfNative {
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
    $ok = [W11WfNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
        $pEd = $bmp.GetPixel([int]($w * 0.78), [int]($h * 0.36))
        $luma = [Math]::Round((0.2126 * $pEd.R + 0.7152 * $pEd.G + 0.0722 * $pEd.B), 1)
        $hex = ('#{0:X2}{1:X2}{2:X2}' -f $pEd.R, $pEd.G, $pEd.B)
        Write-Host "[SHOT] $FileName ${w}x${h} bytes=$len editor=$hex luma=$luma"
        $script:Shots.Add([pscustomobject]@{ FileName = $FileName; Path = $path; Width = $w; Height = $h; Bytes = $len; EditorHex = $hex; EditorLuma = $luma })
        return [pscustomobject]@{ Path = $path; EditorHex = $hex; EditorLuma = $luma }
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
        Start-Sleep -Milliseconds 130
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 140)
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
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W11WfNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W11WfNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W11WfNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W11WfNative]::KeyLParam(0x10, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W11WfNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W11WfNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 160
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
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

function Launch-Kode {
    param([Parameter(Mandatory)][string]$ExePath, [Parameter(Mandatory)][string]$ProfDir, [Parameter(Mandatory)][string]$RecDir, [Parameter(Mandatory)][string]$Workspace)
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $RecDir, 'Process')
    $sp = [KodeVisual.Native]::CreateProcessNoActivate($ExePath, @('--user-data-dir', $ProfDir, '--renderer', $Renderer, $Workspace))
    $pidLocal = $sp.ProcessId
    $h = [IntPtr]::Zero
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
        if ($null -eq (Get-Process -Id $pidLocal -ErrorAction SilentlyContinue)) { throw 'kode exited early' }
        $h = [KodeVisual.Native]::FindMainWindow([uint32]$pidLocal)
        if ($h -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 50
    }
    if ($h -eq [IntPtr]::Zero) { throw 'main window not found' }
    $dpi = [int][KodeVisual.Native]::GetDpiForWindow($h)
    if ($dpi -le 0) { $dpi = 96 }
    $sc = $dpi / 96.0
    [void][KodeVisual.Native]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, [int][Math]::Round(1280 * $sc), [int][Math]::Round(820 * $sc), 0x0016)
    Start-Sleep -Milliseconds 1800
    $wrLocal = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($h, [ref]$wrLocal)
    return [pscustomobject]@{ Pid = $pidLocal; Hwnd = $h; Scale = $sc; Rect = $wrLocal }
}

function Open-SrcFile {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName)
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
    if ($null -eq $row) {
        $src = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$'
        if ($null -ne $src) { Click-Element -Hwnd $hwnd -El $src -Button 'double' -SettleMs 320 }
        $els = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description "$FileName in Explorer" -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$"))
        }
        $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
    }
    if ($null -eq $row) { throw "Explorer file not found: $FileName" }
    Click-Element -Hwnd $hwnd -El $row -Button 'double' -SettleMs 380
    [void](Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description "Tab $FileName" -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern ([regex]::Escape($FileName)))
    })
}

function Select-SettingsDropdown {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$Wr, [double]$Scale, [Parameter(Mandatory)][string]$RowLabel, [Parameter(Mandatory)][string]$OptionPattern)
    $els = @(Get-UiaElements -Hwnd $Hwnd)
    $lbl = Find-Uia -Elements $els -Type '*' -Pattern ("^" + [regex]::Escape($RowLabel) + "$")
    $trig = $null
    if ($null -ne $lbl -and -not $lbl.Rect.IsEmpty) {
        $trig = $els | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Type -in @('Button', 'ComboBox') -and
            [Math]::Abs(($_.Rect.Top + $_.Rect.Height / 2.0) - ($lbl.Rect.Top + $lbl.Rect.Height / 2.0)) -lt (30 * $Scale) -and
            $_.Rect.Left -gt $lbl.Rect.Right
        } | Sort-Object { $_.Rect.Left } | Select-Object -First 1
    }
    if ($null -eq $trig) {
        $trig = $els | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($Wr.Left + 260 * $Scale) -and
            $_.Type -in @('Button', 'ComboBox') -and $_.Name -match [regex]::Escape($RowLabel)
        } | Select-Object -First 1
    }
    if ($null -eq $trig) { throw "Settings dropdown '$RowLabel' not found" }
    Click-Element -Hwnd $Hwnd -El $trig -SettleMs 240
    $elsOpt = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description "Option $OptionPattern" -Predicate {
        param($e) $null -ne ($e | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($Wr.Left + 260 * $Scale) -and
            $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match $OptionPattern
        } | Select-Object -First 1)
    }
    $opt = $elsOpt | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($Wr.Left + 260 * $Scale) -and
        $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match $OptionPattern -and
        $_.Rect.Top -gt ($trig.Rect.Top + 4 * $Scale)
    } | Select-Object -First 1
    if ($null -eq $opt) {
        $opt = $elsOpt | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($Wr.Left + 260 * $Scale) -and
            $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match $OptionPattern
        } | Select-Object -Last 1
    }
    if ($null -eq $opt) { throw "Option '$OptionPattern' not found in '$RowLabel'" }
    Click-Element -Hwnd $Hwnd -El $opt -SettleMs 260
}

function New-WfFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), "[package]`nname = `"kode_w11_wf`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    $mainLines = New-Object System.Collections.Generic.List[string]
    $mainLines.Add('pub mod two_hunks;')
    $mainLines.Add('')
    $mainLines.Add('pub fn helper_block(n: i32) -> i32 {')
    $mainLines.Add('    let a = n + 1;')
    $mainLines.Add('    let b = a * 2;')
    $mainLines.Add('    let c = b + 3;')
    $mainLines.Add('    c')
    $mainLines.Add('}')
    $mainLines.Add('')
    for ($i = 10; $i -le 26; $i++) {
        $mainLines.Add("pub const LINE_${i}: i32 = $i;")
    }
    $mainLines.Add('')
    $mainLines.Add('fn main() {')
    $mainLines.Add('    println!("{}", helper_block(LINE_18));')
    $mainLines.Add('}')
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), (($mainLines -join "`n") + "`n"), $script:Utf8NoBom)

    $hunkBase = New-Object System.Collections.Generic.List[string]
    $hunkBase.Add('pub fn top_hunk() -> i32 {')
    $hunkBase.Add('    let v = 1;')
    $hunkBase.Add('    v')
    $hunkBase.Add('}')
    for ($i = 5; $i -le 26; $i++) { $hunkBase.Add("pub const PAD_${i}: i32 = $i;") }
    $hunkBase.Add('pub fn bottom_hunk() -> i32 {')
    $hunkBase.Add('    let w = 10;')
    $hunkBase.Add('    w')
    $hunkBase.Add('}')
    [System.IO.File]::WriteAllText((Join-Path $src 'two_hunks.rs'), (($hunkBase -join "`n") + "`n"), $script:Utf8NoBom)

    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave11 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init wave11 workflows fixture' | Out-Null

    # Modify both separated functions so git diff produces 2 distinct hunks.
    $hunkMod = $hunkBase.ToArray()
    $hunkMod[1] = '    let v = 999; // HUNK1_MOD'
    $hunkMod[$hunkMod.Length - 3] = '    let w = 888; // HUNK2_MOD'
    [System.IO.File]::WriteAllText((Join-Path $src 'two_hunks.rs'), (($hunkMod -join "`n") + "`n"), $script:Utf8NoBom)
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w11-wf-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w11-wf-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-WfFixture -Root $fixtureRoot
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

    # ===== SESSION 1 =====
    $sess = Launch-Kode -ExePath $resolvedExe -ProfDir $prof -RecDir $rec -Workspace $fixtureRoot
    $pidVal = $sess.Pid; $hwnd = $sess.Hwnd; $scale = $sess.Scale; $wr = $sess.Rect
    [void](Ping-Window -Hwnd $hwnd -Label 's1-startup' -BudgetMs 500)

    # 1. Git Branch Live: create feat/w11-live-branch -> verify -> switch back to main
    Write-Host '=== 1. Git Branch Live ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $brPill = Find-Uia -Elements $els -Type 'Button' -Pattern '^Switch branch '
    $branchCreated = $false; $branchReturned = $false
    if ($null -ne $brPill) {
        Click-Element -Hwnd $hwnd -El $brPill -SettleMs 320
        $elsBp = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'Branch popup New Branch' -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'New Branch')
        }
        $newBr = Find-Uia -Elements $elsBp -Type 'MenuItem' -Pattern 'New Branch'
        if ($null -eq $newBr) { $newBr = Find-Uia -Elements $elsBp -Type 'Button' -Pattern 'New Branch' }
        if ($null -ne $newBr) {
            Click-Element -Hwnd $hwnd -El $newBr -SettleMs 260
            Send-TextChars -Hwnd $hwnd -Text 'feat/w11-live-branch'
            Start-Sleep -Milliseconds 180
            [void](Save-Shot -Hwnd $hwnd -FileName 'w11-git-branch-create.png' -WaitMs 200)
            Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 850
            $cur1 = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
            $branchCreated = ($cur1 -eq 'feat/w11-live-branch')
            # Switch back to main via Branch Popup
            $els = @(Get-UiaElements -Hwnd $hwnd)
            $brPill2 = Find-Uia -Elements $els -Type 'Button' -Pattern '^Switch branch '
            if ($null -ne $brPill2) {
                Click-Element -Hwnd $hwnd -El $brPill2 -SettleMs 320
                $elsBp2 = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'main branch in popup' -Predicate {
                    param($e) $null -ne ($e | Where-Object {
                        -not $_.Rect.IsEmpty -and $_.Rect.Top -gt ($wr.Top + 150 * $scale) -and $_.Rect.Left -lt ($wr.Left + 620 * $scale) -and
                        $_.Name -match '^main(\s|$)'
                    } | Select-Object -First 1)
                }
                $mainBr = $elsBp2 | Where-Object {
                    -not $_.Rect.IsEmpty -and $_.Rect.Top -gt ($wr.Top + 150 * $scale) -and $_.Rect.Left -lt ($wr.Left + 620 * $scale) -and
                    $_.Type -in @('MenuItem', 'ListItem', 'Button', 'TreeItem') -and $_.Name -match '^main(\s|$)'
                } | Select-Object -First 1
                if ($null -ne $mainBr) {
                    Click-Element -Hwnd $hwnd -El $mainBr -SettleMs 340
                    # If row opens a submenu (main >), click Checkout inside submenu; else verify directly
                    $cur2 = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
                    if ($cur2 -ne 'main') {
                        $elsSub = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'main submenu Checkout' -Predicate {
                            param($e) $null -ne (Find-Uia -Elements $e -Type '*' -Pattern '^Checkout$|^Checkout Branch$')
                        }
                        $chkItem = $elsSub | Where-Object {
                            -not $_.Rect.IsEmpty -and $_.Type -eq 'MenuItem' -and $_.Name -match '^Checkout$|^Checkout Branch$'
                        } | Select-Object -First 1
                        if ($null -eq $chkItem) {
                            $chkItem = $elsSub | Where-Object {
                                -not $_.Rect.IsEmpty -and $_.Type -in @('ListItem', 'Button') -and $_.Name -match '^Checkout$|^Checkout Branch$'
                            } | Select-Object -First 1
                        }
                        if ($null -ne $chkItem) {
                            Click-Element -Hwnd $hwnd -El $chkItem -SettleMs 250
                        } else {
                            $subDump = ($elsSub | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Top -gt ($wr.Top + 150 * $scale) -and $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name } | Select-Object -First 14 | ForEach-Object { "$($_.Type):$($_.Name)" }) -join ' | '
                            Write-Host "[BRANCH_SUBMENU] Checkout missing; sample: $subDump"
                        }
                        # Poll up to 2.0s every 150ms for async git checkout to land on disk
                        $pollSw = [System.Diagnostics.Stopwatch]::StartNew()
                        $cur2 = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
                        while ($cur2 -ne 'main' -and $pollSw.ElapsedMilliseconds -lt 2000) {
                            Start-Sleep -Milliseconds 150
                            $cur2 = (& git -C $fixtureRoot branch --show-current 2>$null | Out-String).Trim()
                        }
                    }
                    $branchReturned = ($cur2 -eq 'main')
                }
                # Always dismiss Branch Popup cleanly before clicking Commit rail button
                Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
                if (-not $branchReturned) { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180 }
            }
        }
    }
    $brPing = Ping-Window -Hwnd $hwnd -Label 'branch-ops' -BudgetMs $PingBudgetMs
    Add-Check -Name 'w11-git-branch-create-switch' -Passed ($branchCreated -and $branchReturned -and $brPing -le $PingBudgetMs) `
        -Detail "created=$branchCreated returned=$branchReturned pingMs=$brPing"

    # 2. Diff Hunk Live: Stage Hunk -> Revert Hunk on src/two_hunks.rs
    Write-Host '=== 2. Diff Hunk Live ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $cmBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Commit$'
    if ($null -ne $cmBtn) { Click-Element -Hwnd $hwnd -El $cmBtn -SettleMs 420 }
    $elsCm = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'two_hunks.rs in Commit panel' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Changes|Staged|Unstaged|Commit message' } | Select-Object -First 1) -and
                 $null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'two_hunks\.rs')
    }
    $thRow = $elsCm | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -lt ($wr.Left + 300 * $scale) -and $_.Name -match 'two_hunks\.rs' -and $_.Type -in @('TreeItem', 'Button', 'ListItem') } | Select-Object -First 1
    if ($null -ne $thRow) {
        # In the Commit panel, single-click opens the Diff tab (double-click opens Editor).
        Click-Element -Hwnd $hwnd -El $thRow -Button 'left' -SettleMs 650
    }
    $elsDiff = Wait-Uia -Hwnd $hwnd -TimeoutMs 3500 -Description 'Diff hunk buttons' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern 'Stage Hunk|Revert Hunk')
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-diff-hunk-ops.png' -WaitMs 260)
    $stageHunkBtn = Find-Uia -Elements $elsDiff -Type 'Button' -Pattern '^Stage Hunk$'
    $stagedOk = $false; $revertedOk = $false
    if ($null -ne $stageHunkBtn) {
        Click-Element -Hwnd $hwnd -El $stageHunkBtn -SettleMs 650
        $cached = (& git -C $fixtureRoot diff --cached -- src/two_hunks.rs 2>$null | Out-String)
        $stagedOk = $cached.Contains('HUNK1_MOD')
        $elsDiff2 = @(Get-UiaElements -Hwnd $hwnd)
        $revertHunkBtn = Find-Uia -Elements $elsDiff2 -Type 'Button' -Pattern '^Revert Hunk$'
        if ($null -ne $revertHunkBtn) {
            Click-Element -Hwnd $hwnd -El $revertHunkBtn -SettleMs 650
            $diskText = [System.IO.File]::ReadAllText((Join-Path $fixtureRoot 'src\two_hunks.rs'))
            $revertedOk = -not $diskText.Contains('HUNK2_MOD')
        }
    }
    Add-Check -Name 'w11-diff-hunk-stage-revert' -Passed ($stagedOk -and $revertedOk) `
        -Detail "stageBtnFound=$($null -ne $stageHunkBtn) stagedOk=$stagedOk revertedOk=$revertedOk"

    # 3. Navigation: Command Palette + Go to Line 18 + fold chevron
    Write-Host '=== 3. Navigation & Fold ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $projBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Project$'
    if ($null -ne $projBtn) {
        Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 380
        [void](Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'Project Explorer open' -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern 'Cargo\.toml|src|main\.rs')
        })
    }
    Open-SrcFile -Hwnd $hwnd -FileName 'main.rs'
    Send-Chord -Hwnd $hwnd -Vk 0x50 -Ctrl -Shift
    Start-Sleep -Milliseconds 360
    $elsCp = Wait-Uia -Hwnd $hwnd -TimeoutMs 2000 -Description 'Command Palette open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'Edit' -and $_.Name -match 'Command|Quick Open|Search|>|Type a command' } | Select-Object -First 1)
    }
    $cpOpen = $null -ne ($elsCp | Where-Object { $_.Type -eq 'Edit' -and $_.Name -match 'Command|Quick Open|Search|>|Type a command' } | Select-Object -First 1)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-command-palette.png' -WaitMs 220)
    Add-Check -Name 'w11-command-palette-shortcut' -Passed $cpOpen -Detail "cpOpen=$cpOpen"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180

    # Ctrl+G Go to Line 18
    Send-Chord -Hwnd $hwnd -Vk 0x47 -Ctrl
    Start-Sleep -Milliseconds 260
    Send-TextChars -Hwnd $hwnd -Text '18'
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 280
    $elsLn = @(Get-UiaElements -Hwnd $hwnd)
    $lnBtn = Find-Uia -Elements $elsLn -Type 'Button' -Pattern 'Ln 18'
    $gotoOk = ($null -ne $lnBtn)
    # Try clicking fold chevron near line 3 in left gutter of editor
    $docMain = Find-Uia -Elements $elsLn -Type 'Document' -Pattern 'main\.rs'
    if ($null -ne $docMain -and -not $docMain.Rect.IsEmpty) {
        Click-Screen -Hwnd $hwnd -ScreenX ($docMain.Rect.Left + 48 * $scale) -ScreenY ($docMain.Rect.Top + 60 * $scale) -SettleMs 220
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-goto-line-fold.png' -WaitMs 240)
    Add-Check -Name 'w11-goto-line-18' -Passed $gotoOk -Detail "ln18Found=$gotoOk status='$($lnBtn.Name)'"

    # Ensure both main.rs and two_hunks.rs are open as real editor tabs (not only Diff · two_hunks.rs)
    Open-SrcFile -Hwnd $hwnd -FileName 'two_hunks.rs'
    [void](Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'Editor tab two_hunks.rs (non-Diff)' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -eq 'two_hunks.rs' } | Select-Object -First 1)
    })
    $elsTabs = @(Get-UiaElements -Hwnd $hwnd)
    $edTabHunk = $elsTabs | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -eq 'two_hunks.rs' } | Select-Object -First 1
    if ($null -eq $edTabHunk) {
        $thExplorer = $elsTabs | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^two_hunks\.rs(\s.*)?$' } | Select-Object -First 1
        if ($null -ne $thExplorer) { Click-Element -Hwnd $hwnd -El $thExplorer -Button 'double' -SettleMs 420 }
    }

    # 4. 125% & 150% UI Zoom + Claude Light + session persistence setup
    Write-Host '=== 4. UI Zoom 125% & 150% ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$'
    Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 300
    [void](Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Settings modal' -Predicate { param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Settings$') })
    Select-SettingsDropdown -Hwnd $hwnd -Wr $wr -Scale $scale -RowLabel 'UI Zoom' -OptionPattern '125%'
    $elsZ125 = @(Get-UiaElements -Hwnd $hwnd)
    $ok125 = Find-Uia -Elements $elsZ125 -Type 'Button' -Pattern '^OK$'
    $cancel125 = Find-Uia -Elements $elsZ125 -Type 'Button' -Pattern '^Cancel$'
    $z125InBounds = ($null -ne $ok125 -and $null -ne $cancel125 -and $ok125.Rect.Right -le $wr.Right -and $ok125.Rect.Bottom -le $wr.Bottom -and $cancel125.Rect.Right -le $wr.Right)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zoom-125-settings.png' -WaitMs 260)
    Add-Check -Name 'w11-zoom-125-bounds' -Passed $z125InBounds -Detail "inBounds=$z125InBounds"

    Select-SettingsDropdown -Hwnd $hwnd -Wr $wr -Scale $scale -RowLabel 'UI Zoom' -OptionPattern '150%'
    $elsZ150 = @(Get-UiaElements -Hwnd $hwnd)
    $ok150 = Find-Uia -Elements $elsZ150 -Type 'Button' -Pattern '^OK$'
    $z150InBounds = ($null -ne $ok150 -and $ok150.Rect.Right -le $wr.Right -and $ok150.Rect.Bottom -le $wr.Bottom)
    if ($null -ne $ok150) { Click-Element -Hwnd $hwnd -El $ok150 -SettleMs 320 }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zoom-150-main.png' -WaitMs 280)
    Add-Check -Name 'w11-zoom-150-bounds' -Passed $z150InBounds -Detail "inBounds=$z150InBounds"

    # Configure non-default state for restart persistence: Claude + Light + 125% zoom
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$'
    if ($null -ne $settingsBtn) {
        Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 300
        $elsP = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Settings for persistence' -Predicate { param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Settings$') }
        $lightBtn = $elsP | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and $_.Type -in @('Button', 'RadioButton', 'TabItem') -and $_.Name -eq 'Light' } | Select-Object -First 1
        if ($null -ne $lightBtn) { Click-Element -Hwnd $hwnd -El $lightBtn -SettleMs 220 }
        Select-SettingsDropdown -Hwnd $hwnd -Wr $wr -Scale $scale -RowLabel 'Color Theme' -OptionPattern '^Claude$'
        Select-SettingsDropdown -Hwnd $hwnd -Wr $wr -Scale $scale -RowLabel 'UI Zoom' -OptionPattern '125%'
        $elsSave = @(Get-UiaElements -Hwnd $hwnd)
        $okSave = Find-Uia -Elements $elsSave -Type 'Button' -Pattern '^OK$'
        if ($null -ne $okSave) { Click-Element -Hwnd $hwnd -El $okSave -SettleMs 450 }
    }
    Start-Sleep -Milliseconds 500
    Stop-OwnProcessTree -ProcessId $pidVal
    $pidVal = 0

    # ===== SESSION 2 (RESTART PERSISTENCE) =====
    Write-Host '=== 5. Session Persistence Across Restart ==='
    $sess2 = Launch-Kode -ExePath $resolvedExe -ProfDir $prof -RecDir $rec -Workspace $fixtureRoot
    $pidVal = $sess2.Pid; $hwnd2 = $sess2.Hwnd
    [void](Ping-Window -Hwnd $hwnd2 -Label 's2-startup' -BudgetMs 500)
    $shot2 = Save-Shot -Hwnd $hwnd2 -FileName 'w11-session-restored.png' -WaitMs 450
    $els2 = @(Get-UiaElements -Hwnd $hwnd2)
    $tabMain = Find-Uia -Elements $els2 -Type 'TabItem' -Pattern 'main\.rs'
    $tabHunk = Find-Uia -Elements $els2 -Type 'TabItem' -Pattern 'two_hunks\.rs'
    $cfgText = [System.IO.File]::ReadAllText((Join-Path $prof 'settings.jsonc'))
    $lightRestored = ($shot2.EditorLuma -gt 235.0)
    $zoomRestored = $cfgText -match '"workbench\.uiScale"\s*:\s*1\.25|"uiScalePct"\s*:\s*125|125'
    $tabsRestored = ($null -ne $tabMain -and $null -ne $tabHunk)
    Add-Check -Name 'w11-session-persistence' -Passed ($lightRestored -and $zoomRestored -and $tabsRestored) `
        -Detail "lightRestored=$lightRestored luma=$($shot2.EditorLuma) bg=$($shot2.EditorHex) zoomRestored=$zoomRestored tabsRestored=$tabsRestored"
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
    $mp = Join-Path $OutDir 'wave11-workflows-manifest.json'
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
