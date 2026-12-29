# @author kongweiguang
# Wave 13 live discovery probe B: power navigation, Commit Diff, Stashes & Explorer toolbar.
# Exercises an isolated %TEMP% Cargo+Git fixture to verify:
#   1. Ctrl+F12 Go to Document Symbol -> jump to exact function definition line.
#   2. Ctrl+Shift+N Quick Open File -> fuzzy type & open target file.
#   3. Git Log right-pane Commit Files (Files / Tab) -> open CommitVsParent Diff.
#   4. Commit panel Stashes & Recent History accordions + Explorer toolbar
#      (Collapse All, Select Opened File, Refresh).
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
    $OutDir = Join-Path $env:TEMP ('kode-w13-nav-git-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W13NavNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W13NavNative {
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Label, [int]$BudgetMs = 200)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $res = [IntPtr]::Zero
    $ok = [W13NavNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'double')][string]$Button = 'left', [int]$SettleMs = 170)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 140)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W13NavNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W13NavNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W13NavNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W13NavNative]::KeyLParam(0x10, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W13NavNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W13NavNative]::KeyLParam(0x11, $true)) }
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

function New-NavGitFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    $docs = Join-Path $Root 'docs\deep'
    New-Item -ItemType Directory -Force -Path $src, $docs | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), "[package]`nname = `"kode_w13_nav`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('pub fn first_helper() -> i32 {')
    $lines.Add('    1')
    $lines.Add('}')
    $lines.Add('')
    for ($i = 5; $i -le 21; $i++) {
        $lines.Add("pub const CONST_${i}: i32 = $i;")
    }
    $lines.Add('')
    $lines.Add('pub fn target_symbol_fn(x: i32) -> i32 {')
    $lines.Add('    x + CONST_20')
    $lines.Add('}')
    $lines.Add('')
    $lines.Add('fn main() {')
    $lines.Add('    println!("{}", target_symbol_fn(first_helper()));')
    $lines.Add('}')
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), (($lines -join "`n") + "`n"), $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $docs 'target_note.md'), "# Target Quick Open Note`n`nFound via Ctrl+Shift+N.`n", $script:Utf8NoBom)

    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave13 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: initial commit' | Out-Null

    # Second commit modifies src/main.rs so CommitVsParent Diff has real lines.
    $lines2 = $lines.ToArray()
    $lines2[1] = '    42'
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), (($lines2 -join "`n") + "`n"), $script:Utf8NoBom)
    & git -C $Root add src/main.rs | Out-Null
    & git -C $Root commit -m 'feat: return 42 from first_helper' | Out-Null

    # Create one real Git stash entry so Commit panel Stashes accordion shows (1).
    [System.IO.File]::WriteAllText((Join-Path $docs 'target_note.md'), "# Target Quick Open Note`n`nStashed line.`n", $script:Utf8NoBom)
    & git -C $Root stash push -m 'wip: wave13 stash sample' | Out-Null
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w13-nav-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w13-nav-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-NavGitFixture -Root $fixtureRoot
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

    # Open src/main.rs first
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $mainNode = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs$'
    if ($null -eq $mainNode) {
        $srcNode = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^src$'
        if ($null -ne $srcNode) { Click-Element -Hwnd $hwnd -El $srcNode -Button 'double' -SettleMs 320 }
        $els = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'main.rs' -Predicate { param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern '^main\.rs$') }
        $mainNode = Find-Uia -Elements $els -Type 'TreeItem' -Pattern '^main\.rs$'
    }
    if ($null -ne $mainNode) { Click-Element -Hwnd $hwnd -El $mainNode -Button 'double' -SettleMs 420 }

    # ===== 1. Ctrl+F12 Go to Document Symbol =====
    Write-Host '=== 1. Ctrl+F12 Go to Document Symbol ==='
    Send-Chord -Hwnd $hwnd -Vk 0x7B -Ctrl # Ctrl+F12
    Start-Sleep -Milliseconds 340
    Send-TextChars -Hwnd $hwnd -Text 'target_symbol_fn'
    Start-Sleep -Milliseconds 260
    [void](Save-Shot -Hwnd $hwnd -FileName 'w13-doc-symbol.png' -WaitMs 220)
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 360
    $elsSym = @(Get-UiaElements -Hwnd $hwnd)
    $lnSym = Find-Uia -Elements $elsSym -Type 'Button' -Pattern 'Ln 23'
    $symOk = ($null -ne $lnSym)
    $lnAny = Find-Uia -Elements $elsSym -Type 'Button' -Pattern 'Go to line/column:'
    Add-Check -Name 'w13-ctrl-f12-doc-symbol' -Passed $symOk -Detail "ln23=$symOk status='$($lnAny.Name)'"

    # ===== 2. Ctrl+Shift+N Quick Open File =====
    Write-Host '=== 2. Ctrl+Shift+N Quick Open File ==='
    Send-Chord -Hwnd $hwnd -Vk 0x4E -Ctrl -Shift # Ctrl+Shift+N
    Start-Sleep -Milliseconds 340
    Send-TextChars -Hwnd $hwnd -Text 'target_note'
    Start-Sleep -Milliseconds 300
    [void](Save-Shot -Hwnd $hwnd -FileName 'w13-quick-open.png' -WaitMs 220)
    Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 420
    $elsQo = @(Get-UiaElements -Hwnd $hwnd)
    $noteTab = Find-Uia -Elements $elsQo -Type 'TabItem' -Pattern 'target_note\.md'
    Add-Check -Name 'w13-ctrl-shift-n-quick-open' -Passed ($null -ne $noteTab) -Detail "openedTab=$($null -ne $noteTab)"

    # ===== 3. Git Log Right-Pane Commit Files -> CommitVsParent Diff =====
    Write-Host '=== 3. Git Log Commit Files -> Diff ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Git$'
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 550 }
    $elsGl = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Git Log commits loaded' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'return 42' } | Select-Object -First 1)
    }
    $commitRow = $elsGl | Where-Object {
        -not $_.Rect.IsEmpty -and
        $_.Name -match '^feat: return 42|return 42 from first_helper' -and
        $_.Name -notmatch 'index on main' -and
        $_.Rect.Left -gt ($wr.Left + 220 * $scale) -and $_.Rect.Left -lt ($wr.Left + 920 * $scale)
    } | Select-Object -First 1
    if ($null -ne $commitRow) { Click-Element -Hwnd $hwnd -El $commitRow -SettleMs 420 }
    # Switch Git Log right-hand details pane to its Files tab before clicking main.rs.
    $elsDet = @(Get-UiaElements -Hwnd $hwnd)
    $filesTab = $elsDet | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -gt ($wr.Left + 800 * $scale) -and $_.Type -in @('TabItem', 'Button') -and $_.Name -match '^Files(\s|\(|$)' } | Select-Object -First 1
    if ($null -eq $filesTab) {
        $filesTab = $elsDet | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -gt ($wr.Left + 800 * $scale) -and $_.Name -match '^Files|file changed' } | Select-Object -First 1
    }
    if ($null -ne $filesTab) {
        Click-Element -Hwnd $hwnd -El $filesTab -SettleMs 320
    } else {
        Click-Screen -Hwnd $hwnd -ScreenX ($wr.Right - 140 * $scale) -ScreenY ($wr.Bottom - 140 * $scale) -SettleMs 200
        Send-Key -Hwnd $hwnd -Vk 0x09 -SettleMs 320 # Tab -> switch to Files section
    }
    $elsFiles = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Changed file in Git Log details pane' -Predicate {
        param($e) $null -ne ($e | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -gt ($wr.Left + 700 * $scale) -and $_.Rect.Top -gt ($wr.Top + 400 * $scale) -and
            $_.Type -in @('Button', 'ListItem', 'TreeItem') -and $_.Name -match '(^|/)main\.rs$'
        } | Select-Object -First 1)
    }
    $changedFile = $elsFiles | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -gt ($wr.Left + 700 * $scale) -and $_.Rect.Top -gt ($wr.Top + 400 * $scale) -and
        $_.Type -in @('Button', 'ListItem', 'TreeItem') -and $_.Name -match '(^|/)main\.rs$'
    } | Select-Object -First 1
    if ($null -eq $changedFile) {
        $detDump = ($elsFiles | Where-Object { -not $_.Rect.IsEmpty -and $_.Rect.Left -gt ($wr.Left + 700 * $scale) -and $_.Rect.Top -gt ($wr.Top + 400 * $scale) -and $_.Name } | Select-Object -First 16 | ForEach-Object { "$($_.Type):$($_.Name)" }) -join ' | '
        Write-Host "[GIT_DETAILS_DUMP] $detDump"
    }
    if ($null -ne $changedFile) { Click-Element -Hwnd $hwnd -El $changedFile -SettleMs 520 }
    $elsDiff = @(Get-UiaElements -Hwnd $hwnd)
    $commitDiffTab = Find-Uia -Elements $elsDiff -Type 'TabItem' -Pattern 'Diff.*main\.rs'
    $diffPing = Ping-Window -Hwnd $hwnd -Label 'git-commit-diff' -BudgetMs 200
    [void](Save-Shot -Hwnd $hwnd -FileName 'w13-git-commit-diff.png' -WaitMs 260)
    Add-Check -Name 'w13-git-commit-diff' -Passed ($null -ne $commitDiffTab -and $diffPing -lt 200) `
        -Detail "diffTab=$($null -ne $commitDiffTab) changedFileFound=$($null -ne $changedFile) pingMs=$diffPing"

    # ===== 4. Commit Panel Stashes & Recent History + Explorer Toolbar =====
    Write-Host '=== 4. Stashes, Recent History & Explorer Toolbar ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $cmBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Commit$'
    if ($null -ne $cmBtn) { Click-Element -Hwnd $hwnd -El $cmBtn -SettleMs 420 }
    $elsCm = @(Get-UiaElements -Hwnd $hwnd)
    $stashAcc = Find-Uia -Elements $elsCm -Type '*' -Pattern 'Stashes'
    if ($null -ne $stashAcc) { Click-Element -Hwnd $hwnd -El $stashAcc -SettleMs 320 }
    $elsSt = @(Get-UiaElements -Hwnd $hwnd)
    $stashVisible = $null -ne ($elsSt | Where-Object { $_.Name -match 'wave13 stash sample|stash@\{0\}' } | Select-Object -First 1)
    $histAcc = Find-Uia -Elements $elsSt -Type '*' -Pattern 'Recent History'
    if ($null -ne $histAcc) { Click-Element -Hwnd $hwnd -El $histAcc -SettleMs 300 }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w13-explorer-stash.png' -WaitMs 260)
    Add-Check -Name 'w13-commit-stashes-visible' -Passed ($null -ne $stashAcc -and $stashVisible) `
        -Detail "stashAccFound=$($null -ne $stashAcc) stashEntryVisible=$stashVisible"

    # Switch back to Project Explorer and verify toolbar buttons
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $projBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Project$'
    if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 320 }
    $elsEx = @(Get-UiaElements -Hwnd $hwnd)
    $collapseBtn = Find-Uia -Elements $elsEx -Type 'Button' -Pattern 'Collapse All'
    $selectBtn = Find-Uia -Elements $elsEx -Type 'Button' -Pattern 'Select Opened File|Locate'
    $refreshBtn = Find-Uia -Elements $elsEx -Type 'Button' -Pattern 'Refresh'
    if ($null -ne $collapseBtn) { Click-Element -Hwnd $hwnd -El $collapseBtn -SettleMs 240 }
    if ($null -ne $selectBtn) { Click-Element -Hwnd $hwnd -El $selectBtn -SettleMs 260 }
    if ($null -ne $refreshBtn) { Click-Element -Hwnd $hwnd -El $refreshBtn -SettleMs 240 }
    Add-Check -Name 'w13-explorer-toolbar' -Passed ($null -ne $collapseBtn -and $null -ne $refreshBtn) `
        -Detail "collapseAll=$($null -ne $collapseBtn) selectOpened=$($null -ne $selectBtn) refresh=$($null -ne $refreshBtn)"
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
    $mp = Join-Path $OutDir 'wave13-nav-git-manifest.json'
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
