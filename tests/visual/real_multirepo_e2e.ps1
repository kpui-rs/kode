# @author kongweiguang
# Real-workspace multi-repo stress & visual verification suite for Wave 7+.
# Targets c:\kong\personal-projects\kpui (real multi-repo workspace containing
# code/kpui, code/kode, and code/kpui-docs) in strictly read-only mode.
#
# Never steals foreground focus, never modifies real repository files or git
# state, uses window-scoped Win32 PostMessage + UIA + WM_NULL latency pings +
# PrintWindow(PW_RENDERFULLCONTENT), and terminates only the PID tree it spawns.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$Workspace = 'c:\kong\personal-projects\kpui',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$WindowTimeoutMs = 15000,
    [int]$PingBudgetMs = 50,
    [int]$StandardWidth = 1280,
    [int]$StandardHeight = 820,
    [int]$NarrowWidth = 960,
    [int]$NarrowHeight = 720,
    [switch]$DarkOnly,
    [switch]$LightOnly,
    [switch]$SkipDragProbe,
    [switch]$SkipDirtyFixture
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($DarkOnly -and $LightOnly) {
    throw 'Cannot pass both -DarkOnly and -LightOnly.'
}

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
if (-not (Test-Path -LiteralPath $Workspace)) {
    throw "workspace directory not found: $Workspace"
}
$resolvedWorkspace = (Resolve-Path -LiteralPath $Workspace).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-real-multirepo-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('RealMultiRepoNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class RealMultiRepoNative {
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
$script:Notes = New-Object System.Collections.Generic.List[string]
$script:Pings = New-Object System.Collections.Generic.List[object]
$script:Shots = New-Object System.Collections.Generic.List[object]
$script:ExpectedRepos = @('kpui', 'kode', 'kpui-docs')

function Add-Check {
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][bool]$Passed,
        [Parameter(Mandatory)][string]$Detail
    )
    $status = if ($Passed) { 'PASS' } else { 'FAIL' }
    Write-Host "[CHECK] $status $Name :: $Detail"
    $script:Checks.Add([pscustomobject]@{
        Name   = $Name
        Passed = $Passed
        Detail = $Detail
    })
}

function Add-Note {
    param([Parameter(Mandatory)][string]$Text)
    Write-Host "[NOTE] $Text"
    $script:Notes.Add($Text)
}

function Get-RepoGitSnapshot {
    param([Parameter(Mandatory)][string]$Root)
    $rows = @()
    foreach ($rel in @('code/kpui', 'code/kode', 'code/kpui-docs')) {
        $p = Join-Path $Root $rel
        if (-not (Test-Path -LiteralPath $p)) {
            $rows += [pscustomobject]@{ Repo = $rel; Present = $false; Branch = ''; DirtyCount = 0; Head = '' }
            continue
        }
        $branch = ''
        $head = ''
        $dirty = 0
        try {
            $branch = [string](& git -C $p rev-parse --abbrev-ref HEAD 2>$null | Select-Object -First 1)
            $head = [string](& git -C $p rev-parse --short HEAD 2>$null | Select-Object -First 1)
            $dirty = @(& git -C $p status --porcelain 2>$null).Count
        } catch { }
        $rows += [pscustomobject]@{
            Repo       = $rel
            Present    = $true
            Branch     = $branch.Trim()
            DirtyCount = $dirty
            Head       = $head.Trim()
        }
    }
    return ,$rows
}

function Ping-Window {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$Label,
        [int]$BudgetMs = 50,
        [switch]$Record
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $res = [IntPtr]::Zero
    $ok = [RealMultiRepoNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    if ($Record) {
        $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    }
    Write-Host "[PING] $Label ok=$alive latency=${ms}ms budget=${BudgetMs}ms"
    if (-not $alive) {
        throw "WINDOW_HUNG at $Label (WM_NULL timed out after ${ms}ms)"
    }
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
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$FileName,
        [int]$WaitMs = 260
    )
    if ($WaitMs -gt 0) { Start-Sleep -Milliseconds $WaitMs }
    $bmp = Get-WindowBitmap -Hwnd $Hwnd
    try {
        $raw = Get-BitmapRawBgra -Bitmap $bmp
        $stats = [KodeVisual.Native]::GetPixelStats($raw.Bytes, $raw.Width, $raw.Height, $raw.Stride, 8)
        $path = Join-Path $OutDir $FileName
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $len = (Get-Item -LiteralPath $path).Length
        Write-Host "[SHOT] $FileName $($bmp.Width)x$($bmp.Height) bytes=$len distinct=$($stats.DistinctColors) meanLuma=$([Math]::Round($stats.MeanLuma, 1))"
        $entry = [pscustomobject]@{
            FileName       = $FileName
            Path           = $path
            Width          = $bmp.Width
            Height         = $bmp.Height
            Bytes          = $len
            DistinctColors = $stats.DistinctColors
            MeanLuma       = [Math]::Round($stats.MeanLuma, 2)
        }
        $script:Shots.Add($entry)
        return [pscustomobject]@{ Entry = $entry; Raw = $raw; Stats = $stats }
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
    return ,$list.ToArray()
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
        $last = Get-UiaElements -Hwnd $Hwnd
        if (& $Predicate $last) {
            return ,$last
        }
        Start-Sleep -Milliseconds 120
    }
    Write-Host "[WAIT_TIMEOUT] $Description after ${TimeoutMs}ms"
    return ,$last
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
            if ($Pattern.StartsWith('^') -and $Pattern.EndsWith('$')) {
                if ($el.Name -match $Pattern) { return $el }
            } elseif ($el.Name -eq $Pattern) {
                return $el
            }
        } else {
            if ($el.Name -match $Pattern) { return $el }
        }
    }
    return $null
}

function Find-AllUia {
    param(
        [Parameter(Mandatory)][object[]]$Elements,
        [Parameter(Mandatory)][string]$Type,
        [Parameter(Mandatory)][string]$Pattern
    )
    $hits = New-Object System.Collections.Generic.List[object]
    foreach ($el in $Elements) {
        if ($Type -ne '*' -and $el.Type -ne $Type) { continue }
        if ($el.Name -match $Pattern) { $hits.Add($el) }
    }
    return $hits.ToArray()
}

function Move-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX)
    $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y))
}

function Click-Screen {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][double]$ScreenX,
        [Parameter(Mandatory)][double]$ScreenY,
        [switch]$Right,
        [switch]$Double,
        [int]$SettleMs = 90
    )
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX)
    $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    if ($Right) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]::Zero, $lp)
    } elseif ($Double) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
        Start-Sleep -Milliseconds 40
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0203, [IntPtr]1, $lp)
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    } else {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Drag-Screen {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [double]$X0, [double]$Y0,
        [double]$X1, [double]$Y1,
        [int]$Steps = 8
    )
    $p0 = New-Object KodeVisual.Native+POINT
    $p0.X = [int][Math]::Round($X0); $p0.Y = [int][Math]::Round($Y0)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$p0)
    $p1 = New-Object KodeVisual.Native+POINT
    $p1.X = [int][Math]::Round($X1); $p1.Y = [int][Math]::Round($Y1)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$p1)
    $lp0 = [KodeVisual.Native]::MakeLParam($p0.X, $p0.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp0)
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp0)
    for ($s = 1; $s -le $Steps; $s++) {
        $cx = [int][Math]::Round($p0.X + ($p1.X - $p0.X) * ($s / [double]$Steps))
        $cy = [int][Math]::Round($p0.Y + ($p1.Y - $p0.Y) * ($s / [double]$Steps))
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]1, [KodeVisual.Native]::MakeLParam($cx, $cy))
        Start-Sleep -Milliseconds 18
    }
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, [KodeVisual.Native]::MakeLParam($p1.X, $p1.Y))
    Start-Sleep -Milliseconds 120
}

function Click-Element {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$El,
        [switch]$Right,
        [switch]$Double,
        [double]$OffsetX = -1,
        [int]$SettleMs = 90
    )
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) {
        throw "UIA element has empty bounds: $($El.Type):$($El.Name)"
    }
    $sx = if ($OffsetX -ge 0) { $r.Left + $OffsetX } else { $r.Left + $r.Width / 2.0 }
    Click-Screen -Hwnd $Hwnd -ScreenX $sx -ScreenY ($r.Top + $r.Height / 2.0) -Right:$Right -Double:$Double -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [RealMultiRepoNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [RealMultiRepoNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [RealMultiRepoNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [RealMultiRepoNative]::KeyLParam(0x10, $false)) }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [RealMultiRepoNative]::KeyLParam(0x12, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 60
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [RealMultiRepoNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [RealMultiRepoNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [RealMultiRepoNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 120
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
    }
    Start-Sleep -Milliseconds 160
}

function Test-RectsOverlap {
    param([Parameter(Mandatory)]$A, [Parameter(Mandatory)]$B, [double]$TolerancePx = 0.5)
    if ($A.IsEmpty -or $B.IsEmpty) { return $false }
    $ox = [Math]::Min($A.Right, $B.Right) - [Math]::Max($A.Left, $B.Left)
    $oy = [Math]::Min($A.Bottom, $B.Bottom) - [Math]::Max($A.Top, $B.Top)
    return ($ox -gt $TolerancePx -and $oy -gt $TolerancePx)
}

function Set-LogicalWindowSize {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [int]$LogicalW, [int]$LogicalH, [double]$Scale)
    $pw = [int][Math]::Round($LogicalW * $Scale)
    $ph = [int][Math]::Round($LogicalH * $Scale)
    # SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE = 0x0016
    [void][KodeVisual.Native]::SetWindowPos($Hwnd, [IntPtr]::Zero, 0, 0, $pw, $ph, 0x0016)
    Start-Sleep -Milliseconds 350
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$wr)
    return $wr
}

function Clear-HoverToTopbar {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$Wr, [double]$Scale)
    Move-Screen -Hwnd $Hwnd -ScreenX ($Wr.Left + ($Wr.Right - $Wr.Left) * 0.62) -ScreenY ($Wr.Top + 16 * $Scale)
    Start-Sleep -Milliseconds 180
}

function Test-HasGitUnavailable {
    param([Parameter(Mandatory)][object[]]$Elements)
    $hit = Find-Uia -Elements $Elements -Type '*' -Pattern 'Git repository is unavailable|No repository'
    return $hit
}

function Get-RailButton {
    param([Parameter(Mandatory)][object[]]$Elements, [Parameter(Mandatory)][string]$Name)
    $exact = Find-Uia -Elements $Elements -Type 'Button' -Pattern $Name -Exact
    if ($null -ne $exact) { return $exact }
    return (Find-Uia -Elements $Elements -Type 'Button' -Pattern ([regex]::Escape($Name)))
}

function Open-FileViaQuickOpen {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$Query,
        [Parameter(Mandatory)][string]$ExpectedFileName
    )
    $els = Get-UiaElements -Hwnd $Hwnd
    $searchBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Search Files$' -Exact
    if ($null -ne $searchBtn) {
        Click-Element -Hwnd $Hwnd -El $searchBtn -SettleMs 220
    } else {
        # Ctrl+Shift+N = Quick Open File in IDEA keymap preset.
        Send-Chord -Hwnd $Hwnd -Vk 0x4E -Ctrl -Shift
        Start-Sleep -Milliseconds 180
    }
    $elsQo = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description "Quick Open for $ExpectedFileName" -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Files$' -Exact) -or
        $null -ne (Find-Uia -Elements $e -Type 'Edit' -Pattern 'Search|Quick Open|files')
    }
    $filesTab = Find-Uia -Elements $elsQo -Type 'Button' -Pattern '^Files$' -Exact
    if ($null -ne $filesTab) {
        Click-Element -Hwnd $Hwnd -El $filesTab -SettleMs 100
    }
    Send-TextChars -Hwnd $Hwnd -Text $Query
    Start-Sleep -Milliseconds 380
    $escaped = [regex]::Escape($ExpectedFileName)
    $elsRes = Get-UiaElements -Hwnd $Hwnd
    $match = Find-Uia -Elements $elsRes -Type 'ListItem' -Pattern $escaped
    if ($null -eq $match) {
        $match = Find-Uia -Elements $elsRes -Type 'Button' -Pattern $escaped
    }
    if ($null -ne $match) {
        Click-Element -Hwnd $Hwnd -El $match -SettleMs 240
    } else {
        Send-Key -Hwnd $Hwnd -Vk 0x0D -SettleMs 260
    }
    $elsAfter = Wait-Uia -Hwnd $Hwnd -TimeoutMs 2500 -Description "Tab opened for $ExpectedFileName" -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern $escaped)
    }
    $openedTab = Find-Uia -Elements $elsAfter -Type 'TabItem' -Pattern $escaped
    if ($null -eq $openedTab) {
        # Dismiss Quick Open if still visible.
        Send-Key -Hwnd $Hwnd -Vk 0x1B -SettleMs 120
    }
    return ($null -ne $openedTab)
}

function Get-SettingsJson {
    param([Parameter(Mandatory)][string]$ThemeMode)
    if ($ThemeMode -eq 'light') {
        return @'
{
  "workbench.themeId": "kode-light",
  "workbench.theme": "light",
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
    }
    return @'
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
}

function Stop-OwnProcessTree {
    param([Parameter(Mandatory)][int]$ProcessId)
    if ($ProcessId -le 0) { return }
    try {
        Get-CimInstance Win32_Process -Filter "ParentProcessId=$ProcessId" -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_.ProcessId -ne $ProcessId) {
                Stop-Process -Id ([int]$_.ProcessId) -Force -ErrorAction SilentlyContinue
            }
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
        [Parameter(Mandatory)][string]$ThemeMode,
        [string]$WsPath = '',
        [Parameter(Mandatory)][scriptblock]$Body
    )
    $targetWs = if ([string]::IsNullOrWhiteSpace($WsPath)) { $resolvedWorkspace } else { $WsPath }
    Write-Host "=== SESSION: $Name (theme=$ThemeMode ws=$targetWs) ==="
    $prof = Join-Path $env:TEMP ("kode-real-$Name-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $rec = Join-Path $prof 'recovery'
    New-Item -ItemType Directory -Force -Path $prof, $rec | Out-Null
    $settingsPath = Join-Path $prof 'settings.jsonc'
    [System.IO.File]::WriteAllText($settingsPath, (Get-SettingsJson -ThemeMode $ThemeMode), $script:Utf8NoBom)
    $prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
    $pidVal = 0
    try {
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
        $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $prof, '--renderer', $Renderer, $targetWs))
        $pidVal = $sp.ProcessId
        $hwnd = [IntPtr]::Zero
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        while ($sw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
            if ($null -eq (Get-Process -Id $pidVal -ErrorAction SilentlyContinue)) {
                throw "kode exited early in session $Name"
            }
            $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$pidVal)
            if ($hwnd -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 50
        }
        if ($hwnd -eq [IntPtr]::Zero) {
            throw "main window not found in session $Name"
        }
        $dpi = [int][KodeVisual.Native]::GetDpiForWindow($hwnd)
        if ($dpi -le 0) { $dpi = 96 }
        $scale = $dpi / 96.0
        $wr = Set-LogicalWindowSize -Hwnd $hwnd -LogicalW $StandardWidth -LogicalH $StandardHeight -Scale $scale
        Start-Sleep -Milliseconds 1800
        Write-Host "[WINDOW] $Name hwnd=$hwnd dpi=$dpi scale=$scale size=$($wr.Right - $wr.Left)x$($wr.Bottom - $wr.Top)"
        [void](Ping-Window -Hwnd $hwnd -Label "$Name-startup" -BudgetMs 500 -Record)
        & $Body $hwnd $wr $scale $settingsPath
    } finally {
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
        Stop-OwnProcessTree -ProcessId $pidVal
        $rtLog = Join-Path $prof 'logs\runtime.log'
        if (Test-Path -LiteralPath $rtLog) {
            $rtLines = @(Get-Content -LiteralPath $rtLog -ErrorAction SilentlyContinue)
            if ($rtLines.Count -gt 0) {
                Write-Host "[RUNTIME_LOG] $Name lines=$($rtLines.Count)"
                $rtLines | Select-Object -First 8 | ForEach-Object { Write-Host "  $_" }
                $script:Notes.Add("RUNTIME_LOG($Name): $($rtLines.Count) line(s); first=$($rtLines[0])")
            }
        }
        Remove-Item -LiteralPath $prof -Recurse -Force -ErrorAction SilentlyContinue
        $left = @(Get-Process -Name 'kode' -ErrorAction SilentlyContinue).Count
        Write-Host "[CLEANUP] $Name KODE_PROCS_LEFT=$left"
    }
}

function Test-TabBarNoOverlap {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$Wr,
        [Parameter(Mandatory)][double]$Scale,
        [Parameter(Mandatory)][string]$WidthLabel
    )
    $els = Get-UiaElements -Hwnd $Hwnd
    $tabItems = @(Find-AllUia -Elements $els -Type 'TabItem' -Pattern '.+')
    $actionNames = @('Hidden Tabs', 'New Tab', 'Split Editor', 'Scroll Tabs Left', 'Scroll Tabs Right')
    $actionBtns = @($els | Where-Object {
        $_.Type -eq 'Button' -and ($actionNames -contains $_.Name) -and -not $_.Rect.IsEmpty
    })
    if ($actionBtns.Count -eq 0) {
        Add-Check -Name "tabs-no-overlap-$WidthLabel" -Passed $false -Detail 'Tab strip action buttons ([v][+][|]) not found via UIA'
        return
    }
    $bandTop = ($actionBtns | ForEach-Object { $_.Rect.Top } | Measure-Object -Minimum).Minimum - 10 * $Scale
    $bandBot = ($actionBtns | ForEach-Object { $_.Rect.Bottom } | Measure-Object -Maximum).Maximum + 10 * $Scale
    $closeBtns = @($els | Where-Object {
        $_.Type -eq 'Button' -and $_.Name -match '^Close ' -and -not $_.Rect.IsEmpty -and
        $_.Rect.Top -ge $bandTop -and $_.Rect.Bottom -le $bandBot
    })
    $stripTabs = @($tabItems | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Top -ge $bandTop -and $_.Rect.Bottom -le $bandBot
    })
    $minActionLeft = ($actionBtns | ForEach-Object { $_.Rect.Left } | Measure-Object -Minimum).Minimum
    $collisions = New-Object System.Collections.Generic.List[string]
    foreach ($t in $stripTabs) {
        foreach ($a in $actionBtns) {
            if (Test-RectsOverlap -A $t.Rect -B $a.Rect -TolerancePx 0.5) {
                $collisions.Add("Tab '$($t.Name)'($( [Math]::Round($t.Rect.Right,1) )) overlaps Action '$($a.Name)'($( [Math]::Round($a.Rect.Left,1) ))")
            }
        }
        if ($t.Rect.Right -gt ($minActionLeft + 1.0)) {
            $collisions.Add("Tab '$($t.Name)' right=$([Math]::Round($t.Rect.Right,1)) crosses actionLeft=$([Math]::Round($minActionLeft,1))")
        }
    }
    foreach ($c in $closeBtns) {
        foreach ($a in $actionBtns) {
            if (Test-RectsOverlap -A $c.Rect -B $a.Rect -TolerancePx 0.5) {
                $collisions.Add("CloseBtn '$($c.Name)' overlaps Action '$($a.Name)'")
            }
        }
    }
    # Verify tab close buttons stay pairwise disjoint.
    for ($i = 0; $i -lt $closeBtns.Count; $i++) {
        for ($j = $i + 1; $j -lt $closeBtns.Count; $j++) {
            if (Test-RectsOverlap -A $closeBtns[$i].Rect -B $closeBtns[$j].Rect -TolerancePx 0.5) {
                $collisions.Add("CloseBtn '$($closeBtns[$i].Name)' overlaps '$($closeBtns[$j].Name)'")
            }
        }
    }
    $ok = ($collisions.Count -eq 0 -and ($stripTabs.Count -gt 0 -or $closeBtns.Count -gt 0))
    $detail = "tabs=$($stripTabs.Count)/$($tabItems.Count) closeBtns=$($closeBtns.Count) actions=$($actionBtns.Count) minActionLeft=$([Math]::Round($minActionLeft,1)) collisions=$($collisions.Count)"
    if ($stripTabs.Count -eq 0 -and $tabItems.Count -gt 0) {
        $detail += " sampleTabRect=$($tabItems[0].Rect) band=$bandTop..$bandBot"
    }
    if ($collisions.Count -gt 0) {
        $detail += ' :: ' + (($collisions | Select-Object -First 4) -join '; ')
    }
    Add-Check -Name "tabs-no-overlap-$WidthLabel" -Passed $ok -Detail $detail
}

function Invoke-GitLogStress {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$Wr,
        [Parameter(Mandatory)][double]$Scale,
        [Parameter(Mandatory)][string]$ShotName,
        [Parameter(Mandatory)][string]$ModeTag
    )
    # 1) Rapid-click bottom-left Git Log rail button 10x and measure WM_NULL latency.
    $els = Get-UiaElements -Hwnd $Hwnd
    $gitBtn = Get-RailButton -Elements $els -Name 'Git'
    if ($null -eq $gitBtn) {
        $gitBtn = Get-RailButton -Elements $els -Name 'Git Log'
    }
    if ($null -eq $gitBtn) {
        Add-Check -Name "git-log-rapid-click-$ModeTag" -Passed $false -Detail 'Git rail button not found'
        return
    }
    $maxPing = 0
    for ($i = 1; $i -le 10; $i++) {
        Click-Element -Hwnd $Hwnd -El $gitBtn -SettleMs 45
        $ms = Ping-Window -Hwnd $Hwnd -Label "git-rapid-$ModeTag-$i" -BudgetMs $PingBudgetMs -Record
        if ($ms -gt $maxPing) { $maxPing = $ms }
    }
    # Ensure Git Log panel is open after the 10x toggle burst.
    $elsGit = Wait-Uia -Hwnd $Hwnd -TimeoutMs 5000 -Description "Git Log open ($ModeTag)" -Predicate {
        param($e)
        $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Log$' -Exact) -or
        $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Text or hash$' -Exact) -or
        $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern 'Uncommitted Changes')
    }
    if ($null -eq (Find-Uia -Elements $elsGit -Type 'Button' -Pattern '^Log$|^Text or hash$|Uncommitted Changes')) {
        Click-Element -Hwnd $Hwnd -El $gitBtn -SettleMs 250
        $elsGit = Wait-Uia -Hwnd $Hwnd -TimeoutMs 6000 -Description "Git Log retry open ($ModeTag)" -Predicate {
            param($e)
            $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Log$|^Text or hash$|Uncommitted Changes')
        }
    }
    $unavail = Test-HasGitUnavailable -Elements $elsGit
    Add-Check -Name "git-log-no-unavailable-box-$ModeTag" -Passed ($null -eq $unavail) -Detail ("hit=" + $(if ($unavail) { "$($unavail.Type):$($unavail.Name)" } else { 'NONE' }))

    # 2) Switch across multi-repo entries if exposed in Git Log panel.
    $switchedRepos = New-Object System.Collections.Generic.List[string]
    foreach ($repoName in $script:ExpectedRepos) {
        $repoEl = Find-Uia -Elements $elsGit -Type 'Button' -Pattern ("\b" + [regex]::Escape($repoName) + "\b")
        if ($null -eq $repoEl) {
            $repoEl = Find-Uia -Elements $elsGit -Type 'ListItem' -Pattern ("\b" + [regex]::Escape($repoName) + "\b")
        }
        if ($null -ne $repoEl -and $repoEl.Rect.Top -gt ($Wr.Top + 40 * $Scale)) {
            Click-Element -Hwnd $Hwnd -El $repoEl -SettleMs 140
            $ms = Ping-Window -Hwnd $Hwnd -Label "git-repo-$ModeTag-$repoName" -BudgetMs $PingBudgetMs -Record
            if ($ms -gt $maxPing) { $maxPing = $ms }
            $switchedRepos.Add($repoName)
            $elsGit = Get-UiaElements -Hwnd $Hwnd
        }
    }
    Add-Note "Git Log ($ModeTag) repo switches observed: [$($switchedRepos -join ', ')]"

    # 3) Click up to 4 visible commit rows inside the center graph pane (avoid Repositories pane on left).
    $midY = $Wr.Top + ($Wr.Bottom - $Wr.Top) * 0.55
    $graphLeft = $Wr.Left + 260 * $Scale
    $graphRight = $Wr.Left + 920 * $Scale
    $commitRows = @($elsGit | Where-Object {
        ($_.Type -in @('ListItem', 'TreeItem', 'Button')) -and
        -not $_.Rect.IsEmpty -and $_.Rect.Top -gt $midY -and
        $_.Rect.Left -ge $graphLeft -and $_.Rect.Left -lt $graphRight -and
        $_.Rect.Width -gt 160 * $Scale -and $_.Rect.Height -ge 16 * $Scale -and $_.Rect.Height -le 40 * $Scale -and
        $_.Name -notmatch '^(Log|Branch|Author|User|Date|Path|Text or hash|Previous|Next|Load More)$'
    } | Sort-Object { $_.Rect.Top } | Select-Object -First 4)
    $clickedCommits = 0
    foreach ($row in $commitRows) {
        Click-Element -Hwnd $Hwnd -El $row -SettleMs 110
        $ms = Ping-Window -Hwnd $Hwnd -Label "git-commit-$ModeTag-$clickedCommits" -BudgetMs $PingBudgetMs -Record
        if ($ms -gt $maxPing) { $maxPing = $ms }
        $clickedCommits++
    }
    Add-Check -Name "git-log-rapid-ping-budget-$ModeTag" -Passed ($maxPing -lt $PingBudgetMs) -Detail "maxPingMs=$maxPing budgetMs=$PingBudgetMs commitsClicked=$clickedCommits reposSwitched=$($switchedRepos.Count)"

    Clear-HoverToTopbar -Hwnd $Hwnd -Wr $Wr -Scale $Scale
    $null = Save-Shot -Hwnd $Hwnd -FileName $ShotName -WaitMs 4500
}

function Sample-ExplorerIconMetrics {
    param(
        [Parameter(Mandatory)]$Raw,
        [Parameter(Mandatory)]$Wr,
        [Parameter(Mandatory)][object[]]$TreeItems,
        [Parameter(Mandatory)][double]$Scale
    )
    # Sample a small square around the leading icon slot of each visible TreeItem
    # to flag wildly mismatched icon heights or blank icon slots.
    $spans = New-Object System.Collections.Generic.List[int]
    $iconW = [int][Math]::Round(16 * $Scale)
    foreach ($item in ($TreeItems | Select-Object -First 12)) {
        $x0 = [int][Math]::Round(($item.Rect.Left - $Wr.Left) + 4 * $Scale)
        $y0 = [int][Math]::Round(($item.Rect.Top - $Wr.Top) + 2 * $Scale)
        $x1 = [Math]::Min($Raw.Width - 1, $x0 + [int][Math]::Round(26 * $Scale))
        $y1 = [Math]::Min($Raw.Height - 1, [int][Math]::Round(($item.Rect.Bottom - $Wr.Top) - 2 * $Scale))
        if ($x0 -lt 0 -or $y0 -lt 0 -or $x1 -le $x0 -or $y1 -le $y0) { continue }
        # Estimate row background color from the far right edge of the row.
        $bgX = [Math]::Min($Raw.Width - 1, [Math]::Max(0, [int][Math]::Round(($item.Rect.Right - $Wr.Left) - 10 * $Scale)))
        $bgY = [int][Math]::Round(($y0 + $y1) / 2.0)
        $bgIdx = $bgY * $Raw.Stride + $bgX * 4
        $bgB = [int]$Raw.Bytes[$bgIdx]; $bgG = [int]$Raw.Bytes[$bgIdx + 1]; $bgR = [int]$Raw.Bytes[$bgIdx + 2]
        $minY = -1; $maxY = -1
        for ($y = $y0; $y -lt $y1; $y++) {
            for ($x = $x0; $x -lt [Math]::Min($x1, $x0 + $iconW + 12); $x++) {
                $idx = $y * $Raw.Stride + $x * 4
                $delta = [Math]::Abs([int]$Raw.Bytes[$idx] - $bgB) + [Math]::Abs([int]$Raw.Bytes[$idx + 1] - $bgG) + [Math]::Abs([int]$Raw.Bytes[$idx + 2] - $bgR)
                if ($delta -gt 36) {
                    if ($minY -lt 0) { $minY = $y }
                    $maxY = $y
                }
            }
        }
        if ($minY -ge 0 -and $maxY -ge $minY) {
            $spans.Add($maxY - $minY + 1)
        }
    }
    if ($spans.Count -lt 3) {
        return [pscustomobject]@{ Sampled = $spans.Count; MinPx = 0; MaxPx = 0; SpreadPx = 0; LogicalMax = 0.0 }
    }
    $minPx = ($spans | Measure-Object -Minimum).Minimum
    $maxPx = ($spans | Measure-Object -Maximum).Maximum
    return [pscustomobject]@{
        Sampled    = $spans.Count
        MinPx      = $minPx
        MaxPx      = $maxPx
        SpreadPx   = ($maxPx - $minPx)
        LogicalMax = [Math]::Round($maxPx / $Scale, 1)
    }
}

# ==========================================================================
# Pre-flight: record real workspace git state (read-only).
# ==========================================================================
$repoSnap = Get-RepoGitSnapshot -Root $resolvedWorkspace
Write-Host "=== REAL MULTI-REPO WORKSPACE: $resolvedWorkspace ==="
foreach ($r in $repoSnap) {
    Write-Host "[REPO] $($r.Repo) present=$($r.Present) branch=$($r.Branch) head=$($r.Head) dirty=$($r.DirtyCount)"
}

$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash renderer=$Renderer out=$OutDir"

# ==========================================================================
# SESSION 1 (Dark): Checks 1, 2 (dark), 3, 4, 5, 6, 7, 8 + right-click/drag.
# ==========================================================================
if (-not $LightOnly) {
    Invoke-KodeSession -Name 'real-dark' -ThemeMode 'dark' -Body {
        param($hwnd, $wr, $scale, $settingsPath)

        # ---- Check 1: Clean multi-repo launch (NO red Git unavailable box) ----
        $els = Get-UiaElements -Hwnd $hwnd
        $unavailBoot = Test-HasGitUnavailable -Elements $els
        Add-Check -Name 'launch-no-git-unavailable-box' -Passed ($null -eq $unavailBoot) -Detail ("hit=" + $(if ($unavailBoot) { "$($unavailBoot.Type):$($unavailBoot.Name)" } else { 'NONE' }))
        $branchPill = Find-Uia -Elements $els -Type 'Button' -Pattern '^Switch branch '
        Add-Check -Name 'launch-branch-pill-present' -Passed ($null -ne $branchPill) -Detail ("pill=" + $(if ($branchPill) { $branchPill.Name } else { 'NONE' }))

        # ---- Check 2 (Dark): Rapid-click Git Log 10x + switch repos + commits ----
        Invoke-GitLogStress -Hwnd $hwnd -Wr $wr -Scale $scale -ShotName 'real-git-log-dark.png' -ModeTag 'dark'

        # Close Git Log dock before checking Branch/Commit popups so layout stays clean.
        $els = Get-UiaElements -Hwnd $hwnd
        $gitBtn = Get-RailButton -Elements $els -Name 'Git'
        if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 200 }

        # ---- Check 3: Branch Popup multi-repo list (kpui, kode, kpui-docs) ----
        $els = Get-UiaElements -Hwnd $hwnd
        $branchPill = Find-Uia -Elements $els -Type 'Button' -Pattern '^Switch branch '
        if ($null -ne $branchPill) {
            Click-Element -Hwnd $hwnd -El $branchPill -SettleMs 280
            $elsBp = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Branch popup multi-repo list' -Predicate {
                param($e)
                $null -ne (Find-Uia -Elements $e -Type 'Edit' -Pattern '^Filter branches') -or
                $null -ne (Find-Uia -Elements $e -Type 'ListItem' -Pattern 'main')
            }
            # Exclude topbar project pill and Explorer TreeItems so matches come from the popup itself.
            $bpPopupEls = @($elsBp | Where-Object {
                $_.Type -in @('ListItem', 'Button', 'Text', 'MenuItem') -and
                $_.Rect.Top -gt ($branchPill.Rect.Bottom - 2) -and
                $_.Name -notmatch '^Switch project '
            })
            $foundRepos = @()
            foreach ($rn in $script:ExpectedRepos) {
                $hit = Find-Uia -Elements $bpPopupEls -Type '*' -Pattern ("\b" + [regex]::Escape($rn) + "\b")
                if ($null -ne $hit) { $foundRepos += $rn }
            }
            $null = Save-Shot -Hwnd $hwnd -FileName 'real-branch-multirepo.png' -WaitMs 260
            Add-Check -Name 'branch-popup-multirepo-list' -Passed ($foundRepos.Count -eq $script:ExpectedRepos.Count) -Detail "found=[$($foundRepos -join ',')] expected=[$($script:ExpectedRepos -join ',')]"
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
        } else {
            Add-Check -Name 'branch-popup-multirepo-list' -Passed $false -Detail 'Switch branch button not found'
        }

        # ---- Check 4: Commit Panel multi-repo grouping ----
        $els = Get-UiaElements -Hwnd $hwnd
        $commitBtn = Get-RailButton -Elements $els -Name 'Commit'
        if ($null -ne $commitBtn) {
            Click-Element -Hwnd $hwnd -El $commitBtn -SettleMs 320
            $elsCm = Wait-Uia -Hwnd $hwnd -TimeoutMs 5000 -Description 'Commit panel loaded' -Predicate {
                param($e)
                $null -ne (Find-Uia -Elements $e -Type 'Edit' -Pattern 'Commit message') -or
                $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Commit($| \()') -or
                $null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'No changes|Uncommitted')
            }
            $unavailCm = Test-HasGitUnavailable -Elements $elsCm
            $foundCmRepos = @()
            foreach ($rn in $script:ExpectedRepos) {
                $hit = $elsCm | Where-Object { $_.Rect.Left -lt ($wr.Left + 460 * $scale) -and $_.Name -match ("\b" + [regex]::Escape($rn) + "\b") } | Select-Object -First 1
                if ($null -ne $hit) { $foundCmRepos += $rn }
            }
            $null = Save-Shot -Hwnd $hwnd -FileName 'real-commit-multirepo.png' -WaitMs 320
            Add-Check -Name 'commit-panel-no-unavailable-box' -Passed ($null -eq $unavailCm) -Detail ("hit=" + $(if ($unavailCm) { $unavailCm.Name } else { 'NONE' }))
            Add-Check -Name 'commit-panel-multirepo-grouping' -Passed ($foundCmRepos.Count -ge 2) -Detail "found=[$($foundCmRepos -join ',')] (expect multi-repo headers for kpui/kode/kpui-docs)"
            # Optional splitter drag stress probe while Commit panel is visible.
            if (-not $SkipDragProbe) {
                $splitX = $wr.Left + 300 * $scale
                $splitY = $wr.Top + 360 * $scale
                Drag-Screen -Hwnd $hwnd -X0 $splitX -Y0 $splitY -X1 ($splitX + 60 * $scale) -Y1 $splitY -Steps 6
                $msDrag = Ping-Window -Hwnd $hwnd -Label 'commit-splitter-drag' -BudgetMs $PingBudgetMs -Record
                Add-Check -Name 'splitter-drag-ping-budget' -Passed ($msDrag -lt $PingBudgetMs) -Detail "pingMs=$msDrag budgetMs=$PingBudgetMs"
                Drag-Screen -Hwnd $hwnd -X0 ($splitX + 60 * $scale) -Y0 $splitY -X1 $splitX -Y1 $splitY -Steps 6
            }
        } else {
            Add-Check -Name 'commit-panel-multirepo-grouping' -Passed $false -Detail 'Commit rail button not found'
        }

        # Switch back to Project Explorer before Check 5 & Check 7.
        $els = Get-UiaElements -Hwnd $hwnd
        $projBtn = Get-RailButton -Elements $els -Name 'Project'
        if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 280 }

        # ---- Check 5: Open 14+ real files directly from Explorer docs/ + settings.jsonc ----
        # Open isolated settings.jsonc first via Settings -> Open JSON... (keeps repo clean).
        $els = Get-UiaElements -Hwnd $hwnd
        $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$' -Exact
        if ($null -ne $settingsBtn) {
            Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 320
            $elsSet = Get-UiaElements -Hwnd $hwnd
            $openJsonBtn = Find-Uia -Elements $elsSet -Type 'Button' -Pattern 'Open JSON'
            if ($null -ne $openJsonBtn) {
                Click-Element -Hwnd $hwnd -El $openJsonBtn -SettleMs 380
            }
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 200
        }

        $els = Get-UiaElements -Hwnd $hwnd
        $projBtn = Get-RailButton -Elements $els -Name 'Project'
        if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 220 }
        # Collapse brand/ if open so all docs/*.md rows fit inside the Explorer viewport cleanly.
        $els = Get-UiaElements -Hwnd $hwnd
        $brandRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^brand$' -Exact
        if ($null -ne $brandRow) {
            $heroRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^hero\.svg$' -Exact
            if ($null -ne $heroRow) { Click-Element -Hwnd $hwnd -El $brandRow -OffsetX 45 -SettleMs 200 }
        }
        $els = Get-UiaElements -Hwnd $hwnd
        $docsRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^docs$' -Exact
        if ($null -ne $docsRow) {
            Click-Element -Hwnd $hwnd -El $docsRow -OffsetX 45 -SettleMs 260
            $elsDocs = Wait-Uia -Hwnd $hwnd -TimeoutMs 1800 -Description 'docs/ expanded' -Predicate {
                param($e)
                $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern '00-IMPLEMENTATION-PLAN\.md')
            }
            if ($null -eq (Find-Uia -Elements $elsDocs -Type 'TreeItem' -Pattern '00-IMPLEMENTATION-PLAN\.md')) {
                Click-Element -Hwnd $hwnd -El $docsRow -OffsetX 45 -Double -SettleMs 320
            }
        }
        $targetDocs = @(
            '00-IMPLEMENTATION-PLAN.md',
            '01-KERNEL-AND-STATE.md',
            '02-LAYOUT-AND-VIRTUALIZATION.md',
            '03-SCENE-AND-RENDERING.md',
            '04-TEXT-AND-IME.md',
            '05-PLATFORM-WINDOWS-AND-POPUPS.md',
            '06-BASE-KIT-AND-EXTENSIONS.md',
            '07-AGENT-VERIFICATION-AND-TOOLING.md',
            '08-EDITOR-WORKBENCH-ARCHITECTURE.md',
            '09-ENGINEERING-GUARDRAILS.md',
            '10-DESIGN-PATTERNS-AND-CODING-STANDARDS.md',
            '11-KPUI-DOCS-SITE-SPEC.md',
            '12-PRODUCTION-DESKTOP-HARDENING.md',
            '13-KODE-COMPETITIVE-EVOLUTION.md'
        )
        $openedCount = 0
        $elsCheck = Get-UiaElements -Hwnd $hwnd
        if ($null -ne (Find-Uia -Elements $elsCheck -Type 'TabItem' -Pattern 'settings\.jsonc')) {
            $openedCount++
        }
        foreach ($docName in $targetDocs) {
            $elsNow = Get-UiaElements -Hwnd $hwnd
            $docRow = Find-Uia -Elements $elsNow -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($docName) + "$") -Exact
            if ($null -ne $docRow) {
                Click-Element -Hwnd $hwnd -El $docRow -OffsetX 55 -SettleMs 180
                $openedCount++
            } else {
                # Scroll Explorer slightly down if remaining docs sit below viewport.
                $expPane = $elsNow | Where-Object { $_.Type -eq 'TreeItem' -and $_.Rect.Left -lt ($wr.Left + 300 * $scale) } | Select-Object -Last 1
                if ($null -ne $expPane) {
                    $sx = [int][Math]::Round($expPane.Rect.Left + 60 * $scale)
                    $sy = [int][Math]::Round($expPane.Rect.Top)
                    Move-Screen -Hwnd $hwnd -ScreenX $sx -ScreenY $sy
                    $lpW = [KodeVisual.Native]::MakeLParam($sx, $sy)
                    $wpDown = [IntPtr]((-120 -band 0xFFFF) -shl 16)
                    [void][KodeVisual.Native]::PostMessage($hwnd, 0x020A, $wpDown, $lpW)
                    Start-Sleep -Milliseconds 180
                    $elsRetry = Get-UiaElements -Hwnd $hwnd
                    $docRow = Find-Uia -Elements $elsRetry -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($docName) + "$") -Exact
                    if ($null -ne $docRow) {
                        Click-Element -Hwnd $hwnd -El $docRow -OffsetX 55 -SettleMs 180
                        $openedCount++
                    }
                }
            }
            [void](Ping-Window -Hwnd $hwnd -Label "open-$docName" -BudgetMs 200 -Record)
        }
        Add-Check -Name 'tabs-opened-12-plus' -Passed ($openedCount -ge 14) -Detail "opened=$openedCount target=$($targetDocs.Count + 1)"

        # Standard width check
        Test-TabBarNoOverlap -Hwnd $hwnd -Wr $wr -Scale $scale -WidthLabel 'standard'
        $null = Save-Shot -Hwnd $hwnd -FileName 'real-tabs-no-overlap-std.png' -WaitMs 260

        # Narrow width stress check (primary screenshot required by Wave 7 brief)
        $wrNarrow = Set-LogicalWindowSize -Hwnd $hwnd -LogicalW $NarrowWidth -LogicalH $NarrowHeight -Scale $scale
        Clear-HoverToTopbar -Hwnd $hwnd -Wr $wrNarrow -Scale $scale
        Test-TabBarNoOverlap -Hwnd $hwnd -Wr $wrNarrow -Scale $scale -WidthLabel 'narrow'
        $null = Save-Shot -Hwnd $hwnd -FileName 'real-tabs-no-overlap.png' -WaitMs 320

        # Restore standard width
        $wr = Set-LogicalWindowSize -Hwnd $hwnd -LogicalW $StandardWidth -LogicalH $StandardHeight -Scale $scale

        # ---- Check 7: Explorer uniform 13px font & 16x16 icon sizing (before closing tabs) ----
        $elsExp = Get-UiaElements -Hwnd $hwnd
        $treeItems = @($elsExp | Where-Object {
            $_.Type -eq 'TreeItem' -and -not $_.Rect.IsEmpty -and $_.Rect.Left -lt ($wr.Left + 360 * $scale)
        } | Sort-Object { $_.Rect.Top })
        if ($treeItems.Count -eq 0) {
            $projBtn = Get-RailButton -Elements $elsExp -Name 'Project'
            if ($null -ne $projBtn) {
                Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 260
                $elsExp = Get-UiaElements -Hwnd $hwnd
                $treeItems = @($elsExp | Where-Object {
                    $_.Type -eq 'TreeItem' -and -not $_.Rect.IsEmpty -and $_.Rect.Left -lt ($wr.Left + 360 * $scale)
                } | Sort-Object { $_.Rect.Top })
            }
        }
        # Right-click probe on a non-root explorer row (verify context menu opens, capture shot, and Esc closes).
        $ctxRow = $treeItems | Where-Object { $_.Name -eq 'docs' -or $_.Name -match '\.(md|gitignore)$' } | Select-Object -First 1
        if ($null -eq $ctxRow -and $treeItems.Count -gt 1) { $ctxRow = $treeItems[1] }
        if ($null -ne $ctxRow) {
            Click-Element -Hwnd $hwnd -El $ctxRow -Right -OffsetX 48 -SettleMs 260
            $elsCtx = Wait-Uia -Hwnd $hwnd -TimeoutMs 1500 -Description 'Explorer context menu' -Predicate {
                param($e)
                $null -ne (Find-Uia -Elements $e -Type 'MenuItem' -Pattern 'Open|Reveal|Copy|New File|Rename|Delete') -or
                $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^(New File|New Folder|Reveal|Copy Path|Rename|Delete)')
            }
            $ctxHit = Find-Uia -Elements $elsCtx -Type 'MenuItem' -Pattern 'Open|Reveal|Copy|New File|Rename|Delete'
            if ($null -eq $ctxHit) {
                $ctxHit = Find-Uia -Elements $elsCtx -Type 'Button' -Pattern '^(New File|New Folder|Reveal|Copy Path|Rename|Delete)'
            }
            $null = Save-Shot -Hwnd $hwnd -FileName 'real-explorer-context-menu.png' -WaitMs 220
            $ctxOpen = ($null -ne $ctxHit)
            Add-Check -Name 'explorer-right-click-menu' -Passed $ctxOpen -Detail ("ctxMenuOpen=$ctxOpen row='$($ctxRow.Name)' hit=" + $(if($ctxHit){"$($ctxHit.Type):$($ctxHit.Name)"}else{'NONE'}))
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 200
        }
        Clear-HoverToTopbar -Hwnd $hwnd -Wr $wr -Scale $scale
        $expShot = Save-Shot -Hwnd $hwnd -FileName 'real-explorer-winc.png' -WaitMs 300
        if ($treeItems.Count -ge 4) {
            $heights = @($treeItems | ForEach-Object { [Math]::Round($_.Rect.Height, 1) })
            $hMin = ($heights | Measure-Object -Minimum).Minimum
            $hMax = ($heights | Measure-Object -Maximum).Maximum
            $uniformH = (($hMax - $hMin) -le 2.5 * $scale)
            Add-Check -Name 'explorer-uniform-row-heights' -Passed $uniformH -Detail "rows=$($treeItems.Count) minPx=$hMin maxPx=$hMax spreadPx=$([Math]::Round($hMax - $hMin, 1)) logicalAvg=$([Math]::Round((($hMin + $hMax) / 2.0) / $scale, 1))"
            $iconStats = Sample-ExplorerIconMetrics -Raw $expShot.Raw -Wr $wr -TreeItems $treeItems -Scale $scale
            $iconOk = ($iconStats.Sampled -ge 3 -and $iconStats.SpreadPx -le [int][Math]::Round(6 * $scale) -and $iconStats.LogicalMax -le 19.0)
            Add-Check -Name 'explorer-uniform-icon-band' -Passed $iconOk -Detail "sampled=$($iconStats.Sampled) minPx=$($iconStats.MinPx) maxPx=$($iconStats.MaxPx) logicalMax=$($iconStats.LogicalMax)px"
        } else {
            Add-Check -Name 'explorer-uniform-row-heights' -Passed $false -Detail "Too few TreeItems visible: $($treeItems.Count)"
        }
        $dirtyTotal = ($repoSnap | Measure-Object -Property DirtyCount -Sum).Sum
        Add-Note "Real workspace git dirty count across 3 repos: $dirtyTotal (verify modified badges & 13px/16x16 pixels in real-explorer-winc.png; UIA cannot read exact font-size)."

        # ---- Check 6: Close ALL tabs INCLUDING Welcome -> TRUE 0-tab empty state ----
        $elsTabs = Get-UiaElements -Hwnd $hwnd
        $firstTab = Find-Uia -Elements $elsTabs -Type 'TabItem' -Pattern '.+'
        if ($null -ne $firstTab) {
            Click-Element -Hwnd $hwnd -El $firstTab -Right -SettleMs 220
            $elsMenu = Get-UiaElements -Hwnd $hwnd
            $closeAll = Find-Uia -Elements $elsMenu -Type 'MenuItem' -Pattern '^Close All$' -Exact
            if ($null -ne $closeAll) {
                Click-Element -Hwnd $hwnd -El $closeAll -SettleMs 320
            } else {
                Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 120
            }
        }
        # Fallback loop to close EVERY remaining tab INCLUDING Welcome (TRUE 0-tab state!).
        for ($iter = 0; $iter -lt 30; $iter++) {
            $elsRem = Get-UiaElements -Hwnd $hwnd
            $remClose = $elsRem | Where-Object {
                $_.Type -eq 'Button' -and $_.Name -match '^Close ' -and
                $_.Name -notmatch '^Close (Window|Settings|Terminal)$' -and
                $_.Rect.Top -lt ($wr.Top + 120 * $scale)
            } | Select-Object -First 1
            if ($null -eq $remClose) { break }
            Click-Element -Hwnd $hwnd -El $remClose -SettleMs 120
        }
        Start-Sleep -Milliseconds 350
        Clear-HoverToTopbar -Hwnd $hwnd -Wr $wr -Scale $scale
        $emptyShot = Save-Shot -Hwnd $hwnd -FileName 'real-empty-tabs-welcome.png' -WaitMs 350
        $elsEmpty = Get-UiaElements -Hwnd $hwnd
        $remainingTabs = @(Find-AllUia -Elements $elsEmpty -Type 'TabItem' -Pattern '.+')
        $editorAreaEls = @($elsEmpty | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 200 * $scale) -and $_.Rect.Top -ge ($wr.Top + 40 * $scale)
        })
        $weirdPrompt = Find-Uia -Elements $editorAreaEls -Type '*' -Pattern 'Open a file to start editing|Double Shift Search|No active file'
        $topLeftBad = $false
        if ($null -ne $weirdPrompt -and $weirdPrompt.Rect.Top -lt ($wr.Top + 180 * $scale) -and $weirdPrompt.Rect.Left -lt ($wr.Left + 620 * $scale)) {
            $topLeftBad = $true
        }
        $welcomeMarker = Find-Uia -Elements $editorAreaEls -Type '*' -Pattern '^(Start|Recent Projects|Open Folder\.\.\.|New File|Welcome)$'
        $remNames = if ($remainingTabs.Count -gt 0) {
            ($remainingTabs | Where-Object { $null -ne $_ } | ForEach-Object { [string]$_.Name }) -join ','
        } else { '' }
        Add-Check -Name 'empty-tabs-zero-tab-items' -Passed ($remainingTabs.Count -eq 0) -Detail "remainingTabs=$($remainingTabs.Count) names=[$remNames]"
        Add-Check -Name 'empty-tabs-no-topleft-prompt' -Passed (-not $topLeftBad) -Detail ("weirdPrompt=" + $(if ($weirdPrompt) { "$($weirdPrompt.Type):'$($weirdPrompt.Name)'@($([Math]::Round($weirdPrompt.Rect.Left,0)),$([Math]::Round($weirdPrompt.Rect.Top,0)))" } else { 'NONE' }))
        Add-Check -Name 'empty-tabs-centered-welcome' -Passed ($null -ne $welcomeMarker -and $emptyShot.Stats.DistinctColors -gt 5) -Detail ("welcomeEl=" + $(if ($welcomeMarker) { "$($welcomeMarker.Type):$($welcomeMarker.Name)" } else { 'NONE' }) + " distinctColors=$($emptyShot.Stats.DistinctColors)")

        # ---- Check 8: Settings (Appearance Mode + Theme Dropdown, LSP, Formatting, Plugins) ----
        $els = Get-UiaElements -Hwnd $hwnd
        $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$' -Exact
        if ($null -eq $settingsBtn) {
            Add-Check -Name 'settings-opened' -Passed $false -Detail 'Settings button not found'
            return
        }
        Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 420
        $elsSet = Wait-Uia -Hwnd $hwnd -TimeoutMs 5000 -Description 'Settings Appearance page' -Predicate {
            param($e)
            $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Settings$' -Exact)
        }
        $closeSetBtn = Find-Uia -Elements $elsSet -Type 'Button' -Pattern '^Close Settings$' -Exact
        Add-Check -Name 'settings-opened' -Passed ($null -ne $closeSetBtn) -Detail 'Settings modal visible'
        $modalTop = if ($null -ne $closeSetBtn -and -not $closeSetBtn.Rect.IsEmpty) { $closeSetBtn.Rect.Bottom } else { $wr.Top + 80 * $scale }
        $modalLeft = $wr.Left + 260 * $scale
        $modalEls = @($elsSet | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Top -ge $modalTop -and $_.Rect.Left -ge $modalLeft -and
            $_.Name -notmatch '^Switch (branch|project) '
        })

        # 8a) Appearance Mode (System / Light / Dark) above orthogonal 6-family Theme Dropdown
        $modeEls = @()
        $modeHits = @()
        foreach ($m in @('System', 'Light', 'Dark')) {
            $mh = Find-Uia -Elements $modalEls -Type '*' -Pattern ("^" + $m + "$") -Exact
            if ($null -eq $mh) {
                $mh = Find-Uia -Elements $modalEls -Type '*' -Pattern ("\b" + $m + "\b")
            }
            if ($null -ne $mh) {
                $modeHits += $m
                $modeEls += $mh
            }
        }
        $themeDd = $modalEls | Where-Object {
            ($_.Type -in @('ComboBox', 'Button')) -and
            $_.Name -match '^(Kode|IntelliJ IDEA|Fleet|Claude|Zed|Obsidian|Color Theme|Theme)' -and
            $_.Rect.Width -gt 40 * $scale -and $_.Rect.Width -lt 460 * $scale -and
            $_.Rect.Height -gt 14 * $scale -and $_.Rect.Height -lt 60 * $scale
        } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
        $modeAboveDd = $false
        if ($modeEls.Count -eq 3 -and $null -ne $themeDd) {
            $modeMaxBottom = ($modeEls | ForEach-Object { $_.Rect.Bottom } | Measure-Object -Maximum).Maximum
            $modeAboveDd = ($themeDd.Rect.Top -ge ($modeMaxBottom - 4 * $scale))
        }
        Add-Check -Name 'settings-appearance-modes' -Passed ($modeHits.Count -eq 3 -and $modeAboveDd) -Detail "modesFound=[$($modeHits -join ',')] aboveThemeDropdown=$modeAboveDd"

        $expectedFamilies = @('Kode', 'IntelliJ IDEA', 'Fleet', 'Claude', 'Zed', 'Obsidian')
        $themeOpts = @()
        $badSuffixOpts = @()
        if ($null -ne $themeDd) {
            # Expand the Theme dropdown BEFORE capturing real-settings-appearance.png.
            Click-Element -Hwnd $hwnd -El $themeDd -SettleMs 320
            $elsDd = Get-UiaElements -Hwnd $hwnd
            $ddRows = @($elsDd | Where-Object {
                ($_.Type -in @('ListItem', 'MenuItem', 'Button')) -and
                -not $_.Rect.IsEmpty -and
                $_.Rect.Top -gt ($themeDd.Rect.Bottom - 2) -and
                $_.Rect.Left -ge ($themeDd.Rect.Left - 24 * $scale) -and
                $_.Rect.Right -le ($themeDd.Rect.Right + 24 * $scale) -and
                $_.Name -notmatch '^(OK|Cancel|Apply|Open JSON)'
            })
            foreach ($tn in $expectedFamilies) {
                $hit = Find-Uia -Elements $ddRows -Type '*' -Pattern ("^" + [regex]::Escape($tn) + "$") -Exact
                if ($null -eq $hit) {
                    $hit = Find-Uia -Elements $ddRows -Type '*' -Pattern ("\b" + [regex]::Escape($tn) + "\b")
                }
                if ($null -ne $hit) {
                    $themeOpts += $tn
                }
            }
            foreach ($row in $ddRows) {
                if ($row.Name -match '\b(Dark|Light)\b') {
                    $badSuffixOpts += $row.Name
                }
            }
        }
        $null = Save-Shot -Hwnd $hwnd -FileName 'real-settings-appearance.png' -WaitMs 260
        Add-Check -Name 'settings-theme-dropdown-families' -Passed ($themeOpts.Count -eq $expectedFamilies.Count -and $badSuffixOpts.Count -eq 0) -Detail "familiesFound=[$($themeOpts -join ',')] expected=[$($expectedFamilies -join ',')] badSuffix=[$($badSuffixOpts -join ',')] trigger=$(if($themeDd){$themeDd.Name}else{'NONE'})"
        if ($null -ne $themeDd) {
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 200
        }

        # Ensure Settings is still open after closing the theme dropdown.
        $elsNav = Get-UiaElements -Hwnd $hwnd
        if ($null -eq (Find-Uia -Elements $elsNav -Type 'Button' -Pattern '^Close Settings$' -Exact)) {
            $sb2 = Find-Uia -Elements $elsNav -Type 'Button' -Pattern '^Settings$' -Exact
            if ($null -ne $sb2) { Click-Element -Hwnd $hwnd -El $sb2 -SettleMs 380 }
            $elsNav = Get-UiaElements -Hwnd $hwnd
        }

        # 8b) Language Servers (LSP OFF by default + language list / install)
        $lspNav = Find-Uia -Elements $elsNav -Type 'ListItem' -Pattern '^Language Servers$|^LSP$'
        if ($null -ne $lspNav) {
            Click-Element -Hwnd $hwnd -El $lspNav -OffsetX 40 -SettleMs 350
            $elsLsp = Get-UiaElements -Hwnd $hwnd
            $lspOff = ($null -ne (Find-Uia -Elements $elsLsp -Type '*' -Pattern 'Disabled|Off|Not started|Not Started'))
            $lspList = @(Find-AllUia -Elements $elsLsp -Type '*' -Pattern 'rust-analyzer|Rust|TypeScript|Python|Go|Install')
            $null = Save-Shot -Hwnd $hwnd -FileName 'real-settings-lsp.png' -WaitMs 260
            Add-Check -Name 'settings-lsp-off-by-default' -Passed $lspOff -Detail "offStatusFound=$lspOff"
            Add-Check -Name 'settings-lsp-language-list' -Passed ($lspList.Count -ge 2) -Detail "listMatches=$($lspList.Count)"
        } else {
            Add-Check -Name 'settings-lsp-off-by-default' -Passed $false -Detail 'Language Servers nav item not found'
        }

        # 8c) Formatting page presence
        $elsNav = Get-UiaElements -Hwnd $hwnd
        $fmtNav = Find-Uia -Elements $elsNav -Type 'ListItem' -Pattern '^Formatting$'
        if ($null -ne $fmtNav) {
            Click-Element -Hwnd $hwnd -El $fmtNav -OffsetX 40 -SettleMs 280
            $elsFmt = Get-UiaElements -Hwnd $hwnd
            $hasFmt = ($null -ne (Find-Uia -Elements $elsFmt -Type '*' -Pattern 'Format|Formatter|Save'))
            Add-Check -Name 'settings-formatting-page' -Passed $hasFmt -Detail "formattingControls=$hasFmt"
        } else {
            Add-Check -Name 'settings-formatting-page' -Passed $false -Detail 'Formatting nav ListItem not found'
        }

        # 8d) Plugins page
        $elsNav = Get-UiaElements -Hwnd $hwnd
        $plugNav = Find-Uia -Elements $elsNav -Type 'ListItem' -Pattern '^Plugins$|^Plugins & About$'
        if ($null -ne $plugNav) {
            Click-Element -Hwnd $hwnd -El $plugNav -OffsetX 40 -SettleMs 320
            $elsPlug = Get-UiaElements -Hwnd $hwnd
            $hasPlug = ($null -ne (Find-Uia -Elements $elsPlug -Type '*' -Pattern 'Plugin|Extension|Auto-Activate'))
            $null = Save-Shot -Hwnd $hwnd -FileName 'real-settings-plugins.png' -WaitMs 260
            Add-Check -Name 'settings-plugins-page' -Passed $hasPlug -Detail "pluginsNav='$($plugNav.Name)' controls=$hasPlug"
        } else {
            Add-Check -Name 'settings-plugins-page' -Passed $false -Detail 'Plugins nav ListItem not found'
        }

        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    }
}

# ==========================================================================
# SESSION 2 (Light): Check 2 (light) — rapid-click Git Log + light capture.
# ==========================================================================
if (-not $DarkOnly) {
    Invoke-KodeSession -Name 'real-light' -ThemeMode 'light' -Body {
        param($hwnd, $wr, $scale, $settingsPath)
        $els = Get-UiaElements -Hwnd $hwnd
        $unavailBoot = Test-HasGitUnavailable -Elements $els
        Add-Check -Name 'light-launch-no-git-unavailable-box' -Passed ($null -eq $unavailBoot) -Detail ("hit=" + $(if ($unavailBoot) { $unavailBoot.Name } else { 'NONE' }))
        Invoke-GitLogStress -Hwnd $hwnd -Wr $wr -Scale $scale -ShotName 'real-git-log-light.png' -ModeTag 'light'
    }
}

# ==========================================================================
# SESSION 3 (Temp 2-sub-repo dirty fixture): proves Explorer 13px font parity
# on Modified/Untracked files and Commit panel multi-repo grouping.
# ==========================================================================
function New-DirtyMultiRepoFixture {
    param([Parameter(Mandatory)][string]$Root)
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    $specs = @(
        @{
            Dir = 'repo-alpha'
            Files = @(
                @{ Name = 'clean_alpha.rs'; Init = "pub fn clean_alpha() -> i32 { 1 }`n"; Mod = $null },
                @{ Name = 'modified_alpha.rs'; Init = "pub fn modified_alpha() -> i32 { 1 }`n"; Mod = "pub fn modified_alpha() -> i32 { 42 }`n" }
            )
            Untracked = @{ Name = 'untracked_alpha.rs'; Body = "pub fn untracked_alpha() {}`n" }
        },
        @{
            Dir = 'repo-beta'
            Files = @(
                @{ Name = 'clean_beta.ts'; Init = "export const cleanBeta = 1;`n"; Mod = $null },
                @{ Name = 'modified_beta.ts'; Init = "export const modifiedBeta = 1;`n"; Mod = "export const modifiedBeta = 99;`n" }
            )
            Untracked = @{ Name = 'untracked_beta.md'; Body = "# Untracked Beta Notes`n" }
        }
    )
    foreach ($s in $specs) {
        $rp = Join-Path $Root $s.Dir
        New-Item -ItemType Directory -Force -Path $rp | Out-Null
        & git -C $rp init -b main | Out-Null
        & git -C $rp config user.name 'Fixture User' | Out-Null
        & git -C $rp config user.email 'fixture@kode.invalid' | Out-Null
        foreach ($f in $s.Files) {
            [System.IO.File]::WriteAllText((Join-Path $rp $f.Name), $f.Init, $script:Utf8NoBom)
        }
        & git -C $rp add -A | Out-Null
        & git -C $rp commit -m "init $($s.Dir)" | Out-Null
        foreach ($f in $s.Files) {
            if ($null -ne $f.Mod) {
                [System.IO.File]::WriteAllText((Join-Path $rp $f.Name), $f.Mod, $script:Utf8NoBom)
            }
        }
        [System.IO.File]::WriteAllText((Join-Path $rp $s.Untracked.Name), $s.Untracked.Body, $script:Utf8NoBom)
    }
}

function Measure-RowTextInkHeight {
    param(
        [Parameter(Mandatory)]$Raw,
        [Parameter(Mandatory)]$Wr,
        [Parameter(Mandatory)]$Item,
        [Parameter(Mandatory)][double]$Scale
    )
    # Sample the filename text band (skipping leading icon & trailing badge).
    $x0 = [int][Math]::Round(($Item.Rect.Left - $Wr.Left) + 28 * $Scale)
    $x1 = [Math]::Min($Raw.Width - 1, [int][Math]::Round(($Item.Rect.Right - $Wr.Left) - 26 * $Scale))
    $y0 = [int][Math]::Round(($Item.Rect.Top - $Wr.Top) + 2 * $Scale)
    $y1 = [Math]::Min($Raw.Height - 1, [int][Math]::Round(($Item.Rect.Bottom - $Wr.Top) - 2 * $Scale))
    if ($x0 -lt 0 -or $y0 -lt 0 -or $x1 -le $x0 -or $y1 -le $y0) { return -1 }
    $bgIdx = ([int][Math]::Round(($y0 + $y1) / 2.0)) * $Raw.Stride + ([Math]::Min($Raw.Width - 1, [Math]::Max(0, $x1 + 4))) * 4
    $bgB = [int]$Raw.Bytes[$bgIdx]; $bgG = [int]$Raw.Bytes[$bgIdx + 1]; $bgR = [int]$Raw.Bytes[$bgIdx + 2]
    $minY = -1; $maxY = -1
    for ($y = $y0; $y -lt $y1; $y++) {
        $rowHits = 0
        for ($x = $x0; $x -lt $x1; $x++) {
            $idx = $y * $Raw.Stride + $x * 4
            $delta = [Math]::Abs([int]$Raw.Bytes[$idx] - $bgB) + [Math]::Abs([int]$Raw.Bytes[$idx + 1] - $bgG) + [Math]::Abs([int]$Raw.Bytes[$idx + 2] - $bgR)
            if ($delta -gt 40) { $rowHits++ }
        }
        if ($rowHits -ge 2) {
            if ($minY -lt 0) { $minY = $y }
            $maxY = $y
        }
    }
    if ($minY -lt 0) { return -1 }
    return ($maxY - $minY + 1)
}

if (-not $SkipDirtyFixture) {
    $fixtureRoot = Join-Path $env:TEMP ('kode-w7-dirty-fixture-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    try {
        New-DirtyMultiRepoFixture -Root $fixtureRoot
        Invoke-KodeSession -Name 'dirty-fixture' -ThemeMode 'dark' -WsPath $fixtureRoot -Body {
            param($hwnd, $wr, $scale, $settingsPath)
            # 1) Expand both sub-repos in Explorer and prove uniform 13px filename size.
            $els = Get-UiaElements -Hwnd $hwnd
            $projBtn = Get-RailButton -Elements $els -Name 'Project'
            if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 250 }
            foreach ($dirName in @('repo-alpha', 'repo-beta')) {
                $elsDir = Get-UiaElements -Hwnd $hwnd
                $row = Find-Uia -Elements $elsDir -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($dirName) + "$") -Exact
                if ($null -ne $row) {
                    Click-Element -Hwnd $hwnd -El $row -OffsetX 45 -SettleMs 260
                    $childPattern = if ($dirName -eq 'repo-alpha') { 'modified_alpha\.rs' } else { 'modified_beta\.ts' }
                    $elsCheck = Wait-Uia -Hwnd $hwnd -TimeoutMs 1500 -Description "Expand $dirName" -Predicate {
                        param($e)
                        $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern $childPattern)
                    }
                    if ($null -eq (Find-Uia -Elements $elsCheck -Type 'TreeItem' -Pattern $childPattern)) {
                        # Fallback in case single click only selected the folder.
                        Click-Element -Hwnd $hwnd -El $row -OffsetX 45 -Double -SettleMs 300
                    }
                }
            }
            Start-Sleep -Milliseconds 350
            Clear-HoverToTopbar -Hwnd $hwnd -Wr $wr -Scale $scale
            $dirtyExpShot = Save-Shot -Hwnd $hwnd -FileName 'real-dirty-explorer-font.png' -WaitMs 300
            $elsExp = Get-UiaElements -Hwnd $hwnd
            $expectedFiles = @('clean_alpha.rs', 'modified_alpha.rs', 'untracked_alpha.rs', 'clean_beta.ts', 'modified_beta.ts', 'untracked_beta.md')
            $inkSummary = New-Object System.Collections.Generic.List[string]
            $alphaHeights = @{}
            $betaHeights = @{}
            foreach ($fn in $expectedFiles) {
                $item = Find-Uia -Elements $elsExp -Type 'TreeItem' -Pattern ("^" + [regex]::Escape($fn) + "$") -Exact
                if ($null -ne $item) {
                    $ih = Measure-RowTextInkHeight -Raw $dirtyExpShot.Raw -Wr $wr -Item $item -Scale $scale
                    $inkSummary.Add("${fn}=${ih}px")
                    if ($ih -gt 0) {
                        if ($fn -like '*_alpha.*') { $alphaHeights[$fn] = $ih }
                        elseif ($fn -like '*_beta.*') { $betaHeights[$fn] = $ih }
                    }
                } else {
                    $inkSummary.Add("${fn}=MISSING")
                }
            }
            $tol = [Math]::Max(2, [int][Math]::Round(1.5 * $scale))
            $groupsChecked = 0
            $fontParityOk = $true
            foreach ($grp in @($alphaHeights, $betaHeights)) {
                if ($grp.Count -ge 2) {
                    $vals = @($grp.Values)
                    $gMin = ($vals | Measure-Object -Minimum).Minimum
                    $gMax = ($vals | Measure-Object -Maximum).Maximum
                    $groupsChecked++
                    if (($gMax - $gMin) -gt $tol) { $fontParityOk = $false }
                }
            }
            if ($groupsChecked -eq 0) { $fontParityOk = $false }
            Add-Check -Name 'dirty-fixture-explorer-font-parity' -Passed $fontParityOk -Detail ("tol=${tol}px groups=$groupsChecked " + ($inkSummary -join ', '))

            # 2) Open Commit panel and prove multi-repo grouping of dirty + untracked files.
            $els = Get-UiaElements -Hwnd $hwnd
            $commitBtn = Get-RailButton -Elements $els -Name 'Commit'
            if ($null -ne $commitBtn) {
                Click-Element -Hwnd $hwnd -El $commitBtn -SettleMs 350
                $elsCm = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'Dirty fixture Commit panel' -Predicate {
                    param($e)
                    ($null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'modified_alpha\.rs|untracked_alpha\.rs')) -and
                    ($null -ne (Find-Uia -Elements $e -Type '*' -Pattern 'modified_beta\.ts|untracked_beta\.md'))
                }
                $unavailCm = Test-HasGitUnavailable -Elements $elsCm
                $leftPane = @($elsCm | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -lt ($wr.Left + 460 * $scale) })
                $hasAlphaRepo = ($null -ne (Find-Uia -Elements $leftPane -Type '*' -Pattern '\brepo-alpha\b'))
                $hasBetaRepo = ($null -ne (Find-Uia -Elements $leftPane -Type '*' -Pattern '\brepo-beta\b'))
                $dirtyHits = @('modified_alpha.rs', 'untracked_alpha.rs', 'modified_beta.ts', 'untracked_beta.md' | Where-Object {
                    $null -ne (Find-Uia -Elements $leftPane -Type '*' -Pattern ([regex]::Escape($_)))
                })
                Clear-HoverToTopbar -Hwnd $hwnd -Wr $wr -Scale $scale
                $null = Save-Shot -Hwnd $hwnd -FileName 'real-dirty-commit-multirepo.png' -WaitMs 320
                Add-Check -Name 'dirty-fixture-commit-no-unavailable' -Passed ($null -eq $unavailCm) -Detail ("hit=" + $(if ($unavailCm) { $unavailCm.Name } else { 'NONE' }))
                Add-Check -Name 'dirty-fixture-commit-multirepo-grouped' -Passed ($hasAlphaRepo -and $hasBetaRepo -and $dirtyHits.Count -eq 4) -Detail "alpha=$hasAlphaRepo beta=$hasBetaRepo dirtyFiles=$($dirtyHits.Count)/4 [$($dirtyHits -join ',')]"
            } else {
                Add-Check -Name 'dirty-fixture-commit-multirepo-grouped' -Passed $false -Detail 'Commit rail button not found'
            }
        }
    } finally {
        Remove-Item -LiteralPath $fixtureRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# ==========================================================================
# Summary & JSON manifest
# ==========================================================================
$failedChecks = @($script:Checks | Where-Object { -not $_.Passed })
$maxRecordedPing = if ($script:Pings.Count -gt 0) {
    ($script:Pings | Measure-Object -Property LatencyMs -Maximum).Maximum
} else { 0 }
$avgRecordedPing = if ($script:Pings.Count -gt 0) {
    [Math]::Round(($script:Pings | Measure-Object -Property LatencyMs -Average).Average, 2)
} else { 0 }
$procsLeft = @(Get-Process -Name 'kode' -ErrorAction SilentlyContinue).Count

$manifest = [pscustomobject]@{
    Timestamp       = [DateTime]::UtcNow.ToString('o')
    Exe             = $resolvedExe
    ExeSha256       = $exeHash
    Workspace       = $resolvedWorkspace
    Renderer        = $Renderer
    PingBudgetMs    = $PingBudgetMs
    MaxPingMs       = $maxRecordedPing
    AvgPingMs       = $avgRecordedPing
    TotalChecks     = $script:Checks.Count
    FailedChecks    = $failedChecks.Count
    KodeProcsLeft   = $procsLeft
    Repos           = $repoSnap
    Checks          = $script:Checks
    Pings           = $script:Pings
    Shots           = $script:Shots
    Notes           = $script:Notes
}
$manifestPath = Join-Path $OutDir 'real-multirepo-manifest.json'
[System.IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)

Write-Host "[SUMMARY] checks=$($script:Checks.Count) failed=$($failedChecks.Count) maxPingMs=$maxRecordedPing avgPingMs=$avgRecordedPing shots=$($script:Shots.Count) KODE_PROCS_LEFT=$procsLeft"
Write-Host "[MANIFEST] $manifestPath"
if ($failedChecks.Count -gt 0) {
    foreach ($f in $failedChecks) {
        Write-Host "[FAIL_ITEM] $($f.Name) :: $($f.Detail)"
    }
    exit 1
}
