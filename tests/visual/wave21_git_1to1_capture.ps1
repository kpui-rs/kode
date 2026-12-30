# @author kongweiguang
# Wave 21 1:1 Git rework visual verification capture script.
# Launches kode.exe directly on the real multi-repo workspace (c:\kong\personal-projects\kpui)
# using an isolated temporary --user-data-dir so personal user settings stay untouched.
# Never modifies or commits tracked repository files; removes any temporary scratch file in finally.
#
# Captures 4 comparison views per locale:
#   1. w21-ref1-commit-<tag>.png         (Left Commit panel: multi-repo tree + tall composer)
#   2. w21-ref2-gitlog-diff-<tag>.png    (Grouped branches + live Side-by-Side Diff tab)
#   3. w21-ref3-gitlog-selected-<tag>.png (Per-repo branches + commit selected + Changed Files + Details + Diff)
#   4. w21-ref4-branch-popup-<tag>.png   (Topbar Branch/Git popup w/ actions + color-badged repos)
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$Workspace = 'C:\kong\personal-projects\kpui',
    [string]$OutDir = '',
    [ValidateSet('zh-CN', 'en-US')][string]$Locale = 'zh-CN',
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
if (-not (Test-Path -LiteralPath $Workspace)) { throw "workspace not found: $Workspace" }

$tag = if ($Locale -eq 'zh-CN') { 'zh' } else { 'en' }
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w21-git-' + $tag + '-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W21CapNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W21CapNative {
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

$script:Shots = New-Object System.Collections.Generic.List[object]
$script:Pings = New-Object System.Collections.Generic.List[object]
$script:RuntimeLogLines = New-Object System.Collections.Generic.List[string]
$script:Checks = New-Object System.Collections.Generic.List[object]

# Pure-ASCII CJK labels for zh-CN selectors
$lblCommitZh = "" + [char]0x63D0 + [char]0x4EA4
$lblLogZh = "" + [char]0x65E5 + [char]0x5FD7
$lblGroupRepoZh = "" + [char]0x6309 + [char]0x4ED3 + [char]0x5E93 + [char]0x5206 + [char]0x7EC4
$lblShowDiffZh = "" + [char]0x663E + [char]0x793A + [char]0x5DEE + [char]0x5F02
$lblDiffZh = "" + [char]0x5DEE + [char]0x5F02
$lblMainMenuZh = "" + [char]0x4E3B + [char]0x83DC + [char]0x5355
$lblSwitchBranchZh = "" + [char]0x5207 + [char]0x6362 + [char]0x5206 + [char]0x652F
$lblFilterBranchesZh = "" + [char]0x7B5B + [char]0x9009 + [char]0x5206 + [char]0x652F
$lblBranchSearchZh = "" + [char]0x641C + [char]0x7D22 + [char]0x5206 + [char]0x652F + [char]0x3001 + [char]0x64CD + [char]0x4F5C + [char]0x3001 + [char]0x4ED3 + [char]0x5E93
$lblAuthorZh = "" + [char]0x4F5C + [char]0x8005
$lblParentZh = "" + [char]0x7236 + [char]0x63D0 + [char]0x4EA4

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
    $ok = [W21CapNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    if (-not $alive) { throw "WINDOW_HUNG at $Label" }
    return $ms
}

function Save-Shot {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$FileName, [int]$WaitMs = 340)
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
        Start-Sleep -Milliseconds 160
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

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [int]$SettleMs = 240)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W21CapNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W21CapNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W21CapNative]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W21CapNative]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W21CapNative]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W21CapNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W21CapNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W21CapNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 220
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

function Find-DiffTab {
    param([AllowEmptyCollection()][object[]]$Elements, [Parameter(Mandatory)]$WinRect, [double]$Scale)
    if ($null -eq $Elements -or $Elements.Count -eq 0) { return $null }
    $diffTabPat = '^(Diff|' + $lblDiffZh + ')\b|^Diff\s|^' + $lblDiffZh
    return ($Elements | Where-Object {
        $_.Type -eq 'TabItem' -and
        $_.Rect.Top -gt ($WinRect.Top + 32 * $Scale) -and
        $_.Rect.Top -lt ($WinRect.Top + 110 * $Scale) -and
        $_.Name -match $diffTabPat
    } | Select-Object -First 1)
}

function Test-HeadOnRow1 {
    param(
        [AllowEmptyCollection()][object[]]$Elements,
        [Parameter(Mandatory)]$WinRect,
        [double]$Scale,
        [int]$WinWidth,
        [int]$WinHeight
    )
    if ($null -eq $Elements -or $Elements.Count -eq 0) { return [pscustomobject]@{ Checked = $false; OnRow1 = $false; Detail = 'no-elements' } }
    $minX = $WinRect.Left + 240 * $Scale
    $maxX = $WinRect.Left + ($WinWidth - 360) * $Scale
    $minY = $WinRect.Top + ($WinHeight - 280) * $Scale
    $maxY = $WinRect.Top + ($WinHeight - 24) * $Scale
    # Skip the Git Log filter/column header bar by requiring a commit date stamp on real rows
    $rows = @($Elements | Where-Object {
        $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
        $_.Rect.Left -gt $minX -and
        $_.Rect.Left -lt $maxX -and
        $_.Rect.Top -gt $minY -and
        $_.Rect.Top -lt $maxY -and
        $_.Name -match '\d{4}-\d{2}-\d{2}'
    } | Sort-Object { $_.Rect.Top })
    $headEl = $Elements | Where-Object {
        $_.Rect.Left -gt $minX -and
        $_.Rect.Left -lt $maxX -and
        $_.Rect.Top -gt $minY -and
        $_.Rect.Top -lt $maxY -and
        $_.Name -match '\bHEAD\b' -and
        $_.Name -match '\d{4}-\d{2}-\d{2}'
    } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
    if ($rows.Count -eq 0 -or $null -eq $headEl) {
        return [pscustomobject]@{ Checked = $false; OnRow1 = $false; Detail = "rows=$($rows.Count) headFound=$($null -ne $headEl)" }
    }
    $row1Top = $rows[0].Rect.Top
    $delta = [Math]::Abs($headEl.Rect.Top - $row1Top)
    $onRow1 = ($delta -le (14 * $Scale))
    return [pscustomobject]@{
        Checked = $true
        OnRow1  = $onRow1
        Detail  = "headTop=$([int]$headEl.Rect.Top) row1Top=$([int]$row1Top) deltaPx=$([int]$delta) head=$($headEl.Name)"
    }
}

function Open-ChangedFileDiff {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$WinRect,
        [double]$Scale,
        [int]$WinWidth,
        [int]$WinHeight
    )
    $rightMinX = $WinRect.Left + ($WinWidth - 460) * $Scale
    $bottomMinY = $WinRect.Top + ($WinHeight - 360) * $Scale
    $filePat = '\.(rs|md|toml|ps1|json|jsonc|txt|yaml|yml)$'
    $showDiffPat = '^Show Diff$|^' + $lblShowDiffZh + '$'
    $detailsPat = '^(Author|Parent)\b|^(' + $lblAuthorZh + '|' + $lblParentZh + ')'

    $elsRight = Wait-Uia -Hwnd $Hwnd -TimeoutMs 6000 -Description 'Git Log changed files loaded' -Predicate {
        param($e)
        $null -ne ($e | Where-Object {
            $_.Type -eq 'Button' -and
            $_.Rect.Left -gt $rightMinX -and
            $_.Rect.Top -gt $bottomMinY -and
            ($_.Name -match $filePat -or $_.Name -match $showDiffPat)
        } | Select-Object -First 1)
    }

    $showDiffBtn = $elsRight | Where-Object {
        $_.Type -eq 'Button' -and
        $_.Rect.Left -gt $rightMinX -and
        $_.Rect.Top -gt $bottomMinY -and
        $_.Name -match $showDiffPat
    } | Select-Object -First 1

    # Compute the unoccluded Changed Files viewport above the bottom Commit Details pane
    $toolbarBottom = if ($null -ne $showDiffBtn) { $showDiffBtn.Rect.Bottom + 2 * $Scale } else { $bottomMinY }
    $detailsTopEl = $elsRight | Where-Object {
        $_.Rect.Left -gt $rightMinX -and
        $_.Rect.Top -gt ($toolbarBottom + 20 * $Scale) -and
        $_.Name -match $detailsPat
    } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
    $visibleMaxY = if ($null -ne $detailsTopEl) {
        $detailsTopEl.Rect.Top - 26 * $Scale
    } else {
        $WinRect.Top + ($WinHeight - 135) * $Scale
    }

    $candidates = @($elsRight | Where-Object {
        $_.Type -eq 'Button' -and
        $_.Rect.Left -gt $rightMinX -and
        $_.Rect.Top -gt $toolbarBottom -and
        $_.Rect.Bottom -lt $visibleMaxY -and
        $_.Rect.Height -gt 0 -and
        $_.Name -match $filePat
    })

    $picked = $candidates | Where-Object { $_.Name -match '\.rs$' } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
    if ($null -eq $picked) {
        $picked = $candidates | Where-Object { $_.Name -match 'README\.md$' } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
    }
    if ($null -eq $picked) {
        $picked = $candidates | Sort-Object { $_.Rect.Top } | Select-Object -First 1
    }

    $clicked = ''
    $diffTab = $null
    if ($null -ne $picked) {
        $clicked = $picked.Name
        Click-Element -Hwnd $Hwnd -El $picked -SettleMs 750
        $elsAfterPick = Wait-Uia -Hwnd $Hwnd -TimeoutMs 2500 -Description 'Side-by-Side Diff tab visible (file click)' -Predicate {
            param($e) $null -ne (Find-DiffTab -Elements $e -WinRect $WinRect -Scale $Scale)
        }
        $diffTab = Find-DiffTab -Elements $elsAfterPick -WinRect $WinRect -Scale $Scale
    }

    # Fallback: click the Show Diff mini-toolbar button when no unoccluded row existed or click missed
    if ($null -eq $diffTab -and $null -ne $showDiffBtn) {
        $clicked = if ($clicked -eq '') { $showDiffBtn.Name } else { "$clicked -> $($showDiffBtn.Name)" }
        Click-Element -Hwnd $Hwnd -El $showDiffBtn -SettleMs 750
        $elsAfterBtn = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'Side-by-Side Diff tab visible (Show Diff button)' -Predicate {
            param($e) $null -ne (Find-DiffTab -Elements $e -WinRect $WinRect -Scale $Scale)
        }
        $diffTab = Find-DiffTab -Elements $elsAfterBtn -WinRect $WinRect -Scale $Scale
    }

    return [pscustomobject]@{
        Clicked     = $clicked
        DiffTab     = if ($null -ne $diffTab) { $diffTab.Name } else { '' }
        DiffOpen    = ($null -ne $diffTab)
        VisibleMaxY = [int]$visibleMaxY
        Unoccluded  = $candidates.Count
    }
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

$prof = Join-Path $env:TEMP ('kode-w21-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$scratchFile = Join-Path $Workspace 'code\kode\.w21_untracked_demo.tmp'
$createdScratch = $false
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash locale=$Locale size=${Width}x${Height} out=$OutDir"

try {
    New-Item -ItemType Directory -Force -Path $prof, $rec | Out-Null
    # Create one harmless untracked scratch file only if kode repo is completely clean
    $kodeStatus = (& git -C (Join-Path $Workspace 'code\kode') status --short 2>$null | Out-String).Trim()
    if ([string]::IsNullOrWhiteSpace($kodeStatus) -and -not (Test-Path -LiteralPath $scratchFile)) {
        [System.IO.File]::WriteAllText($scratchFile, "w21 temporary untracked preview file`n", $script:Utf8NoBom)
        $createdScratch = $true
    }
    $settings = @"
{
  "workbench.themeId": "kode-dark",
  "workbench.theme": "dark",
  "workbench.locale": "$Locale",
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
"@
    [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $settings, $script:Utf8NoBom)
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
    $pidVal = Start-IsolatedKode -UserDataDir $prof -Ws $Workspace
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
    Start-Sleep -Milliseconds 2200
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)

    # ===== 1. Ref 1: Left Commit Panel (multi-repo tree + tall composer) =====
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $commitPat = '^Commit$|^' + $lblCommitZh + '$'
    $commitRail = $els | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match $commitPat -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $commitRail) { Click-Element -Hwnd $hwnd -El $commitRail -SettleMs 900 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x30 -Alt; Start-Sleep -Milliseconds 900 }
    Start-Sleep -Milliseconds 800
    $p1 = Ping-Window -Hwnd $hwnd -Label 'ref1-commit' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName "w21-ref1-commit-$tag.png" -WaitMs 350)
    Add-Check -Name "w21-ref1-commit-$tag" -Passed ($null -ne $commitRail -and $p1 -le 50) -Detail "commitRail=$($null -ne $commitRail) pingMs=$p1"

    # ===== 2. Ref 2: Grouped Branches + Live Side-by-Side Diff Tab =====
    $els2 = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = $els2 | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Git$|^Git Log$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 1000 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt; Start-Sleep -Milliseconds 1000 }
    $logPat = '^Log$|^' + $lblLogZh + '$'
    $elsLog = Wait-Uia -Hwnd $hwnd -TimeoutMs 10000 -Description 'Git Log dock visible' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match $logPat -or $_.Name -match 'kpui-docs|\.github' } | Select-Object -First 1)
    }
    $logTab = $elsLog | Where-Object { $_.Type -in @('Button', 'TabItem') -and $_.Name -match $logPat -and $_.Rect.Top -gt ($wr.Top + 300 * $scale) } | Select-Object -First 1
    if ($null -ne $logTab) { Click-Element -Hwnd $hwnd -El $logTab -SettleMs 700 }
    # Select top commit row if Changed Files pane is not yet populated
    $elsLog2 = @(Get-UiaElements -Hwnd $hwnd)
    $hasRightFile = $null -ne ($elsLog2 | Where-Object {
        $_.Type -eq 'Button' -and
        $_.Rect.Left -gt ($wr.Left + ($Width - 460) * $scale) -and
        $_.Rect.Top -gt ($wr.Top + ($Height - 360) * $scale) -and
        $_.Name -match '\.(rs|md|toml|ps1|json|jsonc|txt|yaml|yml)$'
    } | Select-Object -First 1)
    if (-not $hasRightFile) {
        $initCommit = $elsLog2 | Where-Object {
            $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
            $_.Rect.Left -gt ($wr.Left + 240 * $scale) -and
            $_.Rect.Left -lt ($wr.Left + ($Width - 360) * $scale) -and
            $_.Rect.Top -gt ($wr.Top + ($Height - 280) * $scale) -and
            $_.Name -match '\d{4}-\d{2}-\d{2}'
        } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
        if ($null -ne $initCommit) { Click-Element -Hwnd $hwnd -El $initCommit -SettleMs 700 }
    }
    $diff2 = Open-ChangedFileDiff -Hwnd $hwnd -WinRect $wr -Scale $scale -WinWidth $Width -WinHeight $Height
    Start-Sleep -Milliseconds 600
    $elsHead = @(Get-UiaElements -Hwnd $hwnd)
    $headCheck = Test-HeadOnRow1 -Elements $elsHead -WinRect $wr -Scale $scale -WinWidth $Width -WinHeight $Height
    $headOk = (-not $headCheck.Checked) -or $headCheck.OnRow1
    $p2 = Ping-Window -Hwnd $hwnd -Label 'ref2-gitlog-diff' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName "w21-ref2-gitlog-diff-$tag.png" -WaitMs 350)
    Add-Check -Name "w21-ref2-gitlog-diff-$tag" -Passed ($p2 -le 50 -and $diff2.DiffOpen -and $headOk) -Detail "gitBtn=$($null -ne $gitBtn) logTab=$($null -ne $logTab) unocc=$($diff2.Unoccluded) maxY=$($diff2.VisibleMaxY) diffFile=$($diff2.Clicked) diffTab=$($diff2.DiffTab) headOnRow1=$($headCheck.OnRow1) [$($headCheck.Detail)] pingMs=$p2"

    # ===== 3. Ref 3: Git Log per-repo toggle + commit selected (Changed Files + Details + Diff) =====
    $els3 = @(Get-UiaElements -Hwnd $hwnd)
    $groupPat = 'Group by Repo|Group by Repository|' + $lblGroupRepoZh
    $groupBtn = $els3 | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match $groupPat -and $_.Rect.Top -gt ($wr.Top + 320 * $scale) } | Select-Object -First 1
    if ($null -ne $groupBtn) { Click-Element -Hwnd $hwnd -El $groupBtn -SettleMs 480 }
    # Wait for commit rows to settle (skip Loading commit history state)
    $els3After = Wait-Uia -Hwnd $hwnd -TimeoutMs 8000 -Description 'Git Log commit rows settled after group toggle' -Predicate {
        param($e)
        $loading = $null -ne ($e | Where-Object { $_.Name -match 'Loading commit history' } | Select-Object -First 1)
        $hasCommit = $null -ne ($e | Where-Object {
            $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
            $_.Rect.Left -gt ($wr.Left + 240 * $scale) -and
            $_.Rect.Left -lt ($wr.Left + ($Width - 360) * $scale) -and
            $_.Rect.Top -gt ($wr.Top + ($Height - 280) * $scale) -and
            $_.Name -match '\d{4}-\d{2}-\d{2}'
        } | Select-Object -First 1)
        (-not $loading) -and $hasCommit
    }
    # Click first visible real commit row in center graph/table column
    $commitRow = $els3After | Where-Object {
        $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
        $_.Rect.Left -gt ($wr.Left + 240 * $scale) -and
        $_.Rect.Left -lt ($wr.Left + ($Width - 360) * $scale) -and
        $_.Rect.Top -gt ($wr.Top + ($Height - 280) * $scale) -and
        $_.Name -match '\d{4}-\d{2}-\d{2}'
    } | Sort-Object { $_.Rect.Top } | Select-Object -First 1
    if ($null -ne $commitRow) {
        Click-Element -Hwnd $hwnd -El $commitRow -SettleMs 650
    } else {
        # Fallback click in upper-center commit list region
        Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.45) * $scale) -ScreenY ($wr.Top + ($Height - 210) * $scale) -SettleMs 650
    }
    $els3Check = @(Get-UiaElements -Hwnd $hwnd)
    $diffTab3 = Find-DiffTab -Elements $els3Check -WinRect $wr -Scale $scale
    if ($null -eq $diffTab3) {
        $diff3 = Open-ChangedFileDiff -Hwnd $hwnd -WinRect $wr -Scale $scale -WinWidth $Width -WinHeight $Height
        $diff3Open = $diff3.DiffOpen
        $diff3Tab = $diff3.DiffTab
    } else {
        $diff3Open = $true
        $diff3Tab = $diffTab3.Name
    }
    $p3 = Ping-Window -Hwnd $hwnd -Label 'ref3-gitlog-selected' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName "w21-ref3-gitlog-selected-$tag.png" -WaitMs 350)
    Add-Check -Name "w21-ref3-gitlog-selected-$tag" -Passed ($p3 -le 50 -and $diff3Open) -Detail "groupBtn=$($null -ne $groupBtn) commitRow=$($null -ne $commitRow) diffOpen=$diff3Open diffTab=$diff3Tab pingMs=$p3"

    # ===== 4. Ref 4: Topbar Branch / Git Popup (never click Main Menu / File menu) =====
    $els4 = @(Get-UiaElements -Hwnd $hwnd)
    $menuExcludePat = '^(Main Menu|File|Edit|View|Navigate|Git|Tools|Help|' + $lblMainMenuZh + ')$'
    $branchExactPat = '^(Switch branch|' + $lblSwitchBranchZh + ')\b|^main$'
    $branchCandidates = @($els4 | Where-Object {
        $_.Type -eq 'Button' -and
        $_.Rect.Top -lt ($wr.Top + 48 * $scale) -and
        $_.Rect.Left -gt ($wr.Left + 80 * $scale) -and
        $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and
        $_.Name -notmatch $menuExcludePat
    })
    $branchBtn = $branchCandidates | Where-Object { $_.Name -match $branchExactPat } | Select-Object -First 1
    if ($null -eq $branchBtn) {
        $branchBtn = $branchCandidates | Where-Object { $_.Name -match '\bmain\b' } | Select-Object -First 1
    }
    $branchBtnName = if ($null -ne $branchBtn) { $branchBtn.Name } else { '' }
    if ($null -ne $branchBtn) { Click-Element -Hwnd $hwnd -El $branchBtn -SettleMs 480 }
    $popupPat = 'Search branches, actions, repositories|' + $lblBranchSearchZh + '|^Filter branches$|^' + $lblFilterBranchesZh + '$'
    $elsPopup = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Branch popup visible' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match $popupPat } | Select-Object -First 1)
    }
    $popupHit = $elsPopup | Where-Object { $_.Name -match $popupPat } | Select-Object -First 1
    $branchPopupVisible = ($null -ne $popupHit)
    $p4 = Ping-Window -Hwnd $hwnd -Label 'ref4-branch-popup' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName "w21-ref4-branch-popup-$tag.png" -WaitMs 350)
    Add-Check -Name "w21-ref4-branch-popup-$tag" -Passed ($null -ne $branchBtn -and $branchPopupVisible -and $p4 -le 50) -Detail "branchBtn=$($null -ne $branchBtn) btnName=$branchBtnName popupVisible=$branchPopupVisible pingMs=$p4"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
} finally {
    if ($pidVal -gt 0) { Stop-OwnProcessTree -ProcessId $pidVal }
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    if ($createdScratch -and (Test-Path -LiteralPath $scratchFile)) {
        Remove-Item -LiteralPath $scratchFile -Force -ErrorAction SilentlyContinue
    }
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
        Workspace       = $Workspace
        Locale          = $Locale
        Size            = "${Width}x${Height}"
        TotalChecks     = $script:Checks.Count
        FailedChecks    = $failedCount
        MaxPingMs       = $maxPing
        RuntimeLogLines = $script:RuntimeLogLines.ToArray()
        Checks          = $script:Checks.ToArray()
        Pings           = $script:Pings.ToArray()
        Shots           = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir "wave21-git-capture-$tag-manifest.json"
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    if (Test-Path -LiteralPath $prof) { Remove-Item -LiteralPath $prof -Recurse -Force -ErrorAction SilentlyContinue }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
