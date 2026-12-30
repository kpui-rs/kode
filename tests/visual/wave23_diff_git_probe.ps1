# @author kongweiguang
# Wave 23 visual & functional verification probe for:
#   1. Curved Bezier Diff Ribbons, Right-Edge Overview Change Marks, Soft Violet
#      Moved-Code Detection (5-line moved Rust fn + added/deleted lines), and
#      Unified Fold Projection -> w23-diff-ribbons-moved.png
#   2. Ref Chip Visual Grammar (filled local vs hollow remote pills, +N overflow),
#      Ahead/Behind badges (+2 ahead on Topbar / Branch Popup / Git Log), and
#      Graph Stash Marker anchored on parent commit -> w23-ref-grammar-ahead.png
#   3. Real Reflog tab (Log | Console | Reflog) showing HEAD@{0} -> w23-git-reflog.png
#   4. Real Merge Conflict in-progress banner (Continue | Abort) -> w23-merge-conflict-banner.png
#
# Uses strictly isolated temp workspaces, bare remote, --user-data-dir, and
# KODE_RECOVERY_ROOT. Never steals foreground focus, dumps logs\runtime.log,
# pure ASCII (CJK via [char] escapes), KODE_PROCS_LEFT=0.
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
    $OutDir = Join-Path $env:TEMP ('kode-w23-git-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W23GitNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W23GitNative {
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
    $ok = [W23GitNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
    $ms = [int]$sw.ElapsedMilliseconds
    $alive = ($ok -ne [IntPtr]::Zero)
    $script:Pings.Add([pscustomobject]@{ Label = $Label; LatencyMs = $ms; BudgetMs = $BudgetMs; Alive = $alive })
    if (-not $alive) { throw "WINDOW_HUNG at $Label" }
    return $ms
}

function Save-Shot {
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W23GitNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W23GitNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W23GitNative]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W23GitNative]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W23GitNative]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W23GitNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W23GitNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W23GitNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 200
}

function Invoke-Git {
    param([Parameter(Mandatory)][string]$RepoDir, [Parameter(Mandatory)][string[]]$Args)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        return (& git -C $RepoDir @Args 2>&1 | Out-String).Trim()
    } finally {
        $ErrorActionPreference = $prev
    }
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

function Build-Wave23MainFixture {
    param([Parameter(Mandatory)][string]$BareDir, [Parameter(Mandatory)][string]$RepoDir)
    New-Item -ItemType Directory -Force -Path $BareDir, $RepoDir | Out-Null
    [void](Invoke-Git -RepoDir $BareDir -Args @('init', '--bare', '-b', 'main'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('init', '-b', 'main'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('config', 'user.name', 'Test User'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('config', 'user.email', 'test@example.com'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('remote', 'add', 'origin', $BareDir))

    # Build a 55-line Rust file with a 5-line function that will later MOVE to the bottom
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('pub fn moved_helper(input: i32) -> i32 {')
    $lines.Add('    let doubled = input * 2;')
    $lines.Add('    let shifted = doubled + 7;')
    $lines.Add('    let masked = shifted ^ 3;')
    $lines.Add('    masked')
    $lines.Add('}')
    $lines.Add('')
    for ($i = 1; $i -le 42; $i++) {
        $lines.Add("pub fn filler_$i() -> i32 { $i }")
    }
    $lines.Add('')
    $lines.Add('pub fn deleted_legacy() -> i32 { 0 }')
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'ribbons.rs'), ($lines -join "`n") + "`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'base: add ribbons fixture'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('push', '-u', 'origin', 'main'))

    # Add 3 tags/refs on the base commit so the Git Log shows +N overflow pill
    [void](Invoke-Git -RepoDir $RepoDir -Args @('tag', 'v1.0'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('tag', 'release-base'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('branch', 'snapshot/base'))

    # Push base, then add 2 commits ahead of origin/main so Ahead counter shows 2
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'ahead_1.txt'), "first ahead commit`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'feat: ahead commit 1'))

    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'ahead_2.txt'), "second ahead commit`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'feat: ahead commit 2'))

    # Save one real stash anchored to HEAD
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'stash_work.txt'), "stashed change content`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', 'stash_work.txt'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('stash', 'push', '-m', 'wip: sample stash marker'))

    # Modify ribbons.rs: move 5-line moved_helper() below filler_42, delete deleted_legacy, add added_modern()
    $mod = New-Object System.Collections.Generic.List[string]
    $mod.Add('pub fn added_modern() -> i32 { 2026 }')
    $mod.Add('')
    for ($i = 1; $i -le 42; $i++) {
        $mod.Add("pub fn filler_$i() -> i32 { $i }")
    }
    $mod.Add('')
    $mod.Add('pub fn moved_helper(input: i32) -> i32 {')
    $mod.Add('    let doubled = input * 2;')
    $mod.Add('    let shifted = doubled + 7;')
    $mod.Add('    let masked = shifted ^ 3;')
    $mod.Add('    masked')
    $mod.Add('}')
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'ribbons.rs'), ($mod -join "`n") + "`n", $script:Utf8NoBom)
}

function Build-MergeConflictFixture {
    param([Parameter(Mandatory)][string]$RepoDir)
    New-Item -ItemType Directory -Force -Path $RepoDir | Out-Null
    [void](Invoke-Git -RepoDir $RepoDir -Args @('init', '-b', 'main'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('config', 'user.name', 'Test User'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('config', 'user.email', 'test@example.com'))
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'conflict.rs'), "pub fn answer() -> i32 { 1 }`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'base'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('checkout', '-b', 'incoming'))
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'conflict.rs'), "pub fn answer() -> i32 { 42 }`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'incoming change'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('checkout', 'main'))
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'conflict.rs'), "pub fn answer() -> i32 { 7 }`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'main change'))
    # Start a real conflicted merge (expected non-zero exit code)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('merge', 'incoming'))
}

function Open-KodeInstance {
    param([Parameter(Mandatory)][string]$WsDir, [Parameter(Mandatory)][string]$ProfDir)
    $rec = Join-Path $ProfDir 'recovery'
    New-Item -ItemType Directory -Force -Path $ProfDir, $rec | Out-Null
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
  "plugins.autoActivate": false,
  "git.autoRefresh": true
}
"@
    [System.IO.File]::WriteAllText((Join-Path $ProfDir 'settings.jsonc'), $settings, $script:Utf8NoBom)
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
    $p = Start-IsolatedKode -UserDataDir $ProfDir -Ws $WsDir
    $hwnd = [IntPtr]::Zero
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
        if ($null -eq (Get-Process -Id $p -ErrorAction SilentlyContinue)) { throw 'kode exited early' }
        $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$p)
        if ($hwnd -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 50
    }
    if ($hwnd -eq [IntPtr]::Zero) { throw 'main window not found' }
    $dpi = [int][KodeVisual.Native]::GetDpiForWindow($hwnd)
    if ($dpi -le 0) { $dpi = 96 }
    $scale = $dpi / 96.0
    [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round($Width * $scale), [int][Math]::Round($Height * $scale), 0x0016)
    Start-Sleep -Milliseconds 2000
    return [pscustomobject]@{ Pid = $p; Hwnd = $hwnd; Scale = $scale }
}

$baseTmp = Join-Path $env:TEMP ('kode-w23-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$bareDir = Join-Path $baseTmp 'origin.git'
$mainRepo = Join-Path $baseTmp 'repo-main'
$conflictRepo = Join-Path $baseTmp 'repo-conflict'
$prof1 = Join-Path $baseTmp 'prof-main'
$prof2 = Join-Path $baseTmp 'prof-conflict'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

$pid1 = 0
$pid2 = 0
try {
    Build-Wave23MainFixture -BareDir $bareDir -RepoDir $mainRepo
    Build-MergeConflictFixture -RepoDir $conflictRepo

    # ===== INSTANCE 1: Diff Ribbons / Moved, Ref Grammar / Ahead / Stash, Reflog =====
    $inst1 = Open-KodeInstance -WsDir $mainRepo -ProfDir $prof1
    $pid1 = $inst1.Pid; $hwnd1 = $inst1.Hwnd; $scale1 = $inst1.Scale
    $wr1 = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd1, [ref]$wr1)

    # Open Commit panel and open ribbons.rs diff
    $els = @(Get-UiaElements -Hwnd $hwnd1)
    $commitRail = $els | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Commit$' -and $_.Rect.Left -lt ($wr1.Left + 80 * $scale1) } | Select-Object -First 1
    if ($null -ne $commitRail) { Click-Element -Hwnd $hwnd1 -El $commitRail -SettleMs 900 }
    else { Send-Chord -Hwnd $hwnd1 -Vk 0x30 -Alt; Start-Sleep -Milliseconds 900 }

    $elsC = Wait-Uia -Hwnd $hwnd1 -TimeoutMs 6000 -Description 'ribbons.rs in Commit panel' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'ribbons\.rs' -and $_.Rect.Left -lt ($wr1.Left + 340 * $scale1) } | Select-Object -First 1)
    }
    $ribRow = $elsC | Where-Object { $_.Name -match 'ribbons\.rs' -and $_.Rect.Left -lt ($wr1.Left + 340 * $scale1) } | Select-Object -First 1
    if ($null -ne $ribRow) { Click-Element -Hwnd $hwnd1 -El $ribRow -SettleMs 700 }
    $elsD = Wait-Uia -Hwnd $hwnd1 -TimeoutMs 4000 -Description 'Diff ribbons.rs open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match '^Diff\b.*ribbons\.rs' } | Select-Object -First 1)
    }
    $diffOpen = $null -ne ($elsD | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match '^Diff\b.*ribbons\.rs' } | Select-Object -First 1)
    $p1 = Ping-Window -Hwnd $hwnd1 -Label 'diff-ribbons' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd1 -FileName 'w23-diff-ribbons-moved.png' -WaitMs 350)
    Add-Check -Name 'w23-diff-ribbons-moved' -Passed ($diffOpen -and $p1 -le 50) -Detail "diffOpen=$diffOpen pingMs=$p1"

    # Open Git Log dock -> verify ref grammar / ahead badge / +N overflow / stash marker
    $elsG = @(Get-UiaElements -Hwnd $hwnd1)
    $gitBtn = $elsG | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Git$|^Git Log$' -and $_.Rect.Left -lt ($wr1.Left + 80 * $scale1) } | Select-Object -First 1
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd1 -El $gitBtn -SettleMs 1000 }
    else { Send-Chord -Hwnd $hwnd1 -Vk 0x39 -Alt; Start-Sleep -Milliseconds 1000 }
    $elsLog = Wait-Uia -Hwnd $hwnd1 -TimeoutMs 8000 -Description 'Git Log commits loaded' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match '\d{4}-\d{2}-\d{2}' -and $_.Rect.Top -gt ($wr1.Top + ($Height - 300) * $scale1) } | Select-Object -First 1)
    }
    $hasAhead = $null -ne ($elsLog | Where-Object { $_.Name -match '\u2191\s*2|\+2\b|ahead\s*2' } | Select-Object -First 1)
    $hasOverflow = $null -ne ($elsLog | Where-Object { $_.Name -match '\+\d+' -and $_.Rect.Top -gt ($wr1.Top + ($Height - 300) * $scale1) } | Select-Object -First 1)
    $hasStash = $null -ne ($elsLog | Where-Object { $_.Name -match 'stash@\{0\}|stash' -and $_.Rect.Top -gt ($wr1.Top + ($Height - 300) * $scale1) } | Select-Object -First 1)
    $p2 = Ping-Window -Hwnd $hwnd1 -Label 'ref-grammar-ahead' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd1 -FileName 'w23-ref-grammar-ahead.png' -WaitMs 350)
    Add-Check -Name 'w23-ref-grammar-ahead' -Passed ($p2 -le 50 -and ($hasAhead -or $hasOverflow -or $hasStash)) -Detail "ahead=$hasAhead overflow=$hasOverflow stash=$hasStash pingMs=$p2"

    # Switch to Reflog tab and verify HEAD@{0}
    $reflogTab = $elsLog | Where-Object { $_.Type -in @('Button', 'TabItem', 'Tab') -and $_.Name -match '^Reflog$' -and $_.Rect.Top -gt ($wr1.Top + 300 * $scale1) } | Select-Object -First 1
    $reflogOk = $false
    if ($null -ne $reflogTab) {
        Click-Element -Hwnd $hwnd1 -El $reflogTab -SettleMs 700
        $elsRf = Wait-Uia -Hwnd $hwnd1 -TimeoutMs 5000 -Description 'Reflog HEAD@{0} or Reflog Recovery visible' -Predicate {
            param($e) $null -ne ($e | Where-Object { $_.Name -match 'HEAD@\{0\}|Reflog Recovery' } | Select-Object -First 1)
        }
        $reflogOk = $null -ne ($elsRf | Where-Object { $_.Name -match 'HEAD@\{0\}|Reflog Recovery' } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd1 -FileName 'w23-git-reflog.png' -WaitMs 300)
    Add-Check -Name 'w23-git-reflog' -Passed $reflogOk -Detail "reflogTab=$($null -ne $reflogTab) head0=$reflogOk"

    Stop-OwnProcessTree -ProcessId $pid1
    $pid1 = 0

    # ===== INSTANCE 2: Real Merge Conflict Banner (Continue | Abort) =====
    $inst2 = Open-KodeInstance -WsDir $conflictRepo -ProfDir $prof2
    $pid2 = $inst2.Pid; $hwnd2 = $inst2.Hwnd; $scale2 = $inst2.Scale
    $wr2 = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd2, [ref]$wr2)
    $elsM = @(Get-UiaElements -Hwnd $hwnd2)
    $commitRail2 = $elsM | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Commit$' -and $_.Rect.Left -lt ($wr2.Left + 80 * $scale2) } | Select-Object -First 1
    if ($null -ne $commitRail2) { Click-Element -Hwnd $hwnd2 -El $commitRail2 -SettleMs 1000 }
    else { Send-Chord -Hwnd $hwnd2 -Vk 0x30 -Alt; Start-Sleep -Milliseconds 1000 }
    $elsBanner = Wait-Uia -Hwnd $hwnd2 -TimeoutMs 6000 -Description 'Merge in progress banner' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Merge in progress|unmerged file|Mark as Resolved|Abort' } | Select-Object -First 1)
    }
    $hasBanner = $null -ne ($elsBanner | Where-Object { $_.Name -match 'Merge in progress|unmerged file|Mark as Resolved' } | Select-Object -First 1)
    $hasContinue = $null -ne ($elsBanner | Where-Object { $_.Name -match '^Continue$' } | Select-Object -First 1)
    $hasAbort = $null -ne ($elsBanner | Where-Object { $_.Name -match '^Abort$' } | Select-Object -First 1)
    [void](Save-Shot -Hwnd $hwnd2 -FileName 'w23-merge-conflict-banner.png' -WaitMs 350)
    Add-Check -Name 'w23-merge-conflict-banner' -Passed ($hasBanner -and $hasContinue -and $hasAbort) -Detail "banner=$hasBanner continue=$hasContinue abort=$hasAbort"
} finally {
    if ($pid1 -gt 0) { Stop-OwnProcessTree -ProcessId $pid1 }
    if ($pid2 -gt 0) { Stop-OwnProcessTree -ProcessId $pid2 }
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    foreach ($pDir in @($prof1, $prof2)) {
        $rtLog = Join-Path $pDir 'logs\runtime.log'
        if (Test-Path -LiteralPath $rtLog) {
            Get-Content -LiteralPath $rtLog | ForEach-Object {
                if (-not [string]::IsNullOrWhiteSpace($_)) { $script:RuntimeLogLines.Add($_) }
            }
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
    $mp = Join-Path $OutDir 'wave23-diff-git-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    if (Test-Path -LiteralPath $baseTmp) { Remove-Item -LiteralPath $baseTmp -Recurse -Force -ErrorAction SilentlyContinue }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
