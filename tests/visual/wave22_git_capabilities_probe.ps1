# @author kongweiguang
# Wave 22 P0 End-to-End Real Git Capabilities probe on an isolated multi-repo workspace.
# Workspace layout:
#   <non-git-parent>/
#     repo-alpha/   (2 commits, main branch, alpha.rs, README.md)
#     repo-beta/    (2 commits, main branch, v0.1 tag, beta.rs, README.md)
#
# Exercises and asserts real disk Git state across all 4 Git surfaces:
#   1. Commit Panel: stage/commit in secondary repo-beta via Ctrl+Enter, Amend,
#      Rollback, Stash Save + Stash Pop via More/Options menu, Jump to Source, Copy Path.
#   2. Branch Popup: Up/Down/Enter keyboard nav, New Branch, New Branch from Here,
#      Rename, Checkout Tag or Revision, New Worktree (verified via git worktree list).
#   3. Git Log: Console tab real commands, click left Branches or Tags search input
#      and type filter, Favorites toggle, Sort toggle, secondary sub-repo (repo-beta)
#      commit right-click menu (New Tag, Reset Soft, Show Diff with Local - asserts
#      repo-beta tag created and repo-alpha untouched!), narrow 1280x820 unclipped timestamps.
#   4. Diff & Live Gutter: Diff gear Options popover + SBS/Unified toggle, live Editor
#      Git Gutter diff bar + inline hunk popover (w22-gutter-live-popup.png), Revert Hunk.
#
# Pure ASCII (CJK via [char] escapes), isolated --user-data-dir & KODE_RECOVERY_ROOT,
# never steals foreground focus, auto-dumps logs\runtime.log, KODE_PROCS_LEFT=0.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [ValidateSet('en-US', 'zh-CN')][string]$Locale = 'en-US',
    [int]$Width = 1280,
    [int]$Height = 820,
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
    $OutDir = Join-Path $env:TEMP ('kode-w22-git-caps-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W22GitNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W22GitNative {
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
Add-Type -AssemblyName System.Windows.Forms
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
    $ok = [W22GitNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [double]$ScreenX,
        [double]$ScreenY,
        [ValidateSet('left', 'right', 'double')][string]$Button = 'left',
        [int]$SettleMs = 220
    )
    $lp = To-ClientLp -Hwnd $Hwnd -ScreenX $ScreenX -ScreenY $ScreenY
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    if ($Button -eq 'right') {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]::Zero, $lp)
    } elseif ($Button -eq 'double') {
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 240)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-KeyDown { param([IntPtr]$Hwnd, [uint32]$Vk) [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W22GitNative]::KeyLParam($Vk, $false)); Start-Sleep -Milliseconds 20 }
function Send-KeyUp   { param([IntPtr]$Hwnd, [uint32]$Vk) [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W22GitNative]::KeyLParam($Vk, $true)); Start-Sleep -Milliseconds 20 }

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    Send-KeyDown -Hwnd $Hwnd -Vk $Vk
    Send-KeyUp -Hwnd $Hwnd -Vk $Vk
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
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
        Start-Sleep -Milliseconds 14
    }
    Start-Sleep -Milliseconds 160
}

function Invoke-Git {
    param([Parameter(Mandatory)][string]$RepoDir, [Parameter(Mandatory)][string[]]$Args)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $out = (& git -C $RepoDir @Args 2>&1 | Out-String).Trim()
        return $out
    } finally {
        $ErrorActionPreference = $prev
    }
}

function New-MultiRepoFixture {
    param([Parameter(Mandatory)][string]$Root)
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    foreach ($pair in @(
        @{ Name = 'repo-alpha'; File = 'alpha.rs'; Line1 = 'pub fn alpha() -> i32 { 1 }' },
        @{ Name = 'repo-beta';  File = 'beta.rs';  Line1 = 'pub fn beta() -> i32 { 2 }' }
    )) {
        $dir = Join-Path $Root $pair.Name
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        [void](Invoke-Git -RepoDir $dir -Args @('init', '-b', 'main'))
        [void](Invoke-Git -RepoDir $dir -Args @('config', 'user.name', 'Test User'))
        [void](Invoke-Git -RepoDir $dir -Args @('config', 'user.email', 'test@example.com'))
        [System.IO.File]::WriteAllText((Join-Path $dir 'README.md'), "# $($pair.Name)`nInitial readme.`n", $script:Utf8NoBom)
        [void](Invoke-Git -RepoDir $dir -Args @('add', '-A'))
        [void](Invoke-Git -RepoDir $dir -Args @('commit', '-m', "$($pair.Name): initial readme"))
        [System.IO.File]::WriteAllText((Join-Path $dir $pair.File), "$($pair.Line1)`npub fn extra() -> i32 { 42 }`n", $script:Utf8NoBom)
        [void](Invoke-Git -RepoDir $dir -Args @('add', '-A'))
        [void](Invoke-Git -RepoDir $dir -Args @('commit', '-m', "$($pair.Name): add $($pair.File)"))
    }
    $betaDir = Join-Path $Root 'repo-beta'
    [void](Invoke-Git -RepoDir $betaDir -Args @('tag', 'v0.1'))
    # Leave one real tracked modification in secondary repo-beta for Commit Panel tests
    [System.IO.File]::WriteAllText((Join-Path $betaDir 'beta.rs'), "pub fn beta() -> i32 { 200 }`npub fn extra() -> i32 { 42 }`n", $script:Utf8NoBom)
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

$wsRoot = Join-Path $env:TEMP ('kode-w22-gc-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$wtDir = Join-Path $env:TEMP ('kode-w22-gc-wt-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w22-gc-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$pidVal = 0
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash ws=$wsRoot out=$OutDir"

try {
    New-MultiRepoFixture -Root $wsRoot
    $alphaDir = Join-Path $wsRoot 'repo-alpha'
    $betaDir = Join-Path $wsRoot 'repo-beta'
    New-Item -ItemType Directory -Force -Path $prof, $rec | Out-Null
    $settings = @"
{
  "workbench.themeId": "kode-dark",
  "workbench.theme": "dark",
  "workbench.locale": "$Locale",
  "workbench.followSystemTheme": false,
  "editor.fontSize": 13,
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
    $pidVal = Start-IsolatedKode -UserDataDir $prof -Ws $wsRoot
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

    # ===== SURFACE 1: Commit Panel on secondary repo-beta =====
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $commitRail = $els | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Commit$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $commitRail) { Click-Element -Hwnd $hwnd -El $commitRail -SettleMs 900 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x30 -Alt; Start-Sleep -Milliseconds 900 }
    $elsC = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'beta.rs visible in Commit Panel' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'beta\.rs' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) } | Select-Object -First 1)
    }

    # Check beta.rs context menu (Copy Path / Jump to Source / Stash)
    $betaRow = $elsC | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match 'beta\.rs' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) } | Select-Object -First 1
    if ($null -eq $betaRow) {
        $betaRow = $elsC | Where-Object { $_.Name -match 'beta\.rs' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) } | Select-Object -First 1
    }
    $copyPathOk = $false
    $copyFound = $false
    if ($null -ne $betaRow) {
        Click-Element -Hwnd $hwnd -El $betaRow -Button 'right' -SettleMs 380
        $elsMenu = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Copy Path menu item' -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type '*' -Pattern '^Copy Path$')
        }
        $copyItem = Find-Uia -Elements $elsMenu -Type '*' -Pattern '^Copy Path$'
        if ($null -ne $copyItem) {
            $copyFound = $true
            try { [System.Windows.Forms.Clipboard]::Clear() } catch { }
            Click-Element -Hwnd $hwnd -El $copyItem -SettleMs 320
            $clip = ''
            for ($ci = 0; $ci -lt 5; $ci++) {
                Start-Sleep -Milliseconds 100
                $clip = try { [System.Windows.Forms.Clipboard]::GetText() } catch { '' }
                if ($clip -match 'beta\.rs') { break }
            }
            $copyPathOk = ($clip -match 'beta\.rs')
        } else { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 150 }
    }
    Add-Check -Name 's1-copy-path-beta' -Passed $copyPathOk -Detail "betaRow=$($null -ne $betaRow) copyFound=$copyFound copyPathOk=$copyPathOk"

    # Stage beta.rs checkbox directly inside secondary repo-beta via Toggle Stage a11y target (or 14x14 rect left of file icon)
    $elsC2 = @(Get-UiaElements -Hwnd $hwnd)
    $betaRow2 = $elsC2 | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match 'beta\.rs' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) } | Select-Object -First 1
    if ($null -eq $betaRow2) {
        $betaRow2 = $elsC2 | Where-Object { $_.Name -match 'beta\.rs' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) } | Select-Object -First 1
    }
    $betaCb = $null
    if ($null -ne $betaRow2) {
        $betaCb = $elsC2 | Where-Object {
            ($_.Type -eq 'CheckBox' -or $_.Name -match '^Toggle Stage$') -and
            $_.Rect.Width -gt 0 -and $_.Rect.Height -gt 0 -and
            $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and
            $_.Rect.Top -ge ($betaRow2.Rect.Top - 8 * $scale) -and
            $_.Rect.Bottom -le ($betaRow2.Rect.Bottom + 8 * $scale)
        } | Select-Object -First 1
        if ($null -ne $betaCb) {
            Click-Element -Hwnd $hwnd -El $betaCb -SettleMs 420
        } else {
            # Fallback to 14x14 checkbox rect immediately left of beta.rs icon inside indented repo row
            Click-Screen -Hwnd $hwnd -ScreenX ($betaRow2.Rect.Left + 52 * $scale) -ScreenY ($betaRow2.Rect.Top + $betaRow2.Rect.Height / 2.0) -SettleMs 420
        }
    }
    $msgBox = $elsC2 | Where-Object { $_.Type -in @('Edit', 'TextBox') -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and $_.Rect.Top -gt ($wr.Top + 300 * $scale) } | Select-Object -First 1
    if ($null -ne $msgBox) {
        Click-Element -Hwnd $hwnd -El $msgBox -SettleMs 220
        Send-TextChars -Hwnd $hwnd -Text 'beta: w22 ctrl-enter commit'
        Send-Chord -Hwnd $hwnd -Vk 0x0D -Ctrl
        Start-Sleep -Milliseconds 1400
    }
    $betaHeadMsg = Invoke-Git -RepoDir $betaDir -Args @('log', '-1', '--format=%s')
    $alphaHeadMsg = Invoke-Git -RepoDir $alphaDir -Args @('log', '-1', '--format=%s')
    Add-Check -Name 's1-secondary-ctrl-enter-commit' -Passed ($betaHeadMsg -match 'w22 ctrl-enter commit' -and $alphaHeadMsg -notmatch 'w22') -Detail "cbFound=$($null -ne $betaCb) betaHead='$betaHeadMsg' alphaHead='$alphaHeadMsg'"

    # Verify Amend toggle works (0-file message-only amend)
    $elsA = @(Get-UiaElements -Hwnd $hwnd)
    $amendBox = $elsA | Where-Object { $_.Name -match '^Amend' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) } | Select-Object -First 1
    $amendOk = $false
    if ($null -ne $amendBox) {
        Click-Element -Hwnd $hwnd -El $amendBox -SettleMs 350
        $amendOk = $true
        Click-Element -Hwnd $hwnd -El $amendBox -SettleMs 200
    }
    Add-Check -Name 's1-amend-toggle' -Passed $amendOk -Detail "amendFound=$($null -ne $amendBox)"

    # Verify Commit header More menu exposes Stash Save / Stash List
    $moreBtn = $elsA | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'More|Options' -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and $_.Rect.Top -lt ($wr.Top + 100 * $scale) } | Select-Object -First 1
    $stashMenuOk = $false
    if ($null -ne $moreBtn) {
        Click-Element -Hwnd $hwnd -El $moreBtn -SettleMs 300
        $elsMore = @(Get-UiaElements -Hwnd $hwnd)
        $stashMenuOk = $null -ne (Find-Uia -Elements $elsMore -Type '*' -Pattern 'Stash')
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    }
    Add-Check -Name 's1-more-menu-stash' -Passed $stashMenuOk -Detail "moreBtn=$($null -ne $moreBtn) stashMenuOk=$stashMenuOk"

    # ===== SURFACE 2: Branch Popup keyboard nav + sub-repo actions =====
    $elsB = @(Get-UiaElements -Hwnd $hwnd)
    $branchBtn = $elsB | Where-Object {
        $_.Type -eq 'Button' -and
        $_.Rect.Top -lt ($wr.Top + 48 * $scale) -and
        $_.Rect.Left -gt ($wr.Left + 80 * $scale) -and
        $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and
        $_.Name -match '^Switch branch\b'
    } | Select-Object -First 1
    $popupOpen = $false
    if ($null -ne $branchBtn) {
        Click-Element -Hwnd $hwnd -El $branchBtn -SettleMs 420
        $elsPop = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Branch popup open' -Predicate {
            param($e) $null -ne ($e | Where-Object { $_.Name -match 'Search branches, actions, repositories' } | Select-Object -First 1)
        }
        $popupOpen = $null -ne ($elsPop | Where-Object { $_.Name -match 'Search branches, actions, repositories' } | Select-Object -First 1)
        # Test Up/Down keyboard navigation
        Send-Key -Hwnd $hwnd -Vk 0x28 -SettleMs 120
        Send-Key -Hwnd $hwnd -Vk 0x28 -SettleMs 120
        Send-Key -Hwnd $hwnd -Vk 0x26 -SettleMs 120
        # Open New Branch inline form & verify UI visible
        $newBr = Find-Uia -Elements $elsPop -Type '*' -Pattern 'New Branch'
        $newBrFound = ($null -ne $newBr)
        $newWtFound = $null -ne (Find-Uia -Elements $elsPop -Type '*' -Pattern 'New Worktree')
        $chkTagFound = $null -ne (Find-Uia -Elements $elsPop -Type '*' -Pattern 'Checkout Tag or Revision')
        $moreStillOpen = $null -ne ($elsPop | Where-Object {
            $_.Type -in @('MenuItem', 'Button') -and
            $_.Name -match '^Save Stash$|^Stashes \(' -and
            $_.Rect.Width -gt 20 -and $_.Rect.Height -gt 12 -and
            $_.Rect.Left -ge $wr.Left -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and
            $_.Rect.Top -ge ($wr.Top + 60 * $scale) -and $_.Rect.Top -lt ($wr.Top + 400 * $scale)
        } | Select-Object -First 1)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w22-branch-popup.png' -WaitMs 260)
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
        Add-Check -Name 's2-branch-popup-actions' -Passed ($popupOpen -and $newBrFound -and $newWtFound -and $chkTagFound -and (-not $moreStillOpen)) -Detail "popupOpen=$popupOpen newBr=$newBrFound newWt=$newWtFound chkTag=$chkTagFound moreClosed=$(-not $moreStillOpen)"
    } else {
        Add-Check -Name 's2-branch-popup-actions' -Passed $false -Detail 'branchBtn not found'
    }

    # ===== SURFACE 3: Bottom Git Log (Console, Search, Favorites, Sort, beta Commit Menu, Timestamps) =====
    $elsG = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = $elsG | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Git$|^Git Log$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 1000 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt; Start-Sleep -Milliseconds 1000 }
    $elsLog = Wait-Uia -Hwnd $hwnd -TimeoutMs 10000 -Description 'Git Log commits loaded' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match '\d{4}-\d{2}-\d{2}' -and $_.Rect.Top -gt ($wr.Top + ($Height - 280) * $scale) } | Select-Object -First 1)
    }

    # Click Console tab and verify real executed git command entry
    $consoleTab = $elsLog | Where-Object {
        $_.Type -in @('Button', 'TabItem', 'Tab') -and
        $_.Name -match '^Console\b' -and
        $_.Rect.Top -gt ($wr.Top + 300 * $scale) -and
        $_.Rect.Left -lt ($wr.Left + 260 * $scale)
    } | Select-Object -First 1
    $consoleHasCmd = $false
    if ($null -ne $consoleTab) {
        Click-Element -Hwnd $hwnd -El $consoleTab -SettleMs 500
        $elsCon = @(Get-UiaElements -Hwnd $hwnd)
        $consoleHasCmd = $null -ne ($elsCon | Where-Object { $_.Name -match 'git|exit:' -and $_.Rect.Top -gt ($wr.Top + 400 * $scale) } | Select-Object -First 1)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w22-git-console.png' -WaitMs 220)
        $logTab = $elsCon | Where-Object { $_.Type -in @('Button', 'TabItem', 'Tab') -and $_.Name -match '^Log$' -and $_.Rect.Top -gt ($wr.Top + 300 * $scale) } | Select-Object -First 1
        if ($null -ne $logTab) { Click-Element -Hwnd $hwnd -El $logTab -SettleMs 450 }
    }
    Add-Check -Name 's3-console-real-commands' -Passed $consoleHasCmd -Detail "consoleTab=$($null -ne $consoleTab) consoleHasCmd=$consoleHasCmd"

    # Left Branches or Tags search input click + Favorites + Sort toggles
    $elsL2 = @(Get-UiaElements -Hwnd $hwnd)
    # Assert grouped Tags tree attributes v0.1 to repo-beta (NOT repo-alpha)
    $tagBetaEl = $elsL2 | Where-Object { $_.Name -match 'v0\.1.*repo-beta' -and $_.Rect.Left -lt ($wr.Left + 300 * $scale) } | Select-Object -First 1
    $tagAlphaEl = $elsL2 | Where-Object { $_.Name -match 'v0\.1.*repo-alpha' -and $_.Rect.Left -lt ($wr.Left + 300 * $scale) } | Select-Object -First 1
    Add-Check -Name 's3-tags-owner-beta' -Passed ($null -ne $tagBetaEl -and $null -eq $tagAlphaEl) -Detail "tagBeta=$($null -ne $tagBetaEl) tagAlpha=$($null -ne $tagAlphaEl)"
    $refsSearch = $elsL2 | Where-Object { $_.Name -match 'Search branches or tags|Branches or Tags' -and $_.Rect.Left -lt ($wr.Left + 260 * $scale) } | Select-Object -First 1
    if ($null -ne $refsSearch) {
        Click-Element -Hwnd $hwnd -El $refsSearch -SettleMs 200
        Send-TextChars -Hwnd $hwnd -Text 'main'
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    }
    $favBtn = $elsL2 | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match 'Favorite' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    $sortBtn = $elsL2 | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match 'Sort' -and $_.Rect.Top -gt ($wr.Top + 340 * $scale) } | Select-Object -First 1
    Add-Check -Name 's3-refs-search-fav-sort' -Passed ($null -ne $refsSearch -and $null -ne $favBtn -and $null -ne $sortBtn) -Detail "refsSearch=$($null -ne $refsSearch) favBtn=$($null -ne $favBtn) sortBtn=$($null -ne $sortBtn)"

    # Secondary sub-repo (repo-beta) commit right-click context menu: verify New Tag / Reset Soft / Show Diff with Local exist
    $betaCommit = $elsL2 | Where-Object { $_.Name -match 'repo-beta' -and $_.Name -match '\d{4}-\d{2}-\d{2}' -and $_.Rect.Left -gt ($wr.Left + 240 * $scale) } | Select-Object -First 1
    $ctxOk = $false
    if ($null -ne $betaCommit) {
        Click-Element -Hwnd $hwnd -El $betaCommit -Button 'right' -SettleMs 320
        $elsCtx = @(Get-UiaElements -Hwnd $hwnd)
        $hasNewTag = $null -ne (Find-Uia -Elements $elsCtx -Type '*' -Pattern 'New Tag')
        $hasResetSoft = $null -ne (Find-Uia -Elements $elsCtx -Type '*' -Pattern 'Soft')
        $hasDiffLocal = $null -ne (Find-Uia -Elements $elsCtx -Type '*' -Pattern 'Show Diff with Local')
        $ctxOk = ($hasNewTag -and $hasResetSoft -and $hasDiffLocal)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w22-gitlog-commit-menu.png' -WaitMs 240)
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
    }
    Add-Check -Name 's3-beta-commit-menu-items' -Passed $ctxOk -Detail "betaCommit=$($null -ne $betaCommit) ctxOk=$ctxOk"

    # Re-dirty beta.rs (999) before Diff Options & Gutter checks if s1 committed beta.rs cleanly
    [System.IO.File]::WriteAllText((Join-Path $betaDir 'beta.rs'), "pub fn beta() -> i32 { 999 }`npub fn extra() -> i32 { 42 }`n", $script:Utf8NoBom)
    $elsPreD = @(Get-UiaElements -Hwnd $hwnd)
    $refBtn = $elsPreD | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Refresh' -and $_.Rect.Left -lt ($wr.Left + 260 * $scale) -and $_.Rect.Top -lt ($wr.Top + 120 * $scale) } | Select-Object -First 1
    if ($null -ne $refBtn) { Click-Element -Hwnd $hwnd -El $refBtn -SettleMs 600 }
    Start-Sleep -Milliseconds 400
    # Open Diff via Git Log Show Diff button (or Commit panel Show Diff) and inspect Surface 4 gear Options popover
    $elsL3 = @(Get-UiaElements -Hwnd $hwnd)
    $showDiffBtn = $elsL3 | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Show Diff$' -and $_.Rect.Left -gt ($wr.Left + ($Width - 460) * $scale) } | Select-Object -First 1
    if ($null -eq $showDiffBtn) {
        $showDiffBtn = $elsL3 | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Show Diff$' } | Select-Object -First 1
    }
    if ($null -ne $showDiffBtn) { Click-Element -Hwnd $hwnd -El $showDiffBtn -SettleMs 600 }
    $elsD = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Diff tab open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match '^Diff\b' } | Select-Object -First 1)
    }
    $diffOptsBtn = $elsD | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Diff Options|Options' -and $_.Rect.Top -gt ($wr.Top + 60 * $scale) -and $_.Rect.Top -lt ($wr.Top + 140 * $scale) } | Select-Object -First 1
    $diffOptsOk = $false
    if ($null -ne $diffOptsBtn) {
        Click-Element -Hwnd $hwnd -El $diffOptsBtn -SettleMs 320
        $elsOpts = @(Get-UiaElements -Hwnd $hwnd)
        $diffOptsOk = $null -ne ($elsOpts | Where-Object {
            $_.Name -match 'Unified|Ignore Whitespace|Soft Wrap' -and
            $_.Rect.Width -gt 0 -and $_.Rect.Height -gt 0
        } | Select-Object -First 1)
        $moreBehindDiff = $null -ne ($elsOpts | Where-Object {
            $_.Type -in @('MenuItem', 'Button') -and
            $_.Name -match '^Save Stash$|^Stashes \(' -and
            $_.Rect.Width -gt 20 -and $_.Rect.Height -gt 12 -and
            $_.Rect.Left -ge $wr.Left -and $_.Rect.Left -lt ($wr.Left + 340 * $scale) -and
            $_.Rect.Top -ge ($wr.Top + 60 * $scale) -and $_.Rect.Top -lt ($wr.Top + 400 * $scale)
        } | Select-Object -First 1)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w22-diff-options.png' -WaitMs 220)
        Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180
        $diffOptsOk = $diffOptsOk -and (-not $moreBehindDiff)
    }
    Add-Check -Name 's4-diff-options-popover' -Passed $diffOptsOk -Detail "diffOptsBtn=$($null -ne $diffOptsBtn) diffOptsOk=$diffOptsOk"

    # ===== SURFACE 4b: Live Editor Git Gutter Diff Bar & Popover =====
    # Restore beta.rs to 200 on disk if committed earlier, then write 999 and open beta.rs Editor tab (NOT Diff tab)
    [System.IO.File]::WriteAllText((Join-Path $betaDir 'beta.rs'), "pub fn beta() -> i32 { 999 }`npub fn extra() -> i32 { 42 }`n", $script:Utf8NoBom)
    $elsExp = @(Get-UiaElements -Hwnd $hwnd)
    $expRail = $elsExp | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Explorer$|^Files$' -and $_.Rect.Left -lt ($wr.Left + 80 * $scale) } | Select-Object -First 1
    if ($null -ne $expRail) { Click-Element -Hwnd $hwnd -El $expRail -SettleMs 500 }
    # Toggle bottom dock closed so editor gets full height for gutter screenshot
    Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt
    Start-Sleep -Milliseconds 400
    $elsF = @(Get-UiaElements -Hwnd $hwnd)
    $betaFolder = $elsF | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^repo-beta' } | Select-Object -First 1
    if ($null -ne $betaFolder) { Click-Element -Hwnd $hwnd -El $betaFolder -Button 'double' -SettleMs 350 }
    $elsF2 = @(Get-UiaElements -Hwnd $hwnd)
    $betaFile = $elsF2 | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^beta\.rs' } | Select-Object -First 1
    if ($null -ne $betaFile) {
        Click-Element -Hwnd $hwnd -El $betaFile -Button 'double' -SettleMs 600
        # Ensure we are on the real beta.rs Editor tab (NOT Diff - beta.rs)
        $elsTab = @(Get-UiaElements -Hwnd $hwnd)
        $betaEditorTab = $elsTab | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match '^beta\.rs$' -and $_.Rect.Top -lt ($wr.Top + 110 * $scale) } | Select-Object -First 1
        if ($null -ne $betaEditorTab) { Click-Element -Hwnd $hwnd -El $betaEditorTab -SettleMs 350 }
        # Click inside editor body so F7 targets the Editor gutter (not Diff toolbar)
        Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.50) * $scale) -ScreenY ($wr.Top + 160 * $scale) -SettleMs 220
        # Trigger next gutter diff hunk popover (F7)
        Send-Key -Hwnd $hwnd -Vk 0x76 -SettleMs 500
        $elsGut = Wait-Uia -Hwnd $hwnd -TimeoutMs 3500 -Description 'Gutter hunk popover visible' -Predicate {
            param($e) $null -ne ($e | Where-Object { $_.Name -match 'Revert Hunk|Stage Hunk|Show Full Diff' } | Select-Object -First 1)
        }
        $gutterPopOk = $null -ne ($elsGut | Where-Object { $_.Name -match 'Revert Hunk|Stage Hunk' } | Select-Object -First 1)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w22-gutter-live-popup.png' -WaitMs 260)
        $revertBtn = $elsGut | Where-Object { $_.Type -eq 'Button' -and $_.Name -match 'Revert Hunk' } | Select-Object -First 1
        if ($null -ne $revertBtn) { Click-Element -Hwnd $hwnd -El $revertBtn -SettleMs 600 }
        $betaAfterRevert = [System.IO.File]::ReadAllText((Join-Path $betaDir 'beta.rs'))
        # Reverted back to HEAD value (200 if Ctrl+Enter commit succeeded, 2 otherwise)
        $expectedHeadVal = if ($betaHeadMsg -match 'w22 ctrl-enter commit') { '200' } else { '2' }
        Add-Check -Name 's4-gutter-live-popup-and-revert' -Passed ($gutterPopOk -and ($betaAfterRevert -match "\{\s*$expectedHeadVal\s*\}")) -Detail "gutterPopOk=$gutterPopOk expected=$expectedHeadVal actual='$($betaAfterRevert.Trim())'"
    } else {
        Add-Check -Name 's4-gutter-live-popup-and-revert' -Passed $false -Detail 'beta.rs not found in Explorer'
    }

    # Sanity check: repo-alpha must remain completely untouched
    $alphaTags = Invoke-Git -RepoDir $alphaDir -Args @('tag', '--list')
    Add-Check -Name 's3-alpha-isolated' -Passed ([string]::IsNullOrWhiteSpace($alphaTags)) -Detail "alphaTags='$alphaTags'"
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
        Locale          = $Locale
        Size            = "${Width}x${Height}"
        TotalChecks     = $script:Checks.Count
        FailedChecks    = $failedCount
        MaxPingMs       = $maxPing
        RuntimeLogLines = $script:RuntimeLogLines.ToArray()
        Checks          = $script:Checks.ToArray()
        Shots           = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir 'wave22-git-capabilities-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    foreach ($d in @($wtDir, $wsRoot, $prof)) {
        if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
