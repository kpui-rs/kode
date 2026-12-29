# @author kongweiguang
# Extended real-GUI E2E verification suite for DD-17 (daily-driver workflows).
# Runs 3 strictly sequential isolated kode.exe sessions (never concurrent):
#   Session 1: Real kpui workspace (Settings all 8 pages, dropdown flush check,
#              Keymap filter/Record, Explorer F2 inline rename + Esc, Markdown
#              Split top/TOC/jump/scroll-sync/header-clip/post-wheel click).
#   Session 2: Temp sandbox (dual-file split, Tab indent, dirty-buffer search,
#              Markdown task checkbox toggle, 50 MB async open < 50 ms, terminal).
#   Session 3: Settings uiFontSize=16, uiScale=1.25, and rust-analyzer LSP smoke.
#
# Uses window-scoped Win32 PostMessage, screen-coord WM_MOUSEWHEEL, UIA checks,
# WM_NULL latency pings, and PrintWindow(PW_RENDERFULLCONTENT). Never steals
# foreground focus and always terminates only the PID tree it spawned.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$Workspace = 'c:\kong\personal-projects\kpui',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$WindowTimeoutMs = 15000,
    [int]$PingBudgetMs = 50,
    [switch]$SkipSandbox,
    [switch]$SkipScaleAndLsp
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:NativePath = Join-Path $PSScriptRoot 'KodeVisualNative.cs'
$script:LogicalWidth = 1280
$script:LogicalHeight = 820
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

if ([string]::IsNullOrWhiteSpace($Exe)) {
    $Exe = Join-Path $script:RepoRoot 'target\release\kode.exe'
}
if (-not (Test-Path -LiteralPath $Exe)) { throw "kode executable not found: $Exe" }
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $Workspace)) { throw "workspace directory not found: $Workspace" }
$resolvedWorkspace = (Resolve-Path -LiteralPath $Workspace).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-dd17-e2e-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('Dd17Native' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class Dd17Native {
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageTimeoutW(
        IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam,
        uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")]
    public static extern uint MapVirtualKeyW(uint uCode, uint uMapType);
    [DllImport("user32.dll")]
    public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
    public static IntPtr MakeWParam(int lo, int hi) {
        return (IntPtr)((hi << 16) | (lo & 0xFFFF));
    }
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

$script:Failures = New-Object System.Collections.Generic.List[string]
$script:Notes = New-Object System.Collections.Generic.List[string]

function Add-Check {
    param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][bool]$Passed, [Parameter(Mandatory)][string]$Detail)
    $status = if ($Passed) { 'PASS' } else { 'FAIL' }
    Write-Host "[CHECK] $status $Name :: $Detail"
    if (-not $Passed) { $script:Failures.Add("$Name :: $Detail") }
}

function Add-Note {
    param([Parameter(Mandatory)][string]$Text)
    Write-Host "[NOTE] $Text"
    $script:Notes.Add($Text)
}

function Ping-Window {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Label, [int]$BudgetMs = 2000)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $res = [IntPtr]::Zero
    $ok = [Dd17Native]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = $sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    Write-Host "[PING] $Label ok=$alive latency=${ms}ms budget=${BudgetMs}ms"
    if (-not $alive) { throw "WINDOW_HUNG at $Label (WM_NULL timed out after ${ms}ms)" }
    return $ms
}

function Get-WindowBitmap {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $rect = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $w = [Math]::Max(1, $rect.Right - $rect.Left)
    $h = [Math]::Max(1, $rect.Bottom - $rect.Top)
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $gfx.GetHdc()
    try {
        if (-not [KodeVisual.Native]::PrintWindow($Hwnd, $hdc, 2)) {
            throw "PrintWindow(PW_RENDERFULLCONTENT) failed for HWND $Hwnd"
        }
    } finally {
        $gfx.ReleaseHdc($hdc)
        $gfx.Dispose()
    }
    return $bmp
}

function Get-BitmapRawBgra {
    param([Parameter(Mandatory)][System.Drawing.Bitmap]$Bitmap)
    $rect = New-Object System.Drawing.Rectangle(0, 0, $Bitmap.Width, $Bitmap.Height)
    $data = $Bitmap.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    try {
        $bytes = New-Object byte[] ($data.Stride * $Bitmap.Height)
        [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
        return [pscustomobject]@{ Bytes = $bytes; Stride = $data.Stride; Width = $Bitmap.Width; Height = $Bitmap.Height }
    } finally {
        $Bitmap.UnlockBits($data)
    }
}

function Save-Shot {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName)
    Start-Sleep -Milliseconds 220
    $bmp = Get-WindowBitmap -Hwnd $Hwnd
    try {
        $raw = Get-BitmapRawBgra -Bitmap $bmp
        $stats = [KodeVisual.Native]::GetPixelStats($raw.Bytes, $raw.Width, $raw.Height, $raw.Stride, 8)
        $path = Join-Path $OutDir $FileName
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $len = (Get-Item -LiteralPath $path).Length
        Write-Host "[SHOT] $FileName $($bmp.Width)x$($bmp.Height) bytes=$len distinct=$($stats.DistinctColors)"
        return [pscustomobject]@{ Path = $path; Width = $bmp.Width; Height = $bmp.Height; Bytes = $len; Raw = $raw }
    } finally {
        $bmp.Dispose()
    }
}

function Get-RegionDiffPercent {
    param(
        [Parameter(Mandatory)]$RawA,
        [Parameter(Mandatory)]$RawB,
        [Parameter(Mandatory)][int]$X0,
        [Parameter(Mandatory)][int]$Y0,
        [Parameter(Mandatory)][int]$X1,
        [Parameter(Mandatory)][int]$Y1
    )
    if ($RawA.Width -ne $RawB.Width -or $RawA.Height -ne $RawB.Height) { return 100.0 }
    $sx = [Math]::Max(0, [Math]::Min($X0, $RawA.Width))
    $ex = [Math]::Max($sx, [Math]::Min($X1, $RawA.Width))
    $sy = [Math]::Max(0, [Math]::Min($Y0, $RawA.Height))
    $ey = [Math]::Max($sy, [Math]::Min($Y1, $RawA.Height))
    $diff = 0; $total = 0
    for ($y = $sy; $y -lt $ey; $y += 2) {
        $row = $y * $RawA.Stride
        for ($x = $sx; $x -lt $ex; $x += 2) {
            $idx = $row + $x * 4
            $db = [Math]::Abs([int]$RawA.Bytes[$idx] - [int]$RawB.Bytes[$idx])
            $dg = [Math]::Abs([int]$RawA.Bytes[$idx + 1] - [int]$RawB.Bytes[$idx + 1])
            $dr = [Math]::Abs([int]$RawA.Bytes[$idx + 2] - [int]$RawB.Bytes[$idx + 2])
            if ($db -gt 4 -or $dg -gt 4 -or $dr -gt 4) { $diff++ }
            $total++
        }
    }
    if ($total -eq 0) { return 0.0 }
    return [Math]::Round((100.0 * $diff / $total), 2)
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
    return ,$list.ToArray()
}

function Get-DocText {
    param([Parameter(Mandatory)]$DocEl, [int]$MaxChars = 2000)
    try {
        $p = $DocEl.Element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
        return $p.DocumentRange.GetText($MaxChars)
    } catch { return $null }
}

function Hover-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][double]$ScreenX, [Parameter(Mandatory)][double]$ScreenY)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y))
    Start-Sleep -Milliseconds 70
}

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][double]$ScreenX, [Parameter(Mandatory)][double]$ScreenY, [switch]$Right)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 50
    if ($Right) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lp)
        Start-Sleep -Milliseconds 50
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]::Zero, $lp)
    } else {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
        Start-Sleep -Milliseconds 50
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    }
    Start-Sleep -Milliseconds 100
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [switch]$Right, [double]$OffsetX = -1)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) {
        throw "UIA element has empty bounds: $($El.Type):$($El.Name)"
    }
    $sx = if ($OffsetX -ge 0) { $r.Left + $OffsetX } else { $r.Left + $r.Width / 2.0 }
    Click-Screen -Hwnd $Hwnd -ScreenX $sx -ScreenY ($r.Top + $r.Height / 2.0) -Right:$Right
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [Dd17Native]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 30
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [Dd17Native]::KeyLParam($Vk, $true))
    Start-Sleep -Milliseconds 120
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [Dd17Native]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [Dd17Native]::KeyLParam(0x10, $false)) }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [Dd17Native]::KeyLParam(0x12, $false)) }
    Start-Sleep -Milliseconds 30
    Send-Key -Hwnd $Hwnd -Vk $Vk
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [Dd17Native]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [Dd17Native]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [Dd17Native]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 120
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
    }
    Start-Sleep -Milliseconds 150
}

function Test-RectsOverlap {
    param([Parameter(Mandatory)]$A, [Parameter(Mandatory)]$B)
    if ($A.IsEmpty -or $B.IsEmpty) { return $false }
    return (([Math]::Min($A.Right, $B.Right) - [Math]::Max($A.Left, $B.Left)) -gt 0 -and
            ([Math]::Min($A.Bottom, $B.Bottom) - [Math]::Max($A.Top, $B.Top)) -gt 0)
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

function Invoke-KodeSession {
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$WsPath,
        [Parameter(Mandatory)][string]$SettingsJson,
        [Parameter(Mandatory)][scriptblock]$Body
    )
    Write-Host "=== SESSION: $Name ==="
    $prof = Join-Path $env:TEMP ("kode-dd17-$Name-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $rec = Join-Path $prof 'recovery'
    New-Item -ItemType Directory -Force -Path $prof, $rec | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $SettingsJson, $script:Utf8NoBom)
    $prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
    $pidVal = 0
    try {
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
        $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $prof, '--renderer', $Renderer, $WsPath))
        $pidVal = $sp.ProcessId
        $hwnd = [IntPtr]::Zero
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        while ($sw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
            if ($null -eq (Get-Process -Id $pidVal -ErrorAction SilentlyContinue)) { throw "kode exited early in session $Name" }
            $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$pidVal)
            if ($hwnd -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 50
        }
        if ($hwnd -eq [IntPtr]::Zero) { throw "main window not found in session $Name" }
        $dpi = [int][KodeVisual.Native]::GetDpiForWindow($hwnd)
        if ($dpi -le 0) { $dpi = 96 }
        $scale = $dpi / 96.0
        [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round($script:LogicalWidth * $scale), [int][Math]::Round($script:LogicalHeight * $scale), 0x0016)
        Start-Sleep -Milliseconds 1800
        $wr = New-Object KodeVisual.Native+RECT
        [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
        Write-Host "[WINDOW] $Name hwnd=$hwnd dpi=$dpi scale=$scale size=$($wr.Right - $wr.Left)x$($wr.Bottom - $wr.Top)"
        [void](Ping-Window -Hwnd $hwnd -Label "$Name-startup" -BudgetMs 500)
        & $Body $hwnd $wr $scale
    } finally {
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
        Stop-OwnProcessTree -ProcessId $pidVal
        Remove-Item -LiteralPath $prof -Recurse -Force -ErrorAction SilentlyContinue
        $left = @(Get-Process -Name 'kode' -ErrorAction SilentlyContinue).Count
        Write-Host "[CLEANUP] $Name KODE_PROCS_LEFT=$left"
    }
}

$baseSettings = @'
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

# ==========================================================================
# SESSION 1: Real kpui repo — Settings (all 8 pages), Keymap, Explorer F2,
#            Markdown Split (TOC, heading jump, scroll sync, header clip).
# ==========================================================================
Invoke-KodeSession -Name 'main-kpui' -WsPath $resolvedWorkspace -SettingsJson $baseSettings -Body {
    param($hwnd, $wr, $scale)
    $maxCtrlW = 480 * $scale
    $maxCtrlH = 80 * $scale

    # Open Settings and inspect UI language dropdown + Font dropdown + all 8 nav pages.
    $els = Get-UiaElements -Hwnd $hwnd
    $settingsBtn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -eq 'Settings' } | Select-Object -First 1
    if ($null -eq $settingsBtn) { throw 'Settings button not found' }
    Click-Element -Hwnd $hwnd -El $settingsBtn
    Start-Sleep -Milliseconds 600
    $els = Get-UiaElements -Hwnd $hwnd
    $beforeDd = Save-Shot -Hwnd $hwnd -FileName '_tmp-settings-appearance.png'
    $langTrigger = $els | Where-Object {
        ($_.Type -eq 'Button' -or $_.Type -eq 'ComboBox') -and
        $_.Name -match 'UI language|English|简体中文|中文' -and
        $_.Rect.Width -gt 20 -and $_.Rect.Width -lt $maxCtrlW -and
        $_.Rect.Height -gt 12 -and $_.Rect.Height -lt $maxCtrlH
    } | Select-Object -First 1
    if ($null -ne $langTrigger) {
        Click-Element -Hwnd $hwnd -El $langTrigger
        Start-Sleep -Milliseconds 420
        $shot4 = Save-Shot -Hwnd $hwnd -FileName '04-settings-appearance-dropdown.png'
        $elsDd = Get-UiaElements -Hwnd $hwnd
        $popupOpts = @($elsDd | Where-Object {
            ($_.Type -in @('ListItem', 'MenuItem', 'Button')) -and
            $_.Name -match 'Chinese|English|简体中文|中文|System' -and
            $_.Rect.Top -gt ($langTrigger.Rect.Bottom - 2) -and
            $_.Rect.Width -lt $maxCtrlW
        })
        if ($popupOpts.Count -gt 0) {
            $topOpt = $popupOpts | Sort-Object { $_.Rect.Top } | Select-Object -First 1
            $gap = [Math]::Round($topOpt.Rect.Top - $langTrigger.Rect.Bottom, 1)
            Add-Check -Name 'settings-lang-dropdown-no-drift' -Passed ([Math]::Abs($gap) -le 12 * $scale) -Detail "gapPx=$gap opt='$($topOpt.Name)'"
        } else {
            $ddDiff = Get-RegionDiffPercent -RawA $beforeDd.Raw -RawB $shot4.Raw -X0 0 -Y0 0 -X1 $shot4.Width -Y1 $shot4.Height
            Add-Check -Name 'settings-lang-dropdown-opened' -Passed ($ddDiff -gt 0.2) -Detail "diffPct=$ddDiff"
        }
        Send-Key -Hwnd $hwnd -Vk 0x1B
        Start-Sleep -Milliseconds 220
    } else {
        Add-Check -Name 'settings-lang-dropdown-no-drift' -Passed $false -Detail 'UI language trigger not found'
    }
    Remove-Item -LiteralPath $beforeDd.Path -Force -ErrorAction SilentlyContinue

    # Sweep all 8 Settings pages (strictly matching ListItem, never outer scrim!).
    $pages = @('Appearance', 'Keymap', 'General', 'Font & Indentation', 'Version Control', 'Language Servers', 'Terminal', 'About')
    $visited = 0
    foreach ($pg in $pages) {
        $els = Get-UiaElements -Hwnd $hwnd
        $nav = $els | Where-Object { $_.Type -eq 'ListItem' -and $_.Name -eq $pg } | Select-Object -First 1
        if ($null -eq $nav) {
            $settingsBtn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -eq 'Settings' } | Select-Object -First 1
            if ($null -ne $settingsBtn) { Click-Element -Hwnd $hwnd -El $settingsBtn; Start-Sleep -Milliseconds 450 }
            $els = Get-UiaElements -Hwnd $hwnd
            $nav = $els | Where-Object { $_.Type -eq 'ListItem' -and $_.Name -eq $pg } | Select-Object -First 1
        }
        if ($null -eq $nav) { Write-Host "[WARN] Settings ListItem '$pg' not found"; continue }
        Click-Element -Hwnd $hwnd -El $nav -OffsetX 40
        Start-Sleep -Milliseconds 320
        $visited++
        if ($pg -eq 'Font & Indentation') {
            $elsPg = Get-UiaElements -Hwnd $hwnd
            $fontDd = $elsPg | Where-Object { ($_.Type -in @('Button', 'ComboBox')) -and $_.Name -match 'Font Family' -and $_.Rect.Width -lt $maxCtrlW } | Select-Object -First 1
            if ($null -ne $fontDd) { Click-Element -Hwnd $hwnd -El $fontDd; Start-Sleep -Milliseconds 350 }
            $null = Save-Shot -Hwnd $hwnd -FileName '05-settings-font.png'
            if ($null -ne $fontDd) { Send-Key -Hwnd $hwnd -Vk 0x1B; Start-Sleep -Milliseconds 200 }
        } elseif ($pg -eq 'Keymap') {
            $elsKm = Get-UiaElements -Hwnd $hwnd
            $recBtns = @($elsKm | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Record|录制' })
            $null = Save-Shot -Hwnd $hwnd -FileName '06-settings-keymap.png'
            Add-Check -Name 'settings-keymap-record-buttons' -Passed ($recBtns.Count -ge 20) -Detail "recordButtons=$($recBtns.Count)"
        }
    }
    Add-Check -Name 'settings-all-8-pages-visited' -Passed ($visited -eq 8) -Detail "visited=$visited/8"

    # Close Settings cleanly.
    for ($i = 0; $i -lt 3; $i++) {
        $els = Get-UiaElements -Hwnd $hwnd
        if ($null -eq ($els | Where-Object { $_.Type -eq 'ListItem' -and $_.Name -eq 'About' } | Select-Object -First 1)) { break }
        Send-Key -Hwnd $hwnd -Vk 0x1B
        Start-Sleep -Milliseconds 220
    }

    # Explorer F2 inline rename + Esc cleanly clears Edit box.
    $els = Get-UiaElements -Hwnd $hwnd
    $docs = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'docs' } | Select-Object -First 1
    if ($null -ne $docs) {
        Click-Element -Hwnd $hwnd -El $docs -OffsetX 55
        Start-Sleep -Milliseconds 250
        Send-Key -Hwnd $hwnd -Vk 0x71 # VK_F2
        Start-Sleep -Milliseconds 380
        $elsRen = Get-UiaElements -Hwnd $hwnd
        $renameEdit = $elsRen | Where-Object { $_.Type -eq 'Edit' -and $_.Rect.Left -lt ($wr.Left + 380 * $scale) } | Select-Object -First 1
        $null = Save-Shot -Hwnd $hwnd -FileName '07-explorer-inline-rename.png'
        Add-Check -Name 'explorer-f2-inline-rename' -Passed ($null -ne $renameEdit) -Detail "editName=$(if($renameEdit){$renameEdit.Name}else{'NONE'})"
        Send-Key -Hwnd $hwnd -Vk 0x1B
        Start-Sleep -Milliseconds 260
        $elsAfterEsc = Get-UiaElements -Hwnd $hwnd
        $stuckEdit = $elsAfterEsc | Where-Object { $_.Type -eq 'Edit' -and $_.Rect.Left -lt ($wr.Left + 380 * $scale) } | Select-Object -First 1
        Add-Check -Name 'explorer-f2-esc-clears' -Passed ($null -eq $stuckEdit) -Detail ("stuckEdit=" + ($null -ne $stuckEdit))
    } else {
        Add-Check -Name 'explorer-f2-inline-rename' -Passed $false -Detail 'docs row missing'
    }

    # Open docs/00-IMPLEMENTATION-PLAN.md in Markdown Split mode.
    $els = Get-UiaElements -Hwnd $hwnd
    $md = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq '00-IMPLEMENTATION-PLAN.md' } | Select-Object -First 1
    if ($null -eq $md -and $null -ne $docs) {
        Click-Element -Hwnd $hwnd -El $docs -OffsetX 55
        Start-Sleep -Milliseconds 600
        $els = Get-UiaElements -Hwnd $hwnd
        $md = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq '00-IMPLEMENTATION-PLAN.md' } | Select-Object -First 1
    }
    if ($null -eq $md) { throw '00-IMPLEMENTATION-PLAN.md not found in Explorer' }
    Click-Element -Hwnd $hwnd -El $md -OffsetX 65
    Start-Sleep -Milliseconds 900
    $els = Get-UiaElements -Hwnd $hwnd
    $backBtn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Back to Source' } | Select-Object -First 1
    $docEl = $els | Where-Object { $_.Type -eq 'Document' } | Select-Object -First 1
    $tocBtnTop = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^(TOC|Table of Contents)$' } | Select-Object -First 1
    $hdrAnchor = if ($null -ne $backBtn) { $backBtn } else { $tocBtnTop }
    $shot1 = Save-Shot -Hwnd $hwnd -FileName '01-md-split-top.png'
    Add-Check -Name 'md-split-opened' -Passed ($null -ne $hdrAnchor -and $null -ne $docEl) -Detail "hdrAnchor=$(if($hdrAnchor){$hdrAnchor.Name}else{'NONE'}) doc=$($null -ne $docEl)"
    if ($null -ne $hdrAnchor -and $null -ne $docEl) {
        $scrollStrip = [System.Windows.Rect]::new([Math]::Max(0, $docEl.Rect.Right - 14 * $scale), $docEl.Rect.Top, 14 * $scale, $docEl.Rect.Height)
        Add-Check -Name 'md-header-btn-no-scrollbar-overlap' -Passed (-not (Test-RectsOverlap -A $hdrAnchor.Rect -B $scrollStrip)) -Detail "gapPx=$([Math]::Round($hdrAnchor.Rect.Left - $docEl.Rect.Right, 1))"
    }

    $midX = [int][Math]::Round($shot1.Width * 0.62)
    $topY = [int][Math]::Round($shot1.Height * 0.16)
    $botY = [int][Math]::Round($shot1.Height * 0.90)

    # TOC open + heading jump + close.
    $tocBtn = $tocBtnTop
    if ($null -ne $tocBtn) {
        Click-Element -Hwnd $hwnd -El $tocBtn
        Start-Sleep -Milliseconds 420
        $shot3 = Save-Shot -Hwnd $hwnd -FileName '03-md-toc-open.png'
        $tocDiff = Get-RegionDiffPercent -RawA $shot1.Raw -RawB $shot3.Raw -X0 $midX -Y0 $topY -X1 $shot1.Width -Y1 $botY
        Add-Check -Name 'md-toc-toggled' -Passed ($tocDiff -gt 2.0) -Detail "tocDiffPct=$tocDiff"
        # Click 3rd TOC heading inside the drawer to jump, then close TOC.
        $elsToc = Get-UiaElements -Hwnd $hwnd
        $tocItems = @($elsToc | Where-Object { $_.Type -eq 'Button' -and $_.Rect.Top -gt ($tocBtn.Rect.Bottom + 30 * $scale) -and $_.Rect.Left -gt ($wr.Left + $midX) -and $_.Name -notmatch '^(TOC|Pin|Back to Source)$' } | Sort-Object { $_.Rect.Top })
        if ($tocItems.Count -ge 2) {
            Click-Element -Hwnd $hwnd -El $tocItems[1]
            Start-Sleep -Milliseconds 450
            $shotJump = Save-Shot -Hwnd $hwnd -FileName '_tmp-md-toc-jump.png'
            $jumpDiff = Get-RegionDiffPercent -RawA $shot1.Raw -RawB $shotJump.Raw -X0 ([int]($shot1.Width * 0.29)) -Y0 $topY -X1 $midX -Y1 $botY
            Add-Check -Name 'md-toc-heading-jump' -Passed ($jumpDiff -gt 1.0) -Detail "target='$($tocItems[1].Name)' sourceDiffPct=$jumpDiff"
            Remove-Item -LiteralPath $shotJump.Path -Force -ErrorAction SilentlyContinue
        }
        # Scroll back to top and close TOC.
        Click-Element -Hwnd $hwnd -El $tocBtn
        Start-Sleep -Milliseconds 300
        if ($null -ne $docEl) {
            $wx = [int][Math]::Round($docEl.Rect.Left + $docEl.Rect.Width * 0.45)
            $wy = [int][Math]::Round($docEl.Rect.Top + $docEl.Rect.Height * 0.5)
            Click-Screen -Hwnd $hwnd -ScreenX $wx -ScreenY $wy
            Hover-Screen -Hwnd $hwnd -ScreenX $wx -ScreenY $wy
            $lp = [KodeVisual.Native]::MakeLParam($wx, $wy)
            $wpUp = [Dd17Native]::MakeWParam(0, 120)
            for ($n = 0; $n -lt 20; $n++) { [void][KodeVisual.Native]::PostMessage($hwnd, 0x020A, $wpUp, $lp); Start-Sleep -Milliseconds 20 }
            Start-Sleep -Milliseconds 450
        }
    } else {
        Add-Check -Name 'md-toc-toggled' -Passed $false -Detail 'TOC button missing'
    }

    # Scroll Source down 12 notches and verify BOTH panes scroll + zero header bleed (#165).
    $beforeScroll = Save-Shot -Hwnd $hwnd -FileName '_tmp-md-before-scroll.png'
    $wx = [int][Math]::Round($docEl.Rect.Left + $docEl.Rect.Width * 0.45)
    $wy = [int][Math]::Round($docEl.Rect.Top + $docEl.Rect.Height * 0.5)
    Click-Screen -Hwnd $hwnd -ScreenX $wx -ScreenY $wy
    Hover-Screen -Hwnd $hwnd -ScreenX $wx -ScreenY $wy
    $lp = [KodeVisual.Native]::MakeLParam($wx, $wy)
    $wpDown = [Dd17Native]::MakeWParam(0, -120)
    for ($n = 0; $n -lt 12; $n++) { [void][KodeVisual.Native]::PostMessage($hwnd, 0x020A, $wpDown, $lp); Start-Sleep -Milliseconds 45 }
    Start-Sleep -Milliseconds 650
    $scrollPing = Ping-Window -Hwnd $hwnd -Label 'md-split-scrolled' -BudgetMs $PingBudgetMs
    $shot2 = Save-Shot -Hwnd $hwnd -FileName '02-md-split-scrolled.png'
    $leftDiff = Get-RegionDiffPercent -RawA $beforeScroll.Raw -RawB $shot2.Raw -X0 ([int]($shot1.Width * 0.29)) -Y0 $topY -X1 $midX -Y1 $botY
    $rightDiff = Get-RegionDiffPercent -RawA $beforeScroll.Raw -RawB $shot2.Raw -X0 $midX -Y0 $topY -X1 ([int]($shot1.Width * 0.98)) -Y1 $botY
    # Measure header bleed directly inside the "Markdown Preview | TOC" bar.
    $hdrY0 = [int][Math]::Round(($hdrAnchor.Rect.Top - $wr.Top) + 2)
    $hdrY1 = [int][Math]::Round(($hdrAnchor.Rect.Bottom - $wr.Top) - 2)
    $hdrX0 = [int][Math]::Round(($docEl.Rect.Right - $wr.Left) + 4)
    $hdrX1 = [int][Math]::Round(($hdrAnchor.Rect.Left - $wr.Left) - 8)
    $headerBleed = Get-RegionDiffPercent -RawA $shot1.Raw -RawB $shot2.Raw -X0 $hdrX0 -Y0 $hdrY0 -X1 $hdrX1 -Y1 $hdrY1
    Remove-Item -LiteralPath $beforeScroll.Path -Force -ErrorAction SilentlyContinue
    Add-Check -Name 'md-scroll-sync-source-changed' -Passed ($leftDiff -gt 5.0) -Detail "leftDiffPct=$leftDiff"
    Add-Check -Name 'md-scroll-sync-preview-scrolled' -Passed ($rightDiff -gt 5.0) -Detail "rightDiffPct=$rightDiff"
    Add-Check -Name 'md-scroll-no-header-bleed' -Passed ($headerBleed -le 1.0) -Detail "headerBleedPct=$headerBleed"
    Add-Check -Name 'md-scroll-ping-budget' -Passed ($scrollPing -le $PingBudgetMs) -Detail "pingMs=$scrollPing budgetMs=$PingBudgetMs"

    # Post-scroll responsiveness check.
    $els = Get-UiaElements -Hwnd $hwnd
    $settingsBtn2 = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -eq 'Settings' } | Select-Object -First 1
    Click-Element -Hwnd $hwnd -El $settingsBtn2
    Start-Sleep -Milliseconds 500
    $shotPost = Save-Shot -Hwnd $hwnd -FileName '_tmp-post-scroll-settings.png'
    $postDiff = Get-RegionDiffPercent -RawA $shot2.Raw -RawB $shotPost.Raw -X0 0 -Y0 0 -X1 $shot2.Width -Y1 $shot2.Height
    Remove-Item -LiteralPath $shotPost.Path -Force -ErrorAction SilentlyContinue
    Add-Check -Name 'post-scroll-click-responsive' -Passed ($postDiff -gt 20.0) -Detail "postDiffPct=$postDiff"
}

# ==========================================================================
# SESSION 2: Temp sandbox — dual-file split, Tab indent, dirty search,
#            Markdown checkbox toggle, 50 MB open < 50 ms, Terminal.
# ==========================================================================
if (-not $SkipSandbox) {
    $sb = Join-Path $env:TEMP ('kode-dd17-sb-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $sb | Out-Null
    try {
        [System.IO.File]::WriteAllText((Join-Path $sb 'alpha.rs'), "fn alpha() {`n    let a = 1;`n}`n", $script:Utf8NoBom)
        [System.IO.File]::WriteAllText((Join-Path $sb 'beta.rs'), "fn beta() {`n    let b = 2;`n}`n", $script:Utf8NoBom)
        [System.IO.File]::WriteAllText((Join-Path $sb 'todo.md'), "# Tasks`n`n- [ ] Ship DD-17`n- [x] Verify wheel`n`n1. First item`n2. Second item`n3. Third item`n", $script:Utf8NoBom)
        $bigFile = Join-Path $sb 'large_50mb.txt'
        $chunk = ("0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ line content padding 1234567890`n") * 1024
        $fs = [System.IO.File]::Create($bigFile)
        $cb = [System.Text.Encoding]::ASCII.GetBytes($chunk)
        for ($c = 0; $c -lt 525; $c++) { $fs.Write($cb, 0, $cb.Length) }
        $fs.Close()

        Invoke-KodeSession -Name 'sandbox' -WsPath $sb -SettingsJson $baseSettings -Body {
            param($hwnd, $wr, $scale)
            # Open alpha.rs and verify Tab indent on line 1.
            $els = Get-UiaElements -Hwnd $hwnd
            $alpha = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'alpha.rs' } | Select-Object -First 1
            if ($null -ne $alpha) {
                Click-Element -Hwnd $hwnd -El $alpha -OffsetX 45
                Start-Sleep -Milliseconds 450
                $els = Get-UiaElements -Hwnd $hwnd
                $docA = $els | Where-Object { $_.Type -eq 'Document' -and $_.Name -eq 'alpha.rs' } | Select-Object -First 1
                if ($null -ne $docA) {
                    Click-Screen -Hwnd $hwnd -ScreenX ($docA.Rect.Left + 80) -ScreenY ($docA.Rect.Top + 16)
                    Send-Key -Hwnd $hwnd -Vk 0x24 # Home
                    Send-Key -Hwnd $hwnd -Vk 0x09 # Tab
                    Start-Sleep -Milliseconds 250
                    $elsAfterTab = Get-UiaElements -Hwnd $hwnd
                    $docAfter = $elsAfterTab | Where-Object { $_.Type -eq 'Document' -and $_.Name -eq 'alpha.rs' } | Select-Object -First 1
                    $txt = if ($docAfter) { Get-DocText -DocEl $docAfter -MaxChars 120 } else { '' }
                    Add-Check -Name 'editor-tab-indent' -Passed ($null -ne $txt -and $txt.StartsWith('    fn alpha')) -Detail "line1='$($txt -replace "\r|\n", "\\n" | Select-Object -First 1)'"
                    Send-TextChars -Hwnd $hwnd -Text 'DIRTY_NEEDLE_DD17 '
                }
            }

            # Split editor and open beta.rs in the focused right pane: strict distinct-content assertion.
            $els = Get-UiaElements -Hwnd $hwnd
            $splitBtn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Split' } | Select-Object -First 1
            if ($null -ne $splitBtn) {
                Click-Element -Hwnd $hwnd -El $splitBtn
                Start-Sleep -Milliseconds 400
                # Click right half of the editor area to focus the right split pane.
                Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($wr.Right - $wr.Left) * 0.78) -ScreenY ($wr.Top + 180)
                Start-Sleep -Milliseconds 250
                $els = Get-UiaElements -Hwnd $hwnd
                $beta = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'beta.rs' } | Select-Object -First 1
                if ($null -ne $beta) { Click-Element -Hwnd $hwnd -El $beta -OffsetX 45; Start-Sleep -Milliseconds 500 }
                $elsSplit = Get-UiaElements -Hwnd $hwnd
                $docsSplit = @($elsSplit | Where-Object { $_.Type -eq 'Document' } | Sort-Object { $_.Rect.Left })
                $tabsSplit = @($elsSplit | Where-Object { $_.Type -eq 'TabItem' } | ForEach-Object { $_.Name })
                $leftTxt = if ($docsSplit.Count -ge 1) { Get-DocText -DocEl $docsSplit[0] -MaxChars 200 } else { '' }
                $rightTxt = if ($docsSplit.Count -ge 2) { Get-DocText -DocEl $docsSplit[1] -MaxChars 200 } else { '' }
                $splitTabsOk = ($tabsSplit -contains 'alpha.rs') -and ($tabsSplit -contains 'beta.rs')
                $betaStatus = $null -ne ($elsSplit | Where-Object { $_.Name -eq 'beta.rs' -and $_.Rect.Top -gt ($wr.Bottom - 40) } | Select-Object -First 1)
                $null = Save-Shot -Hwnd $hwnd -FileName '09-dual-split.png'
                if ($docsSplit.Count -ge 2) {
                    $splitDistinct = ($leftTxt -match 'fn alpha') -and ($rightTxt -match 'fn beta') -and ($rightTxt -notmatch 'DIRTY_NEEDLE_DD17')
                    Add-Check -Name 'dual-split-distinct-panes' -Passed $splitDistinct -Detail "docs=$($docsSplit.Count) tabs=[$($tabsSplit -join ',')] leftHasAlpha=$($leftTxt -match 'fn alpha') rightHasBeta=$($rightTxt -match 'fn beta')"
                } else {
                    Add-Check -Name 'dual-split-distinct-panes' -Passed ($splitTabsOk -and $betaStatus) -Detail "docs=$($docsSplit.Count) tabs=[$($tabsSplit -join ',')] betaStatus=$betaStatus (verify pixels in 09-dual-split.png)"
                }
                if ($docsSplit.Count -ge 2) {
                    Click-Screen -Hwnd $hwnd -ScreenX ($docsSplit[1].Rect.Left + 60) -ScreenY ($docsSplit[1].Rect.Top + 16)
                    Send-Key -Hwnd $hwnd -Vk 0x24 # Home
                    Send-TextChars -Hwnd $hwnd -Text 'RIGHT_ONLY_EDIT '
                    Start-Sleep -Milliseconds 250
                    $elsAfterR = Get-UiaElements -Hwnd $hwnd
                    $docsAfterR = @($elsAfterR | Where-Object { $_.Type -eq 'Document' } | Sort-Object { $_.Rect.Left })
                    $lAfter = if ($docsAfterR.Count -ge 1) { Get-DocText -DocEl $docsAfterR[0] -MaxChars 200 } else { '' }
                    $rAfter = if ($docsAfterR.Count -ge 2) { Get-DocText -DocEl $docsAfterR[1] -MaxChars 200 } else { '' }
                    Add-Check -Name 'dual-split-no-cross-pane-edit' -Passed (($lAfter -notmatch 'RIGHT_ONLY_EDIT') -and ($rAfter -match 'RIGHT_ONLY_EDIT')) -Detail "leftLeaked=$($lAfter -match 'RIGHT_ONLY_EDIT') rightUpdated=$($rAfter -match 'RIGHT_ONLY_EDIT')"
                }
            } else {
                Add-Check -Name 'dual-split-distinct-panes' -Passed $false -Detail 'Split button not found'
            }

            # Close split (if active) before opening todo.md so Markdown preview check runs cleanly.
            $els = Get-UiaElements -Hwnd $hwnd
            $unsplitBtn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Close Split|Unsplit|Single' } | Select-Object -First 1
            if ($null -ne $unsplitBtn) { Click-Element -Hwnd $hwnd -El $unsplitBtn; Start-Sleep -Milliseconds 350 }

            # Dirty-buffer global search (Ctrl+Shift+F) for unsaved DIRTY_NEEDLE_DD17.
            Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl -Shift
            Start-Sleep -Milliseconds 400
            Send-TextChars -Hwnd $hwnd -Text 'DIRTY_NEEDLE_DD17'
            Start-Sleep -Milliseconds 600
            $null = Save-Shot -Hwnd $hwnd -FileName '09b-search-dirty.png'
            Send-Key -Hwnd $hwnd -Vk 0x1B
            Start-Sleep -Milliseconds 250
            Send-Key -Hwnd $hwnd -Vk 0x1B
            Start-Sleep -Milliseconds 250
            # Restore Project rail so Explorer rows (todo.md, large_50mb.txt) are clickable.
            $elsRail = Get-UiaElements -Hwnd $hwnd
            $projBtn = $elsRail | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^(Project|Explorer)$' } | Select-Object -First 1
            if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn; Start-Sleep -Milliseconds 350 }
            Add-Note 'Captured 09b-search-dirty.png for dirty-buffer Ctrl+Shift+F inspection.'

            # Markdown task checkbox + ordered list check (strict source [ ] -> [x] verification).
            $els = Get-UiaElements -Hwnd $hwnd
            $todo = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'todo.md' } | Select-Object -First 1
            if ($null -ne $todo) {
                Click-Element -Hwnd $hwnd -El $todo -OffsetX 45
                Start-Sleep -Milliseconds 650
                $elsMd = Get-UiaElements -Hwnd $hwnd
                $todoDoc = $elsMd | Where-Object { $_.Type -eq 'Document' -and $_.Name -eq 'todo.md' } | Select-Object -First 1
                $cbEl = $elsMd | Where-Object { $_.Type -eq 'CheckBox' } | Select-Object -First 1
                if ($null -ne $todoDoc -and $null -ne $cbEl) {
                    $beforeTxt = Get-DocText -DocEl $todoDoc -MaxChars 400
                    Click-Element -Hwnd $hwnd -El $cbEl
                    Start-Sleep -Milliseconds 400
                    $elsAfterCb = Get-UiaElements -Hwnd $hwnd
                    $todoDocAfter = $elsAfterCb | Where-Object { $_.Type -eq 'Document' -and $_.Name -eq 'todo.md' } | Select-Object -First 1
                    $afterTxt = if ($todoDocAfter) { Get-DocText -DocEl $todoDocAfter -MaxChars 400 } else { '' }
                    $null = Save-Shot -Hwnd $hwnd -FileName '10-md-checkbox-split.png'
                    $flipped = ($beforeTxt -match '\[ \] Ship DD-17') -and ($afterTxt -match '\[x\] Ship DD-17')
                    Add-Check -Name 'md-checkbox-flips-source' -Passed $flipped -Detail "beforeUnchecked=$($beforeTxt -match '\[ \] Ship DD-17') afterChecked=$($afterTxt -match '\[x\] Ship DD-17')"
                } else {
                    $null = Save-Shot -Hwnd $hwnd -FileName '10-md-checkbox-split.png'
                    Add-Check -Name 'md-checkbox-flips-source' -Passed $false -Detail "todoDoc=$($null -ne $todoDoc) cbEl=$($null -ne $cbEl)"
                }
            }

            # 50 MB large-file async open UI block time (< 50 ms gate).
            $els = Get-UiaElements -Hwnd $hwnd
            $bigRow = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'large_50mb.txt' } | Select-Object -First 1
            if ($null -ne $bigRow) {
                Click-Element -Hwnd $hwnd -El $bigRow -OffsetX 45
                $maxPing = 0
                for ($k = 0; $k -lt 20; $k++) {
                    $ms = Ping-Window -Hwnd $hwnd -Label "big50-$k" -BudgetMs $PingBudgetMs
                    if ($ms -gt $maxPing) { $maxPing = $ms }
                    Start-Sleep -Milliseconds 50
                }
                Add-Check -Name 'large-50mb-open-nonblocking' -Passed ($maxPing -lt $PingBudgetMs) -Detail "maxPingMs=$maxPing budgetMs=$PingBudgetMs"
            } else {
                Add-Check -Name 'large-50mb-open-nonblocking' -Passed $false -Detail 'large_50mb.txt row not found'
            }

            # Terminal panel check.
            $els = Get-UiaElements -Hwnd $hwnd
            $termBtn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Terminal$' } | Select-Object -First 1
            if ($null -ne $termBtn) {
                Click-Element -Hwnd $hwnd -El $termBtn
                Start-Sleep -Milliseconds 600
                [void](Ping-Window -Hwnd $hwnd -Label 'terminal-open' -BudgetMs 200)
                $null = Save-Shot -Hwnd $hwnd -FileName '11-terminal-panel.png'
            }
        }
    } finally {
        Remove-Item -LiteralPath $sb -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# ==========================================================================
# SESSION 3: uiFontSize=16, uiScale=1.25, and optional rust-analyzer smoke.
# ==========================================================================
if (-not $SkipScaleAndLsp) {
    $s16 = $baseSettings -replace '"editor\.fontSize": 14,', '"workbench.uiFontSize": 16, "editor.fontSize": 14,'
    Invoke-KodeSession -Name 'ui-16px' -WsPath $resolvedWorkspace -SettingsJson $s16 -Body {
        param($hwnd, $wr, $scale)
        $els = Get-UiaElements -Hwnd $hwnd
        $btn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -eq 'Settings' } | Select-Object -First 1
        if ($btn) { Click-Element -Hwnd $hwnd -El $btn; Start-Sleep -Milliseconds 550 }
        $null = Save-Shot -Hwnd $hwnd -FileName '08-ui-font-16px.png'
    }

    $s125 = $baseSettings -replace '"editor\.fontSize": 14,', '"workbench.uiScale": 1.25, "editor.fontSize": 14,'
    Invoke-KodeSession -Name 'ui-zoom-125' -WsPath $resolvedWorkspace -SettingsJson $s125 -Body {
        param($hwnd, $wr, $scale)
        $els = Get-UiaElements -Hwnd $hwnd
        $btn = $els | Where-Object { $_.Type -eq 'Button' -and $_.Name -eq 'Settings' } | Select-Object -First 1
        if ($btn) { Click-Element -Hwnd $hwnd -El $btn; Start-Sleep -Milliseconds 550 }
        $elsS = Get-UiaElements -Hwnd $hwnd
        $shot125 = Save-Shot -Hwnd $hwnd -FileName '12-ui-zoom-125.png'
        $zoomOkBtn = $elsS | Where-Object { $_.Type -eq 'Button' -and $_.Name -eq 'OK' } | Select-Object -First 1
        $okInside = ($null -ne $zoomOkBtn) -and ($zoomOkBtn.Rect.Right -le $wr.Right) -and ($zoomOkBtn.Rect.Bottom -le $wr.Bottom)
        $zoomText = ($elsS | Where-Object { $_.Name -match '125%' } | Select-Object -First 1)
        $baseShot = Join-Path $OutDir '_tmp-settings-appearance.png'
        $sizeDiff = if (Test-Path -LiteralPath $baseShot) { ($shot125.Bytes -ne (Get-Item -LiteralPath $baseShot).Length) } else { $true }
        Add-Check -Name 'settings-ui-zoom-125-fits-viewport' -Passed ($okInside -and (($null -ne $zoomText) -or $sizeDiff)) -Detail "okInside=$okInside okRect=$(if($zoomOkBtn){$zoomOkBtn.Rect}else{'NONE'}) winRight=$($wr.Right) winBottom=$($wr.Bottom) uiChanged=$sizeDiff"
    }

    $ra = Get-Command rust-analyzer -ErrorAction SilentlyContinue
    if ($null -ne $ra) {
        $lspWs = Join-Path $env:TEMP ('kode-dd17-lsp-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
        New-Item -ItemType Directory -Force -Path (Join-Path $lspWs 'src') | Out-Null
        try {
            [System.IO.File]::WriteAllText((Join-Path $lspWs 'Cargo.toml'), "[package]`nname = ""dd17_lsp""`nversion = ""0.1.0""`nedition = ""2021""`n", $script:Utf8NoBom)
            [System.IO.File]::WriteAllText((Join-Path $lspWs 'src\main.rs'), "fn main() { let _x: i32 = ""bad""; }`n", $script:Utf8NoBom)
            $sLsp = $baseSettings -replace '"lsp\.enabled": false,', '"lsp.enabled": true,'
            Invoke-KodeSession -Name 'lsp-rust' -WsPath $lspWs -SettingsJson $sLsp -Body {
                param($hwnd, $wr, $scale)
                $els = Get-UiaElements -Hwnd $hwnd
                $srcDir = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'src' } | Select-Object -First 1
                if ($srcDir) { Click-Element -Hwnd $hwnd -El $srcDir -OffsetX 40; Start-Sleep -Milliseconds 450 }
                $els = Get-UiaElements -Hwnd $hwnd
                $mainRs = $els | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -eq 'main.rs' } | Select-Object -First 1
                if ($mainRs) { Click-Element -Hwnd $hwnd -El $mainRs -OffsetX 40 }
                Start-Sleep -Milliseconds 5000
                [void](Ping-Window -Hwnd $hwnd -Label 'lsp-after-5s' -BudgetMs 200)
                $null = Save-Shot -Hwnd $hwnd -FileName '13-lsp-smoke.png'
                Add-Note "Captured 13-lsp-smoke.png with rust-analyzer ($($ra.Source))."
            }
        } finally {
            Remove-Item -LiteralPath $lspWs -Recurse -Force -ErrorAction SilentlyContinue
        }
    } else {
        Add-Note 'rust-analyzer not found in PATH; skipped LSP smoke.'
    }
}

Write-Host "[SUMMARY] failures=$($script:Failures.Count) notes=$($script:Notes.Count)"
foreach ($n in $script:Notes) { Write-Host "[NOTE_ITEM] $n" }
foreach ($f in $script:Failures) { Write-Host "[FAIL_ITEM] $f" }
$leftFinal = @(Get-Process -Name 'kode' -ErrorAction SilentlyContinue).Count
Write-Host "KODE_PROCS_LEFT=$leftFinal"
if ($script:Failures.Count -gt 0 -or $leftFinal -ne 0) { exit 1 }
Write-Host 'DAILY_DRIVER_E2E_OK'
exit 0
