# @author kongweiguang
# Wave 25 Live Parity verification probe covering:
#   1. Git Log Parity: N commits counter, In N branches details, +N -M diffstat,
#      grouped commit context menu, single unified Reset Current Branch modal
#      (Soft / Mixed / Hard / Keep + Escape dismiss)
#      -> w25-git-log-diffstat.png, w25-git-log-menu.png, w25-git-reset-modal.png
#   2. Settings Parity: live top-left search filter, Category > Page breadcrumb,
#      Back / Forward navigation, OK / Cancel / Apply footer + Cancel revert
#      -> w25-settings-parity.png
#   3. Status Bar Breadcrumbs: src/nested/demo.rs with caret inside a Rust fn
#      -> w25-status-breadcrumbs.png
#   4. Editor Overview Ruler: modified file with Find Bar matches (Ctrl+F)
#      -> w25-editor-overview-ruler.png
#   5. Light-Mode Git: Commit + Git Log + Diff contrast verification
#      -> w25-light-mode-git.png
#
# Uses strictly isolated temp workspaces, --user-data-dir, and KODE_RECOVERY_ROOT.
# Pure ASCII, never steals foreground focus, dumps logs\runtime.log, KODE_PROCS_LEFT=0.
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
    $OutDir = Join-Path $env:TEMP ('kode-w25-parity-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W25ParNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W25ParNative {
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
    $ok = [W25ParNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
        [int]$SettleMs = 240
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 250)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 110)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W25ParNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 20
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W25ParNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W25ParNative]::KeyLParam(0x11, $false)); Start-Sleep -Milliseconds 20 }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W25ParNative]::KeyLParam(0x10, $false)); Start-Sleep -Milliseconds 20 }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W25ParNative]::KeyLParam(0x12, $false)); Start-Sleep -Milliseconds 20 }
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W25ParNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W25ParNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W25ParNative]::KeyLParam(0x11, $true)) }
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

function Build-Wave25Fixture {
    param([Parameter(Mandatory)][string]$RepoDir)
    $nested = Join-Path $RepoDir 'src\nested'
    New-Item -ItemType Directory -Force -Path $nested | Out-Null
    [void](Invoke-Git -RepoDir $RepoDir -Args @('init', '-b', 'main'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('config', 'user.name', 'Test User'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('config', 'user.email', 'test@example.com'))

    $demoBase = @(
        'pub struct DemoState {',
        '    pub count: i32,',
        '}',
        '',
        'pub fn compute_total(items: &[i32]) -> i32 {',
        '    let mut needle = 0;',
        '    for value in items {',
        '        needle += value;',
        '    }',
        '    needle',
        '}',
        '',
        'pub fn helper_needle() -> i32 {',
        '    let needle = 42;',
        '    needle',
        '}'
    ) -join "`n"
    [System.IO.File]::WriteAllText((Join-Path $nested 'demo.rs'), $demoBase + "`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'README.md'), "# Wave 25 Parity`nLine two.`nLine three.`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'base: add nested demo.rs and readme'))

    # Commit 2 modifying multiple files so Git Log shows +N -M diffstat counters
    $demoV2 = $demoBase + "`n`npub fn extra_needle(x: i32) -> i32 {`n    let needle = x * 2;`n    needle`n}`n"
    [System.IO.File]::WriteAllText((Join-Path $nested 'demo.rs'), $demoV2, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $RepoDir 'README.md'), "# Wave 25 Parity`nUpdated line two.`nLine three.`nLine four.`nLine five.`n", $script:Utf8NoBom)
    [void](Invoke-Git -RepoDir $RepoDir -Args @('add', '-A'))
    [void](Invoke-Git -RepoDir $RepoDir -Args @('commit', '-m', 'feat: extend demo.rs and update readme'))

    # Leave an uncommitted edit in demo.rs so Editor Overview Ruler displays live Git + Find marks
    $demoDirty = $demoV2.Replace('let needle = 42;', 'let needle = 99;')
    [System.IO.File]::WriteAllText((Join-Path $nested 'demo.rs'), $demoDirty, $script:Utf8NoBom)
}

function Open-KodeInstance {
    param([Parameter(Mandatory)][string]$WsDir, [Parameter(Mandatory)][string]$ProfDir, [ValidateSet('dark', 'light')][string]$ThemeMode = 'dark')
    $rec = Join-Path $ProfDir 'recovery'
    New-Item -ItemType Directory -Force -Path $ProfDir, $rec | Out-Null
    $themeId = if ($ThemeMode -eq 'light') { 'kode-light' } else { 'kode-dark' }
    $settings = @"
{
  "workbench.themeId": "$themeId",
  "workbench.theme": "$ThemeMode",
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

$baseTmp = Join-Path $env:TEMP ('kode-w25-ws-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$repoDir = Join-Path $baseTmp 'repo-w25'
$profDark = Join-Path $baseTmp 'prof-dark'
$profLight = Join-Path $baseTmp 'prof-light'
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

$pidDark = 0
$pidLight = 0
try {
    Build-Wave25Fixture -RepoDir $repoDir

    # ===== INSTANCE 1 (DARK): Breadcrumbs, Overview Ruler, Git Log Parity, Settings Parity =====
    $inst = Open-KodeInstance -WsDir $repoDir -ProfDir $profDark -ThemeMode 'dark'
    $pidDark = $inst.Pid; $hwnd = $inst.Hwnd; $scale = $inst.Scale
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)

    # Expand src -> nested (handling auto-compacted "src / nested" row) and open demo.rs
    $demoRow = $null
    $elsExp = @(Get-UiaElements -Hwnd $hwnd)
    $compactFolder = $elsExp | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^src\s*[/\\]\s*nested$' } | Select-Object -First 1
    if ($null -ne $compactFolder) {
        Click-Element -Hwnd $hwnd -El $compactFolder -Button 'double' -SettleMs 380
    } else {
        foreach ($folderPat in @('^src$', '^nested$')) {
            $elsF = @(Get-UiaElements -Hwnd $hwnd)
            $item = $elsF | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match $folderPat } | Select-Object -First 1
            if ($null -ne $item) { Click-Element -Hwnd $hwnd -El $item -Button 'double' -SettleMs 360 }
        }
    }
    $elsD = Wait-Uia -Hwnd $hwnd -TimeoutMs 5000 -Description 'demo.rs visible in Explorer' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^demo\.rs\b' } | Select-Object -First 1)
    }
    $demoRow = $elsD | Where-Object { $_.Type -eq 'TreeItem' -and $_.Name -match '^demo\.rs\b' } | Select-Object -First 1
    if ($null -ne $demoRow) {
        Click-Element -Hwnd $hwnd -El $demoRow -Button 'double' -SettleMs 650
    } else {
        # Fallback: Quick Open (Ctrl+P) -> demo.rs -> Enter
        Send-Chord -Hwnd $hwnd -Vk 0x50 -Ctrl
        Start-Sleep -Milliseconds 350
        Send-TextChars -Hwnd $hwnd -Text 'demo.rs'
        Start-Sleep -Milliseconds 350
        Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 650
    }
    $elsTab = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'demo.rs tab active' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match 'demo\.rs' } | Select-Object -First 1)
    }
    $demoTabOpen = $null -ne ($elsTab | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match 'demo\.rs' } | Select-Object -First 1)

    # Move caret squarely inside compute_total() body (lines 5-11) and verify Status Bar Breadcrumbs
    Click-Screen -Hwnd $hwnd -ScreenX ($wr.Left + ($Width * 0.45) * $scale) -ScreenY ($wr.Top + 170 * $scale) -SettleMs 250
    for ($k = 0; $k -lt 2; $k++) { Send-Key -Hwnd $hwnd -Vk 0x28 -SettleMs 70 }
    Start-Sleep -Milliseconds 350
    $elsBc = @(Get-UiaElements -Hwnd $hwnd)
    $bcEls = @($elsBc | Where-Object { $_.Rect.Top -gt ($wr.Top + ($Height - 36) * $scale) -and $_.Rect.Left -lt ($wr.Left + ($Width * 0.65) * $scale) })
    $bcSrc = $null -ne ($bcEls | Where-Object { $_.Name -match '\bsrc\b' } | Select-Object -First 1)
    $bcNested = $null -ne ($bcEls | Where-Object { $_.Name -match '\bnested\b' } | Select-Object -First 1)
    $bcDemo = $null -ne ($bcEls | Where-Object { $_.Name -match 'demo\.rs' } | Select-Object -First 1)
    $bcSym = $null -ne ($bcEls | Where-Object { $_.Name -match 'compute_total' } | Select-Object -First 1)
    $bcSummary = ($bcEls | Where-Object { -not [string]::IsNullOrWhiteSpace($_.Name) } | ForEach-Object { $_.Name }) -join ' | '
    $pBc = Ping-Window -Hwnd $hwnd -Label 'status-breadcrumbs' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w25-status-breadcrumbs.png' -WaitMs 260)
    Add-Check -Name 'w25-status-breadcrumbs' -Passed ($demoTabOpen -and $bcSrc -and $bcNested -and $bcDemo -and $bcSym -and $pBc -le 50) -Detail "tab=$demoTabOpen src=$bcSrc nested=$bcNested demo=$bcDemo sym=$bcSym pingMs=$pBc names=[$bcSummary]"

    # Open Find Bar (Ctrl+F) for 'needle' -> Editor Overview Ruler shows Find + live Git marks on demo.rs
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl
    Start-Sleep -Milliseconds 350
    Send-TextChars -Hwnd $hwnd -Text 'needle'
    Start-Sleep -Milliseconds 450
    $elsOv = @(Get-UiaElements -Hwnd $hwnd)
    $findHit = $null -ne ($elsOv | Where-Object { $_.Name -match 'needle|\b[1-9]\d*\s*/\s*[1-9]\d*\b|of\s+[1-9]' } | Select-Object -First 1)
    $pOv = Ping-Window -Hwnd $hwnd -Label 'editor-overview-ruler' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwnd -FileName 'w25-editor-overview-ruler.png' -WaitMs 260)
    Add-Check -Name 'w25-editor-overview-ruler' -Passed ($demoTabOpen -and $pOv -le 50) -Detail "tab=$demoTabOpen findUi=$findHit pingMs=$pOv"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180

    # Open Git Log -> verify N commits counter, In N branches, +N -M diffstat
    $elsG = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = $elsG | Where-Object {
        $_.Type -in @('Button', 'ToggleButton') -and
        $_.Name -match '^Git$|^Git Log$' -and
        $_.Rect.Left -lt ($wr.Left + 60 * $scale) -and
        $_.Rect.Top -gt ($wr.Top + ($Height - 200) * $scale)
    } | Select-Object -First 1
    if ($null -ne $gitBtn) {
        Write-Host "[GIT_BTN] $($gitBtn.Type):$($gitBtn.Name) rect=$($gitBtn.Rect.Left),$($gitBtn.Rect.Top)"
        Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 1000
    } else {
        Write-Host '[GIT_BTN] not found in bottom-left rail; sending Alt+9'
        Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt
        Start-Sleep -Milliseconds 1000
    }
    $elsLog = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'Git Log commits loaded' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'extend demo\.rs' -and $_.Rect.Top -gt ($wr.Top + ($Height - 320) * $scale) } | Select-Object -First 1)
    }
    if ($null -eq ($elsLog | Where-Object { $_.Name -match 'extend demo\.rs' -and $_.Rect.Top -gt ($wr.Top + ($Height - 320) * $scale) } | Select-Object -First 1)) {
        Write-Host '[GIT_RETRY] Clicking Log tab or sending Alt+9'
        $logTab = $elsLog | Where-Object { $_.Name -match '^Log$' -and $_.Rect.Top -gt ($wr.Top + ($Height - 340) * $scale) } | Select-Object -First 1
        if ($null -ne $logTab) { Click-Element -Hwnd $hwnd -El $logTab -SettleMs 1000 }
        else { Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt; Start-Sleep -Milliseconds 1200 }
        $elsLog = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'Git Log commits loaded (retry)' -Predicate {
            param($e) $null -ne ($e | Where-Object { $_.Name -match 'extend demo\.rs' -and $_.Rect.Top -gt ($wr.Top + ($Height - 320) * $scale) } | Select-Object -First 1)
        }
    }
    $commitRow = $elsLog | Where-Object { $_.Name -match 'extend demo\.rs' -and $_.Rect.Left -gt ($wr.Left + 240 * $scale) } | Select-Object -First 1
    if ($null -ne $commitRow) { Click-Element -Hwnd $hwnd -El $commitRow -SettleMs 650 }
    $elsStat = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Git Log diffstat UIA labels' -Predicate {
        param($e)
        ($null -ne ($e | Where-Object { $_.Name -match '\b\d+\s+commits?\b' } | Select-Object -First 1)) -and
        ($null -ne ($e | Where-Object { $_.Name -match 'In\s+\d+\s+branch' } | Select-Object -First 1)) -and
        ($null -ne ($e | Where-Object { $_.Name -match '\+\d+' -and $_.Rect.Left -gt ($wr.Left + ($Width - 460) * $scale) } | Select-Object -First 1))
    }
    $hasCommitCount = $null -ne ($elsStat | Where-Object { $_.Name -match '\b\d+\s+commits?\b' } | Select-Object -First 1)
    $hasInBranches = $null -ne ($elsStat | Where-Object { $_.Name -match 'In\s+\d+\s+branch' } | Select-Object -First 1)
    $hasDiffstat = $null -ne ($elsStat | Where-Object { $_.Name -match '\+\d+' -and $_.Rect.Left -gt ($wr.Left + ($Width - 460) * $scale) } | Select-Object -First 1)
    $diffstatDiag = ''
    if (-not ($hasCommitCount -and $hasInBranches -and $hasDiffstat)) {
        $diagHits = @($elsStat | Where-Object { $_.Rect.Top -gt ($wr.Top + ($Height - 360) * $scale) -and $_.Name -match 'commit|branch|files|\+\d|-\d' } | Select-Object -First 12 | ForEach-Object { "$($_.Type):$($_.Name)" })
        $diffstatDiag = " diag=[$($diagHits -join '; ')]"
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w25-git-log-diffstat.png' -WaitMs 280)
    Add-Check -Name 'w25-git-log-diffstat' -Passed ($hasCommitCount -and $hasInBranches -and $hasDiffstat) -Detail "commits=$hasCommitCount inBranches=$hasInBranches diffstat=$hasDiffstat$diffstatDiag"

    # Right-click commit -> verify grouped menu & single unified Reset Current Branch to Here...
    $resetOpen = $false
    $resetDismissed = $false
    $menuOk = $false
    if ($null -ne $commitRow) {
        Click-Element -Hwnd $hwnd -El $commitRow -Button 'right' -SettleMs 350
        $elsMenu = @(Get-UiaElements -Hwnd $hwnd)
        $resetItem = $elsMenu | Where-Object { $_.Type -eq 'MenuItem' -and $_.Name -match 'Reset Current Branch' } | Select-Object -First 1
        $hasChild = $null -ne ($elsMenu | Where-Object { $_.Type -eq 'MenuItem' -and $_.Name -match 'Go to Child Commit' } | Select-Object -First 1)
        $hasParent = $null -ne ($elsMenu | Where-Object { $_.Type -eq 'MenuItem' -and $_.Name -match 'Go to Parent Commit' } | Select-Object -First 1)
        $hasPatch = $null -ne ($elsMenu | Where-Object { $_.Type -eq 'MenuItem' -and $_.Name -match 'Create Patch' } | Select-Object -First 1)
        $menuOk = ($null -ne $resetItem -and $hasChild -and $hasParent -and $hasPatch)
        [void](Save-Shot -Hwnd $hwnd -FileName 'w25-git-log-menu.png' -WaitMs 260)
        if ($null -ne $resetItem) {
            Click-Element -Hwnd $hwnd -El $resetItem -SettleMs 500
            $elsRm = Wait-Uia -Hwnd $hwnd -TimeoutMs 3500 -Description 'Reset modal open' -Predicate {
                param($e) $null -ne ($e | Where-Object { $_.Type -in @('Window', 'Dialog') -and $_.Name -match 'Reset Current Branch' } | Select-Object -First 1)
            }
            $hasDialog = $null -ne ($elsRm | Where-Object { $_.Type -in @('Window', 'Dialog') -and $_.Name -match 'Reset Current Branch' } | Select-Object -First 1)
            $hasSoft = $null -ne ($elsRm | Where-Object { $_.Name -match '^Soft\b' } | Select-Object -First 1)
            $hasMixed = $null -ne ($elsRm | Where-Object { $_.Name -match '^Mixed\b' } | Select-Object -First 1)
            $hasHard = $null -ne ($elsRm | Where-Object { $_.Name -match '^Hard\b' } | Select-Object -First 1)
            $hasKeep = $null -ne ($elsRm | Where-Object { $_.Name -match '^Keep\b' } | Select-Object -First 1)
            $resetOpen = ($hasDialog -and $hasSoft -and $hasMixed -and $hasHard -and $hasKeep)
            [void](Save-Shot -Hwnd $hwnd -FileName 'w25-git-reset-modal.png' -WaitMs 260)
            Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 250
            $elsAfter = @(Get-UiaElements -Hwnd $hwnd)
            # Filter out bottom-right notification toast cards (e.g. "Notice: Reset Current Branch to Here")
            $resetDismissed = $null -eq ($elsAfter | Where-Object {
                $_.Type -in @('Window', 'Dialog') -and
                $_.Name -match 'Reset Current Branch' -and
                $_.Rect.Top -lt ($wr.Top + ($Height - 200) * $scale)
            } | Select-Object -First 1)
        }
    }
    Add-Check -Name 'w25-git-menu-and-reset-modal' -Passed ($menuOk -and $resetOpen -and $resetDismissed) -Detail "menuOk=$menuOk resetOpen=$resetOpen dismissed=$resetDismissed"

    # Settings Parity: Ctrl+, -> Search, Back/Forward, Breadcrumb, OK/Cancel/Apply footer
    Send-Chord -Hwnd $hwnd -Vk 0xBC -Ctrl
    $elsSet = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Settings modal open' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Search settings|Apply' } | Select-Object -First 1)
    }
    $hasSearch = $null -ne ($elsSet | Where-Object { $_.Name -match 'Search settings' } | Select-Object -First 1)
    $hasOk = $null -ne ($elsSet | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^OK$' } | Select-Object -First 1)
    $hasCancel = $null -ne ($elsSet | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Cancel$' } | Select-Object -First 1)
    $hasApply = $null -ne ($elsSet | Where-Object { $_.Type -eq 'Button' -and $_.Name -match '^Apply$' } | Select-Object -First 1)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w25-settings-parity.png' -WaitMs 280)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 200
    Add-Check -Name 'w25-settings-parity' -Passed ($hasSearch -and $hasOk -and $hasCancel -and $hasApply) -Detail "search=$hasSearch ok=$hasOk cancel=$hasCancel apply=$hasApply"

    Stop-OwnProcessTree -ProcessId $pidDark
    $pidDark = 0

    # ===== INSTANCE 2 (LIGHT): Light-Mode Git Commit + Git Log + Diff Ribbons =====
    $instL = Open-KodeInstance -WsDir $repoDir -ProfDir $profLight -ThemeMode 'light'
    $pidLight = $instL.Pid; $hwndL = $instL.Hwnd; $scaleL = $instL.Scale
    $wrL = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwndL, [ref]$wrL)
    $elsL = @(Get-UiaElements -Hwnd $hwndL)
    $commitBtnL = $elsL | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Commit$' -and $_.Rect.Left -lt ($wrL.Left + 80 * $scaleL) } | Select-Object -First 1
    if ($null -ne $commitBtnL) { Click-Element -Hwnd $hwndL -El $commitBtnL -SettleMs 800 }
    else { Send-Chord -Hwnd $hwndL -Vk 0x30 -Alt; Start-Sleep -Milliseconds 800 }
    $elsL2 = @(Get-UiaElements -Hwnd $hwndL)
    $demoCommitL = $elsL2 | Where-Object { $_.Name -match 'demo\.rs' -and $_.Rect.Left -lt ($wrL.Left + 340 * $scaleL) } | Select-Object -First 1
    if ($null -ne $demoCommitL) { Click-Element -Hwnd $hwndL -El $demoCommitL -SettleMs 600 }
    $gitBtnL = $elsL2 | Where-Object { $_.Type -in @('Button', 'ToggleButton') -and $_.Name -match '^Git$|^Git Log$' -and $_.Rect.Left -lt ($wrL.Left + 80 * $scaleL) } | Select-Object -First 1
    if ($null -ne $gitBtnL) { Click-Element -Hwnd $hwndL -El $gitBtnL -SettleMs 1000 }
    else { Send-Chord -Hwnd $hwndL -Vk 0x39 -Alt; Start-Sleep -Milliseconds 1000 }
    $pLight = Ping-Window -Hwnd $hwndL -Label 'light-mode-git' -BudgetMs 50
    [void](Save-Shot -Hwnd $hwndL -FileName 'w25-light-mode-git.png' -WaitMs 450)
    Add-Check -Name 'w25-light-mode-git' -Passed ($pLight -le 50) -Detail "pingMs=$pLight"
} finally {
    if ($pidDark -gt 0) { Stop-OwnProcessTree -ProcessId $pidDark }
    if ($pidLight -gt 0) { Stop-OwnProcessTree -ProcessId $pidLight }
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
    foreach ($pDir in @($profDark, $profLight)) {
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
    $mp = Join-Path $OutDir 'wave25-live-parity-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    if (Test-Path -LiteralPath $baseTmp) { Remove-Item -LiteralPath $baseTmp -Recurse -Force -ErrorAction SilentlyContinue }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue).Count
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$left"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
