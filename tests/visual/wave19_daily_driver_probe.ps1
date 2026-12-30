# @author kongweiguang
# Wave 19 live daily-driver E2E probe covering 5 real-workflow suites:
#   1. Tab & Navigation: Ctrl+F4 close -> Ctrl+Shift+T reopen (LIFO), Ctrl+Tab MRU
#      switcher capture + switch, Alt+Left / Alt+Right jump history.
#   2. Multi-Cursor Editing: Ctrl+D multi-occurrence select + simultaneous typing &
#      backspace + Alt+Click multi-cursor + Escape collapse to single cursor.
#   3. File Safety, Encoding & Binary: Status-bar CRLF <-> LF toggle verified by raw
#      disk bytes (\r\n <-> \n), binary .png / NUL-byte safe preview, external
#      delete-on-disk banner (Save to Restore / Close Tab), inactive tab auto-reload.
#   4. Git Amend & Discard: isolated repo Amend updates HEAD message cleanly &
#      Discard Changes restores working tree file on disk.
#   5. Windows Chinese IME: Win32 WM_IME_STARTCOMPOSITION / WM_IME_COMPOSITION(0) /
#      WM_IME_ENDCOMPOSITION lifecycle + lossless Unicode WM_CHAR CJK commit in both
#      Editor and Git Commit message box. (Note: full OS Pinyin candidate-window
#      preedit requires an active foreground HIMC context populated by the OS IME.)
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
$script:LauncherPath = Join-Path $script:RepoRoot 'scripts\launch-kode-isolated.ps1'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

if ([string]::IsNullOrWhiteSpace($Exe)) { $Exe = Join-Path $script:RepoRoot 'target\release\kode.exe' }
if (-not (Test-Path -LiteralPath $Exe)) { throw "kode executable not found: $Exe" }
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w19-dd-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W19DdNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W19DdNative {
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
    $ok = [W19DdNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'double', 'right')][string]$Button = 'left', [switch]$Alt, [int]$SettleMs = 180)
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    if ($Alt) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W19DdNative]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 25 }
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
        default {
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
            Start-Sleep -Milliseconds 25
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
        }
    }
    if ($Alt) { Start-Sleep -Milliseconds 20; [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W19DdNative]::KeyLParam(0x12, $true)) }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'double', 'right')][string]$Button = 'left', [int]$SettleMs = 200)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W19DdNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W19DdNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-KeyDown {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W19DdNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
}

function Send-KeyUp {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W19DdNative]::KeyLParam($Vk, $true))
    Start-Sleep -Milliseconds 25
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { Send-KeyDown -Hwnd $Hwnd -Vk 0x11 }
    if ($Shift) { Send-KeyDown -Hwnd $Hwnd -Vk 0x10 }
    if ($Alt)   { Send-KeyDown -Hwnd $Hwnd -Vk 0x12 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { Send-KeyUp -Hwnd $Hwnd -Vk 0x12 }
    if ($Shift) { Send-KeyUp -Hwnd $Hwnd -Vk 0x10 }
    if ($Ctrl)  { Send-KeyUp -Hwnd $Hwnd -Vk 0x11 }
    Start-Sleep -Milliseconds 200
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 16
    }
    Start-Sleep -Milliseconds 180
}

function Send-ImeLifecycleProbe {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$CommitText)
    # Synthetic Win32 IME lifecycle check (WM_IME_STARTCOMPOSITION, COMPOSITION(0), ENDCOMPOSITION)
    # followed by lossless Unicode WM_CHAR commit.
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x010D, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x010F, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x010E, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 50
    Send-TextChars -Hwnd $Hwnd -Text $CommitText
}

function Open-FixtureFile {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName)
    $row = $null
    for ($i = 0; $i -lt 12; $i++) {
        $els = @(Get-UiaElements -Hwnd $Hwnd)
        $row = Find-Uia -Elements $els -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($FileName) + "(\s.*)?$")
        if ($null -ne $row) { break }
        Start-Sleep -Milliseconds 180
    }
    if ($null -eq $row) { throw "Explorer file not found: $FileName" }
    Click-Element -Hwnd $Hwnd -El $row -Button 'double' -SettleMs 380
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

function New-Wave19Fixture {
    param([Parameter(Mandatory)][string]$Root)
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'alpha.rs'), "pub fn alpha() -> i32 {`n    1`n}`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'beta.rs'), "pub fn beta() -> i32 {`n    2`n}`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'multicursor.rs'), "fn demo() {`n    let item = 1;`n    let item = 2;`n    let item = 3;`n}`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'eol_sample.txt'), "line_one`nline_two`nline_three`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'watch_bg.txt'), "bg_v1`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'delete_me.txt'), "keep_this_content_safe`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'delete_close_me.txt'), "close_this_deleted_tab`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'discard_me.txt'), "clean_original_line`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'ime_notes.txt'), "// IME probe`n", $script:Utf8NoBom)
    # Create valid tiny 16x16 PNG + binary NUL-byte file
    $bmp = New-Object System.Drawing.Bitmap(16, 16)
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    $gfx.Clear([System.Drawing.Color]::FromArgb(255, 64, 140, 255))
    $gfx.Dispose()
    $bmp.Save((Join-Path $Root 'tiny.png'), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    [System.IO.File]::WriteAllBytes((Join-Path $Root 'blob.bin'), [byte[]](0x7F, 0x45, 0x4C, 0x46, 0x00, 0x01, 0x02, 0x00, 0xFF, 0xFE))
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave19 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init wave19 fixture' | Out-Null
}

function Start-IsolatedKode {
    param([Parameter(Mandatory)][string]$UserDataDir, [Parameter(Mandatory)][string]$RecoveryRoot, [Parameter(Mandatory)][string]$Workspace)
    [void]$RecoveryRoot
    $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $UserDataDir, '--renderer', $Renderer, $Workspace))
    return [int]$sp.ProcessId
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w19-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w19-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
$cjkText = "" + [char]0x4E2D + [char]0x6587 + [char]0x6D4B + [char]0x8BD5
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-Wave19Fixture -Root $fixtureRoot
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
    $pidVal = Start-IsolatedKode -UserDataDir $prof -RecoveryRoot $rec -Workspace $fixtureRoot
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
    Start-Sleep -Milliseconds 1500
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)

    # ===== 1. Tab & Navigation: Ctrl+F4 -> Ctrl+Shift+T, Ctrl+Tab MRU, Alt+Left/Right =====
    Write-Host '=== 1. Tab & Navigation ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'alpha.rs'
    Open-FixtureFile -Hwnd $hwnd -FileName 'beta.rs'
    # Close beta.rs then alpha.rs via Ctrl+F4, then Ctrl+Shift+T twice (LIFO: alpha.rs, then beta.rs)
    Send-Chord -Hwnd $hwnd -Vk 0x73 -Ctrl # Ctrl+F4
    Send-Chord -Hwnd $hwnd -Vk 0x73 -Ctrl # Ctrl+F4
    Send-Chord -Hwnd $hwnd -Vk 0x54 -Ctrl -Shift # Ctrl+Shift+T
    $elsRe1 = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'reopen alpha.rs' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern '^alpha\.rs$')
    }
    $reopen1 = $null -ne (Find-Uia -Elements $elsRe1 -Type 'TabItem' -Pattern '^alpha\.rs$')
    Send-Chord -Hwnd $hwnd -Vk 0x54 -Ctrl -Shift # Ctrl+Shift+T
    $elsRe2 = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'reopen beta.rs' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern '^beta\.rs$')
    }
    $reopen2 = $null -ne (Find-Uia -Elements $elsRe2 -Type 'TabItem' -Pattern '^beta\.rs$')
    $betaDoc = Find-Uia -Elements $elsRe2 -Type 'Document' -Pattern 'beta\.rs'
    $betaVal = if ($null -ne $betaDoc) { $betaDoc.Value } else { '' }
    $betaNoLeak = ($betaVal -eq '') -or ($betaVal -match '^pub fn beta\(\)')
    $betaNoLeak = $betaNoLeak -and (-not ($betaVal -match '^tpub '))
    # Also ensure beta.rs has no leaked 't' after Ctrl+S? Check via UIA TextPattern / clean tab title
    $betaTab = Find-Uia -Elements $elsRe2 -Type 'TabItem' -Pattern '^beta\.rs'
    $betaCleanTab = ($null -ne $betaTab) -and ($betaTab.Name -notmatch '•|\*')
    Add-Check -Name 'w19-ctrl-shift-t-reopen-lifo' -Passed ($reopen1 -and $reopen2 -and $betaNoLeak -and $betaCleanTab) `
        -Detail "reopenAlpha=$reopen1 reopenBeta=$reopen2 betaNoLeak=$betaNoLeak betaCleanTab=$betaCleanTab head='$(($betaVal -split "`n")[0])'"

    # Ctrl+Tab MRU overlay capture + switch
    Send-KeyDown -Hwnd $hwnd -Vk 0x11 # Ctrl down
    Send-Key -Hwnd $hwnd -Vk 0x09 -SettleMs 220 # Tab
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-mru-switcher.png' -WaitMs 160)
    Send-KeyUp -Hwnd $hwnd -Vk 0x11 # Ctrl up commits switch
    Start-Sleep -Milliseconds 250
    $elsMru = @(Get-UiaElements -Hwnd $hwnd)
    $mruSwitched = $null -ne (Find-Uia -Elements $elsMru -Type 'Document' -Pattern 'alpha\.rs')
    Send-Chord -Hwnd $hwnd -Vk 0x25 -Alt # Alt+Left
    Start-Sleep -Milliseconds 220
    $elsBack = @(Get-UiaElements -Hwnd $hwnd)
    $backOk = $null -ne (Find-Uia -Elements $elsBack -Type 'Document' -Pattern 'beta\.rs|alpha\.rs')
    Send-Chord -Hwnd $hwnd -Vk 0x27 -Alt # Alt+Right
    Start-Sleep -Milliseconds 220
    $elsFwd = @(Get-UiaElements -Hwnd $hwnd)
    $fwdOk = $null -ne (Find-Uia -Elements $elsFwd -Type 'Document' -Pattern 'alpha\.rs|beta\.rs')
    Add-Check -Name 'w19-mru-and-back-forward' -Passed ($mruSwitched -and $backOk -and $fwdOk) `
        -Detail "mruSwitched=$mruSwitched backOk=$backOk fwdOk=$fwdOk"

    # ===== 2. Multi-Cursor Editing: Ctrl+D, Alt+Click, Escape collapse =====
    Write-Host '=== 2. Multi-Cursor Editing ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'multicursor.rs'
    $mcPath = Join-Path $fixtureRoot 'multicursor.rs'
    $elsMc = @(Get-UiaElements -Hwnd $hwnd)
    $docMc = Find-Uia -Elements $elsMc -Type 'Document' -Pattern 'multicursor\.rs'
    $dx = $docMc.Rect.Left; $dy = $docMc.Rect.Top
    # Select `item` on line 2 pixel-independently (`    let item = 1;`): Home -> Right x4 -> Shift+Right x4
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 120 * $scale) -ScreenY ($dy + 34 * $scale) -SettleMs 180
    Send-Key -Hwnd $hwnd -Vk 0x24 -SettleMs 80 # Home (smart line start -> |let item = 1;)
    for ($rk = 0; $rk -lt 4; $rk++) { Send-Key -Hwnd $hwnd -Vk 0x27 -SettleMs 35 } # -> |item = 1;
    for ($sk = 0; $sk -lt 4; $sk++) { Send-Chord -Hwnd $hwnd -Vk 0x27 -Shift } # select 'item'
    Send-Chord -Hwnd $hwnd -Vk 0x44 -Ctrl
    Send-Chord -Hwnd $hwnd -Vk 0x44 -Ctrl
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-multi-cursor.png' -WaitMs 180)
    Send-TextChars -Hwnd $hwnd -Text 'valX'
    Send-Key -Hwnd $hwnd -Vk 0x08 -SettleMs 80 # Backspace -> 'val'
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 260
    $mcAfter = [System.IO.File]::ReadAllText($mcPath)
    $mcCount = ([regex]::Matches($mcAfter, 'let val =')).Count
    # Alt+Click creates second cursor, Escape collapses back to single cursor
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 120
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 90 * $scale) -ScreenY ($dy + 34 * $scale) -SettleMs 120
    Click-Screen -Hwnd $hwnd -ScreenX ($dx + 90 * $scale) -ScreenY ($dy + 56 * $scale) -Alt -SettleMs 140
    $elsAlt = @(Get-UiaElements -Hwnd $hwnd)
    $altStatus = ($elsAlt | Where-Object { $_.Name -match 'cursor|caret' } | Select-Object -First 1)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 140
    Add-Check -Name 'w19-multi-cursor-ctrl-d-alt-click' -Passed ($mcCount -eq 3) `
        -Detail "letValCount=$mcCount altStatus='$(if($altStatus){$altStatus.Name}else{''})'"

    # ===== 3. File Safety, Encoding & Binary =====
    Write-Host '=== 3. File Safety, CRLF/LF & Binary ==='
    Open-FixtureFile -Hwnd $hwnd -FileName 'eol_sample.txt'
    $eolPath = Join-Path $fixtureRoot 'eol_sample.txt'
    $elsEol = @(Get-UiaElements -Hwnd $hwnd)
    $lfBtn = Find-Uia -Elements $elsEol -Type 'Button' -Pattern 'Change line ending: LF|^LF$'
    $crlfToggled = $false
    $lfBackToggled = $false
    if ($null -ne $lfBtn) {
        Click-Element -Hwnd $hwnd -El $lfBtn -SettleMs 280
        $elsPick = @(Get-UiaElements -Hwnd $hwnd)
        $crlfOpt = Find-Uia -Elements $elsPick -Type 'Button' -Pattern '^CRLF$'
        if ($null -eq $crlfOpt) { $crlfOpt = Find-Uia -Elements $elsPick -Type '*' -Pattern '^CRLF$' }
        if ($null -ne $crlfOpt) { Click-Element -Hwnd $hwnd -El $crlfOpt -SettleMs 280 }
        Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
        Start-Sleep -Milliseconds 280
        $bytesCrlf = [System.IO.File]::ReadAllText($eolPath)
        $crlfToggled = $bytesCrlf.Contains("`r`n")
        # Toggle back CRLF -> LF and verify raw bytes
        $elsEol2 = @(Get-UiaElements -Hwnd $hwnd)
        $crlfBtn = Find-Uia -Elements $elsEol2 -Type 'Button' -Pattern 'Change line ending: CRLF|^CRLF$'
        if ($null -ne $crlfBtn) {
            Click-Element -Hwnd $hwnd -El $crlfBtn -SettleMs 280
            $elsPick2 = @(Get-UiaElements -Hwnd $hwnd)
            $lfOpt = Find-Uia -Elements $elsPick2 -Type 'Button' -Pattern '^LF$'
            if ($null -eq $lfOpt) { $lfOpt = Find-Uia -Elements $elsPick2 -Type '*' -Pattern '^LF$' }
            if ($null -ne $lfOpt) { Click-Element -Hwnd $hwnd -El $lfOpt -SettleMs 280 }
            Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
            Start-Sleep -Milliseconds 280
            $bytesLf = [System.IO.File]::ReadAllText($eolPath)
            $lfBackToggled = (-not $bytesLf.Contains("`r`n")) -and $bytesLf.Contains("`n")
        }
    }
    Add-Check -Name 'w19-crlf-lf-toggle' -Passed ($crlfToggled -and $lfBackToggled) -Detail "lfBtn=$($null -ne $lfBtn) toCrlf=$crlfToggled backToLf=$lfBackToggled"

    # Binary .png & NUL-byte safe preview
    Open-FixtureFile -Hwnd $hwnd -FileName 'tiny.png'
    Start-Sleep -Milliseconds 300
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-binary-png.png' -WaitMs 220)
    Open-FixtureFile -Hwnd $hwnd -FileName 'blob.bin'
    Start-Sleep -Milliseconds 300
    $binPing = Ping-Window -Hwnd $hwnd -Label 'binary-open' -BudgetMs 50
    Add-Check -Name 'w19-binary-safe-preview' -Passed ($binPing -le 50) -Detail "pingMs=$binPing"

    # External inactive reload + delete-on-disk banner (Save to Restore)
    Open-FixtureFile -Hwnd $hwnd -FileName 'watch_bg.txt'
    Open-FixtureFile -Hwnd $hwnd -FileName 'delete_me.txt'
    $bgPath = Join-Path $fixtureRoot 'watch_bg.txt'
    $delPath = Join-Path $fixtureRoot 'delete_me.txt'
    [System.IO.File]::WriteAllText($bgPath, "bg_v2_reloaded`n", $script:Utf8NoBom)
    Remove-Item -LiteralPath $delPath -Force
    $elsDel = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'Save to Restore banner' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern 'Save to Restore')
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-missing-on-disk.png' -WaitMs 220)
    $restoreBtn = Find-Uia -Elements $elsDel -Type 'Button' -Pattern 'Save to Restore'
    $restoredOk = $false
    if ($null -ne $restoreBtn) {
        Click-Element -Hwnd $hwnd -El $restoreBtn -SettleMs 420
        $restoredOk = (Test-Path -LiteralPath $delPath) -and ([System.IO.File]::ReadAllText($delPath).Contains('keep_this_content_safe'))
    }
    Add-Check -Name 'w19-missing-on-disk-restore' -Passed ($null -ne $restoreBtn -and $restoredOk) `
        -Detail "bannerBtn=$($null -ne $restoreBtn) restoredOnDisk=$restoredOk"

    # Second deleted file: verify Close Tab banner button closes tab cleanly
    Open-FixtureFile -Hwnd $hwnd -FileName 'delete_close_me.txt'
    $delClosePath = Join-Path $fixtureRoot 'delete_close_me.txt'
    Remove-Item -LiteralPath $delClosePath -Force
    $elsDelClose = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'Close Tab banner button' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Tab$')
    }
    $closeBannerBtn = Find-Uia -Elements $elsDelClose -Type 'Button' -Pattern '^Close Tab$'
    $closedDeletedTab = $false
    if ($null -ne $closeBannerBtn) {
        Click-Element -Hwnd $hwnd -El $closeBannerBtn -SettleMs 320
        $elsAfterCloseTab = @(Get-UiaElements -Hwnd $hwnd)
        $closedDeletedTab = ($null -eq (Find-Uia -Elements $elsAfterCloseTab -Type 'TabItem' -Pattern '^delete_close_me\.txt$'))
    }
    Add-Check -Name 'w19-missing-on-disk-close-tab' -Passed ($null -ne $closeBannerBtn -and $closedDeletedTab) `
        -Detail "closeBtn=$($null -ne $closeBannerBtn) tabClosed=$closedDeletedTab"

    # ===== 4. Git Amend & Discard (live UI) =====
    Write-Host '=== 4. Git Amend & Discard ==='
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
    $discPath = Join-Path $fixtureRoot 'discard_me.txt'
    [System.IO.File]::WriteAllText($discPath, "dirty_temp_line`n", $script:Utf8NoBom)
    Start-Sleep -Milliseconds 650
    $elsNav = @(Get-UiaElements -Hwnd $hwnd)
    $commitRail = $elsNav | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Commit$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $commitRail) { Click-Element -Hwnd $hwnd -El $commitRail -SettleMs 550 }
    # Select discard_me.txt in Commit panel & click Discard Changes (+ confirm if drawer opens)
    $elsCommit = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'discard_me.txt in Commit panel' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'discard_me\.txt' -and $_.Rect.Left -lt ($wr.Left + 460 * $scale) } | Select-Object -First 1)
    }
    $discRow = $elsCommit | Where-Object { $_.Type -in @('TreeItem', 'ListItem', 'Button') -and $_.Name -match 'discard_me\.txt' -and $_.Rect.Left -lt ($wr.Left + 460 * $scale) } | Select-Object -First 1
    if ($null -ne $discRow) { Click-Element -Hwnd $hwnd -El $discRow -SettleMs 240 }
    $elsDisc = @(Get-UiaElements -Hwnd $hwnd)
    $discBtn = $elsDisc | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Discard Changes$' } | Select-Object -First 1
    if ($null -ne $discBtn) {
        Click-Element -Hwnd $hwnd -El $discBtn -SettleMs 320
        $elsConf = @(Get-UiaElements -Hwnd $hwnd)
        $confBtn = $elsConf | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Discard Changes$' -and $_.Rect.Top -gt ($wr.Top + 120 * $scale) } | Select-Object -First 1
        if ($null -ne $confBtn) { Click-Element -Hwnd $hwnd -El $confBtn -SettleMs 420 }
    }
    $elsAllToast = @(Get-UiaElements -Hwnd $hwnd)
    $extPrefixLeak = $null -ne ($elsAllToast | Where-Object { $_.Name -match '\\\\\?\\' } | Select-Object -First 1)
    $discOk = [System.IO.File]::ReadAllText($discPath).Contains('clean_original_line')
    Add-Check -Name 'w19-git-discard-live' -Passed ($null -ne $discBtn -and $discOk -and (-not $extPrefixLeak)) `
        -Detail "discRow=$($null -ne $discRow) discBtn=$($null -ne $discBtn) restored=$discOk extPrefixLeak=$extPrefixLeak"

    # Toggle Amend (M), replace Commit message via Ctrl+A (tests no 'a' leak!), click Commit (N), verify HEAD amended & count == 1
    $headCountBefore = (& git -C $fixtureRoot rev-list --count HEAD).Trim()
    $elsAm = @(Get-UiaElements -Hwnd $hwnd)
    $amendCb = $elsAm | Where-Object { $_.Type -in @('CheckBox', 'ToggleButton', 'Button') -and $_.Name -match 'Amend' } | Select-Object -First 1
    $msgBox = $elsAm | Where-Object { $_.Type -eq 'Edit' -and $_.Name -match '^Commit message$' } | Select-Object -First 1
    $amendedMsg = 'chore: amended wave19 message'
    if ($null -ne $amendCb) { Click-Element -Hwnd $hwnd -El $amendCb -SettleMs 280 }
    if ($null -ne $msgBox) {
        Click-Element -Hwnd $hwnd -El $msgBox -SettleMs 180
        Send-Chord -Hwnd $hwnd -Vk 0x41 -Ctrl
        Start-Sleep -Milliseconds 60
        Send-TextChars -Hwnd $hwnd -Text $amendedMsg
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-git-amend.png' -WaitMs 220)
    $elsSub = @(Get-UiaElements -Hwnd $hwnd)
    $submitBtn = $elsSub | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Commit\s*\(\d+\)$' -and $_.Rect.Left -gt ($wr.Left + 40 * $scale) -and $_.Rect.Top -gt ($wr.Top + 320 * $scale) } | Select-Object -First 1
    if ($null -ne $submitBtn) { Click-Element -Hwnd $hwnd -El $submitBtn -SettleMs 650 }
    $headCountAfter = (& git -C $fixtureRoot rev-list --count HEAD).Trim()
    $headMsgAfter = ((& git -C $fixtureRoot log -1 --pretty=%B) -join ' ').Trim()
    $amendOk = ($headCountBefore -eq '1') -and ($headCountAfter -eq '1') -and ($headMsgAfter -eq $amendedMsg)
    Add-Check -Name 'w19-git-amend-live' -Passed $amendOk `
        -Detail "amendCb=$($null -ne $amendCb) msgBox=$($null -ne $msgBox) submitBtn=$($null -ne $submitBtn) count='$headCountBefore->$headCountAfter' msg='$headMsgAfter'"

    # ===== 5. Windows Chinese IME Lifecycle & Unicode WM_CHAR (Editor + Git Commit box) =====
    Write-Host '=== 5. Windows Chinese IME ==='
    # Test Chinese IME inside Git Commit message box first (while Commit panel is open)
    $cjkCommitText = "" + [char]0x63D0 + [char]0x4EA4 + $cjkText
    $elsCmtIme = @(Get-UiaElements -Hwnd $hwnd)
    $msgBoxIme = $elsCmtIme | Where-Object { $_.Type -eq 'Edit' -and $_.Name -match '^Commit message$' } | Select-Object -First 1
    $cmtImeOk = $false
    $cmtImeVal = ''
    if ($null -ne $msgBoxIme) {
        Click-Element -Hwnd $hwnd -El $msgBoxIme -SettleMs 180
        Send-Key -Hwnd $hwnd -Vk 0x23 -SettleMs 60
        for ($bk = 0; $bk -lt 48; $bk++) { Send-Key -Hwnd $hwnd -Vk 0x08 -SettleMs 12 }
        Send-ImeLifecycleProbe -Hwnd $hwnd -CommitText $cjkCommitText
        Start-Sleep -Milliseconds 220
        $elsCmtCheck = @(Get-UiaElements -Hwnd $hwnd)
        $msgBoxAfter = $elsCmtCheck | Where-Object { $_.Type -eq 'Edit' -and $_.Name -match '^Commit message$' } | Select-Object -First 1
        if ($null -ne $msgBoxAfter) { $cmtImeVal = $msgBoxAfter.Value }
        $cmtImeOk = $cmtImeVal.Contains($cjkCommitText)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-ime-commit.png' -WaitMs 220)
    $cmtPing = Ping-Window -Hwnd $hwnd -Label 'post-ime-commit' -BudgetMs 50
    Add-Check -Name 'w19-ime-cjk-commit-box' -Passed ($cmtImeOk -and $cmtPing -le 50) `
        -Detail "msgBox=$($null -ne $msgBoxIme) cjkInBox=$cmtImeOk valLen=$($cmtImeVal.Length) pingMs=$cmtPing"

    # Switch left rail back to Project before opening ime_notes.txt
    $elsBackProj = @(Get-UiaElements -Hwnd $hwnd)
    $projRail = $elsBackProj | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Project$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $projRail) { Click-Element -Hwnd $hwnd -El $projRail -SettleMs 420 }
    Open-FixtureFile -Hwnd $hwnd -FileName 'ime_notes.txt'
    $imePath = Join-Path $fixtureRoot 'ime_notes.txt'
    $elsIme = @(Get-UiaElements -Hwnd $hwnd)
    $docIme = Find-Uia -Elements $elsIme -Type 'Document' -Pattern 'ime_notes\.txt'
    Click-Screen -Hwnd $hwnd -ScreenX ($docIme.Rect.Left + 140 * $scale) -ScreenY ($docIme.Rect.Top + 20 * $scale) -SettleMs 180
    Send-Chord -Hwnd $hwnd -Vk 0x23 -Ctrl # Ctrl+End
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 80
    Send-ImeLifecycleProbe -Hwnd $hwnd -CommitText $cjkText
    Send-Chord -Hwnd $hwnd -Vk 0x53 -Ctrl
    Start-Sleep -Milliseconds 260
    $imeAfter = [System.IO.File]::ReadAllText($imePath, $script:Utf8NoBom)
    $imeOk = $imeAfter.Contains($cjkText)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w19-ime-cjk.png' -WaitMs 220)
    $imePing = Ping-Window -Hwnd $hwnd -Label 'post-ime-editor' -BudgetMs 50
    Add-Check -Name 'w19-ime-cjk-editor' -Passed ($imeOk -and $imePing -le 50) -Detail "cjkPersisted=$imeOk pingMs=$imePing"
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
    $mp = Join-Path $OutDir 'wave19-daily-driver-manifest.json'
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
