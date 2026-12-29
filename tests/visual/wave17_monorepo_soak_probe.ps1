# @author kongweiguang
# Wave 17 live discovery probe B: Real monorepo soak test.
# Launches kode.exe directly on c:\kong\personal-projects\kpui with a clean temp
# --user-data-dir so personal user settings are untouched:
#   1. Ctrl+Shift+F Find in Files for `AppRuntime` -> non-blocking (<50ms), click
#      match to jump straight to Rust file (w17-mono-find-in-files.png).
#   2. Git Log -> verify Repositories (4) -> rapidly switch across all 4 repos
#      (`kpui`, `kode`, `kpui-docs`, `.github`) -> ping <50ms (w17-mono-gitlog-4repos.png).
#   3. Multi-language tabs (.rs, .toml, .ps1, .md, .json) -> Tab right-click
#      (Pin / Unpin, Split Down, Close Others) & Editor right-click (Select All, Copy)
#      -> record RSS (WorkingSet64 MB) (w17-mono-multilang-split.png, w17-mono-editor-menu.png).
#
# Never steals foreground focus, auto-dumps logs\runtime.log, and terminates only
# the PID tree it spawns.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$Workspace = 'C:\kong\personal-projects\kpui',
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
if (-not (Test-Path -LiteralPath $Workspace)) { throw "workspace not found: $Workspace" }

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w17-monorepo-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W17MonoNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W17MonoNative {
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
$script:RssSamples = New-Object System.Collections.Generic.List[object]
$script:RuntimeLogLines = New-Object System.Collections.Generic.List[string]

function Add-Check {
    param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][bool]$Passed, [Parameter(Mandatory)][string]$Detail)
    $s = if ($Passed) { 'PASS' } else { 'FAIL' }
    Write-Host "[CHECK] $s $Name :: $Detail"
    $script:Checks.Add([pscustomobject]@{ Name = $Name; Passed = $Passed; Detail = $Detail })
}

function Sample-Rss {
    param([Parameter(Mandatory)][int]$ProcessId, [Parameter(Mandatory)][string]$Label)
    try {
        $p = Get-Process -Id $ProcessId -ErrorAction Stop
        $mb = [Math]::Round($p.WorkingSet64 / 1MB, 1)
        Write-Host "[RSS] $Label = ${mb} MB"
        $script:RssSamples.Add([pscustomobject]@{ Label = $Label; WorkingSetMB = $mb })
        return $mb
    } catch { return -1 }
}

function Ping-Window {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Label, [int]$BudgetMs = 50)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $res = [IntPtr]::Zero
    $ok = [W17MonoNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
        Start-Sleep -Milliseconds 180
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'right')][string]$Button = 'left', [int]$SettleMs = 180)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    if ($Button -eq 'right') {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]::Zero, $lp)
    } else {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    }
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Click-Element {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right')][string]$Button = 'left', [int]$SettleMs = 200)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W17MonoNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W17MonoNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift, [switch]$Alt)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W17MonoNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W17MonoNative]::KeyLParam(0x10, $false)) }
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x12, [W17MonoNative]::KeyLParam(0x12, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Alt)   { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x12, [W17MonoNative]::KeyLParam(0x12, $true)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W17MonoNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W17MonoNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 220
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 14
    }
    Start-Sleep -Milliseconds 180
}

function Quick-OpenFile {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Query)
    Send-Chord -Hwnd $Hwnd -Vk 0x4E -Ctrl -Shift # Ctrl+Shift+N
    Start-Sleep -Milliseconds 260
    Send-TextChars -Hwnd $Hwnd -Text $Query
    Start-Sleep -Milliseconds 480
    Send-Key -Hwnd $Hwnd -Vk 0x0D -SettleMs 420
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

$prof = Join-Path $env:TEMP ('kode-w17-mono-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash ws=$Workspace out=$OutDir"

try {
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
    $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $prof, '--renderer', $Renderer, $Workspace))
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
    [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round(1360 * $scale), [int][Math]::Round(860 * $scale), 0x0016)
    Start-Sleep -Milliseconds 2200
    $wr = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
    [void](Ping-Window -Hwnd $hwnd -Label 'startup' -BudgetMs 500)
    $rssStart = Sample-Rss -ProcessId $pidVal -Label 'startup'

    # ===== 1. Ctrl+Shift+F Find in Files for AppRuntime =====
    Write-Host '=== 1. Ctrl+Shift+F Find in Files (AppRuntime) ==='
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl -Shift # Ctrl+Shift+F
    Start-Sleep -Milliseconds 350
    Send-TextChars -Hwnd $hwnd -Text 'AppRuntime'
    $fifPingMax = 0
    for ($k = 0; $k -lt 4; $k++) {
        $p = Ping-Window -Hwnd $hwnd -Label "fif-search-poll-$k" -BudgetMs 50
        if ($p -gt $fifPingMax) { $fifPingMax = $p }
        Start-Sleep -Milliseconds 260
    }
    $elsFif = Wait-Uia -Hwnd $hwnd -TimeoutMs 10000 -Description 'Find in Files match row (^code/.*:\d+)' -Predicate {
        param($e)
        $null -ne ($e | Where-Object {
            $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
            -not $_.Rect.IsEmpty -and
            $_.Rect.Height -lt (60 * $scale) -and
            $_.Name -match '^code/.*:\d+'
        } | Select-Object -First 1)
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w17-mono-find-in-files.png' -WaitMs 260)
    $fifHit = $elsFif | Where-Object {
        $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
        -not $_.Rect.IsEmpty -and
        $_.Rect.Height -lt (60 * $scale) -and
        $_.Name -match '^code/.*:\d+'
    } | Select-Object -First 1
    $jumpedRs = $false
    if ($null -ne $fifHit) {
        Click-Element -Hwnd $hwnd -El $fifHit -SettleMs 500
        $elsAfterJump = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'jump to .rs tab' -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern '\.rs$') -or $null -ne (Find-Uia -Elements $e -Type 'Document' -Pattern '\.rs')
        }
        $jumpedRs = ($null -ne (Find-Uia -Elements $elsAfterJump -Type 'TabItem' -Pattern '\.rs$')) -or ($null -ne (Find-Uia -Elements $elsAfterJump -Type 'Document' -Pattern '\.rs'))
        if (-not $jumpedRs) {
            Send-Key -Hwnd $hwnd -Vk 0x0D -SettleMs 500
            $elsAfterJump = @(Get-UiaElements -Hwnd $hwnd)
            $jumpedRs = ($null -ne (Find-Uia -Elements $elsAfterJump -Type 'TabItem' -Pattern '\.rs$')) -or ($null -ne (Find-Uia -Elements $elsAfterJump -Type 'Document' -Pattern '\.rs'))
        }
    }
    Add-Check -Name 'w17-mono-find-in-files' -Passed ($null -ne $fifHit -and $jumpedRs -and $fifPingMax -lt 50) `
        -Detail "hitFound=$($null -ne $fifHit) hitName='$(if($fifHit){$fifHit.Name}else{''})' jumpedRs=$jumpedRs maxPingMs=$fifPingMax"
    # Ensure Find in Files dialog is dismissed before opening Git Log
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 220
    $null = Sample-Rss -ProcessId $pidVal -Label 'post-find-in-files'

    # ===== 2. Git Log Repositories (4) rapid switching =====
    Write-Host '=== 2. Git Log 4-Repo Rapid Switching ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Git$'
    if ($null -eq $gitBtn) { $gitBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Git Log$' }
    if ($null -eq $gitBtn) { $gitBtn = Find-Uia -Elements $els -Type 'ToggleButton' -Pattern 'Git' }
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 900 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt; Start-Sleep -Milliseconds 900 }
    # Ensure Log tab is active inside bottom Git dock once panel appears
    $elsGit = Wait-Uia -Hwnd $hwnd -TimeoutMs 10000 -Description 'Git dock opened' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Name -match 'Repositories|^Log$' -and $_.Rect.Top -gt ($wr.Top + 360 * $scale) } | Select-Object -First 1)
    }
    $logTab = $elsGit | Where-Object { $_.Type -in @('Button', 'TabItem') -and $_.Name -match '^Log$' -and $_.Rect.Top -gt ($wr.Top + 360 * $scale) } | Select-Object -First 1
    if ($null -ne $logTab) { Click-Element -Hwnd $hwnd -El $logTab -SettleMs 500 }
    $repoNames = @('kpui', 'kode', 'kpui-docs', '\.github')
    $elsGitReady = Wait-Uia -Hwnd $hwnd -TimeoutMs 12000 -Description 'All 4 Git Log repositories visible' -Predicate {
        param($e)
        $found = 0
        foreach ($rn in $repoNames) {
            $hit = $e | Where-Object {
                $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
                $_.Rect.Top -gt ($wr.Top + 380 * $scale) -and
                $_.Rect.Left -lt ($wr.Left + 420 * $scale) -and
                $_.Name -match ("^" + $rn + "(\s|$)")
            } | Select-Object -First 1
            if ($null -ne $hit) { $found++ }
        }
        return ($found -ge 4)
    }
    $repoFoundList = New-Object System.Collections.Generic.List[string]
    $repoMaxPing = 0
    $repoHeader = Find-Uia -Elements $elsGitReady -Type '*' -Pattern 'Repositories\s*\(\d+\)'
    $repoHeaderText = if ($null -ne $repoHeader) { $repoHeader.Name } else { '' }
    for ($round = 0; $round -lt 2; $round++) {
        foreach ($rn in $repoNames) {
            $elsG = @(Get-UiaElements -Hwnd $hwnd)
            $rBtn = $elsG | Where-Object {
                $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
                $_.Rect.Top -gt ($wr.Top + 380 * $scale) -and
                $_.Rect.Left -lt ($wr.Left + 420 * $scale) -and
                $_.Name -match ("^" + $rn + "(\s|$)")
            } | Select-Object -First 1
            if ($null -ne $rBtn) {
                if ($round -eq 0) { $repoFoundList.Add($rBtn.Name) }
                Click-Element -Hwnd $hwnd -El $rBtn -SettleMs 220
                $rp = Ping-Window -Hwnd $hwnd -Label "repo-$rn-r$round" -BudgetMs 50
                if ($rp -gt $repoMaxPing) { $repoMaxPing = $rp }
            }
        }
    }
    [void](Save-Shot -Hwnd $hwnd -FileName 'w17-mono-gitlog-4repos.png' -WaitMs 350)
    Add-Check -Name 'w17-mono-gitlog-4repos' -Passed ($repoFoundList.Count -ge 4 -and $repoMaxPing -lt 50) `
        -Detail "header='$repoHeaderText' reposFound=$($repoFoundList.Count) names='$(($repoFoundList -join ','))' maxPingMs=$repoMaxPing"
    # Close Git Log bottom panel cleanly and confirm dismissed before Quick Open
    $elsPreClose = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtnClose = Find-Uia -Elements $elsPreClose -Type 'Button' -Pattern '^Git$'
    if ($null -eq $gitBtnClose) { $gitBtnClose = Find-Uia -Elements $elsPreClose -Type 'Button' -Pattern '^Git Log$' }
    if ($null -ne $gitBtnClose) { Click-Element -Hwnd $hwnd -El $gitBtnClose -SettleMs 350 }
    else { Send-Chord -Hwnd $hwnd -Vk 0x39 -Alt; Start-Sleep -Milliseconds 350 }
    $null = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Git Log dock dismissed' -Predicate {
        param($e) $null -eq ($e | Where-Object { $_.Name -match 'Search branches or tags' } | Select-Object -First 1)
    }
    $null = Sample-Rss -ProcessId $pidVal -Label 'post-gitlog-4repos'

    # ===== 3. Multi-language tabs, Tab right-click (Pin, Split Down, Close Others) & Editor menu =====
    Write-Host '=== 3. Multi-language Tabs, Split Down & Context Menus ==='
    $filesToOpen = @('runtime.rs', 'Cargo.toml', 'daily_driver_e2e.ps1', 'AGENTS.md', 'package.json')
    foreach ($fn in $filesToOpen) { Quick-OpenFile -Hwnd $hwnd -Query $fn }
    Start-Sleep -Milliseconds 350
    $elsTabs = @(Get-UiaElements -Hwnd $hwnd)
    $tabItems = @($elsTabs | Where-Object { $_.Type -eq 'TabItem' -and $_.Rect.Top -lt ($wr.Top + 140 * $scale) -and $_.Name -notmatch '^Welcome$' })
    $tabNames = ($tabItems | ForEach-Object { $_.Name }) -join ','
    Write-Host "[TABS] count=$($tabItems.Count) names=$tabNames"

    # Tab right-click -> verify Pin / Unpin, Split Down, Close Others -> click Pin / Unpin
    $pinOk = $false; $splitOk = $false; $menuItemsStr = ''
    if ($tabItems.Count -ge 2) {
        $targetTab = $tabItems[0]
        Click-Element -Hwnd $hwnd -El $targetTab -Button 'right' -SettleMs 320
        $elsMenu = @(Get-UiaElements -Hwnd $hwnd)
        $mItems = @($elsMenu | Where-Object { $_.Type -eq 'MenuItem' })
        $menuItemsStr = ($mItems | ForEach-Object { $_.Name }) -join ' | '
        $pinItem = Find-Uia -Elements $mItems -Type 'MenuItem' -Pattern '^Pin / Unpin$'
        $splitItem = Find-Uia -Elements $mItems -Type 'MenuItem' -Pattern '^Split Down$'
        $closeOthersItem = Find-Uia -Elements $mItems -Type 'MenuItem' -Pattern '^Close Others$'
        $hasAllTabMenu = ($null -ne $pinItem -and $null -ne $splitItem -and $null -ne $closeOthersItem)
        if ($null -ne $pinItem) {
            Click-Element -Hwnd $hwnd -El $pinItem -SettleMs 300
            $pinOk = $true
        } else { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 140 }

        # Re-open tab menu and click Split Down
        $elsTabs2 = @(Get-UiaElements -Hwnd $hwnd)
        $targetTab2 = $elsTabs2 | Where-Object { $_.Type -eq 'TabItem' -and $_.Rect.Top -lt ($wr.Top + 140 * $scale) -and $_.Name -notmatch '^Welcome$' } | Select-Object -Last 1
        if ($null -ne $targetTab2) {
            Click-Element -Hwnd $hwnd -El $targetTab2 -Button 'right' -SettleMs 320
            $elsMenu2 = @(Get-UiaElements -Hwnd $hwnd)
            $splitItem2 = Find-Uia -Elements $elsMenu2 -Type 'MenuItem' -Pattern '^Split Down$'
            if ($null -ne $splitItem2) {
                Click-Element -Hwnd $hwnd -El $splitItem2 -SettleMs 480
                $splitOk = $true
            } else { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 140 }
        }
        $elsSplit = @(Get-UiaElements -Hwnd $hwnd)
        $docs = @($elsSplit | Where-Object { $_.Type -eq 'Document' -and -not $_.Rect.IsEmpty } | Sort-Object { $_.Rect.Top })
        $stackedTopOverBottom = $false
        $splitDetail = "docs=$($docs.Count)"
        if ($docs.Count -ge 2) {
            $topDelta = [Math]::Round($docs[1].Rect.Top - $docs[0].Rect.Top, 0)
            $leftDelta = [Math]::Round([Math]::Abs($docs[1].Rect.Left - $docs[0].Rect.Left), 0)
            $stackedTopOverBottom = ($topDelta -gt (100 * $scale)) -and ($leftDelta -lt (60 * $scale))
            $splitDetail = "docs=$($docs.Count) topDelta=${topDelta}px leftDelta=${leftDelta}px"
        }
        [void](Save-Shot -Hwnd $hwnd -FileName 'w17-mono-multilang-split.png' -WaitMs 320)
        Add-Check -Name 'w17-mono-tab-menu-split' -Passed ($hasAllTabMenu -and $pinOk -and $splitOk -and $stackedTopOverBottom -and $tabItems.Count -ge 4) `
            -Detail "tabs=$($tabItems.Count) hasAllMenu=$hasAllTabMenu pinOk=$pinOk splitOk=$splitOk stacked=$stackedTopOverBottom $splitDetail"
    } else {
        [void](Save-Shot -Hwnd $hwnd -FileName 'w17-mono-multilang-split.png' -WaitMs 260)
        Add-Check -Name 'w17-mono-tab-menu-split' -Passed $false -Detail "tabs=$($tabItems.Count) names='$tabNames'"
    }

    # Editor right-click -> verify Select All & Copy
    $elsEd = @(Get-UiaElements -Hwnd $hwnd)
    $doc = Find-Uia -Elements $elsEd -Type 'Document' -Pattern '.*'
    $ex = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Left + 180 * $scale } else { $wr.Left + 560 * $scale }
    $ey = if ($null -ne $doc -and -not $doc.Rect.IsEmpty) { $doc.Rect.Top + 120 * $scale } else { $wr.Top + 220 * $scale }
    Click-Screen -Hwnd $hwnd -ScreenX $ex -ScreenY $ey -Button 'right' -SettleMs 320
    $elsEdMenu = @(Get-UiaElements -Hwnd $hwnd)
    $edMenuItems = @($elsEdMenu | Where-Object { $_.Type -eq 'MenuItem' })
    $edMenuStr = ($edMenuItems | ForEach-Object { $_.Name }) -join ' | '
    $hasSelectAll = $null -ne (Find-Uia -Elements $edMenuItems -Type 'MenuItem' -Pattern 'Select All')
    $hasCopy = $null -ne (Find-Uia -Elements $edMenuItems -Type 'MenuItem' -Pattern '^Copy$')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w17-mono-editor-menu.png' -WaitMs 260)
    Add-Check -Name 'w17-mono-editor-menu' -Passed ($hasSelectAll -and $hasCopy) `
        -Detail "selectAll=$hasSelectAll copy=$hasCopy menu='$edMenuStr'"
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 160

    # Tab right-click -> Close Others
    $elsBeforeClose = @(Get-UiaElements -Hwnd $hwnd)
    $tabsBefore = @($elsBeforeClose | Where-Object { $_.Type -eq 'TabItem' -and $_.Rect.Top -lt ($wr.Top + 140 * $scale) -and $_.Name -notmatch '^Welcome$' })
    $closeOthersOk = $false
    if ($tabsBefore.Count -ge 2) {
        Click-Element -Hwnd $hwnd -El $tabsBefore[-1] -Button 'right' -SettleMs 320
        $elsMenu3 = @(Get-UiaElements -Hwnd $hwnd)
        $coItem = Find-Uia -Elements $elsMenu3 -Type 'MenuItem' -Pattern '^Close Others$'
        if ($null -ne $coItem) {
            Click-Element -Hwnd $hwnd -El $coItem -SettleMs 380
            $elsAfterClose = @(Get-UiaElements -Hwnd $hwnd)
            $tabsAfter = @($elsAfterClose | Where-Object { $_.Type -eq 'TabItem' -and $_.Rect.Top -lt ($wr.Top + 140 * $scale) -and $_.Name -notmatch '^Welcome$' })
            $closeOthersOk = ($tabsAfter.Count -lt $tabsBefore.Count)
            Add-Check -Name 'w17-mono-close-others' -Passed $closeOthersOk -Detail "before=$($tabsBefore.Count) after=$($tabsAfter.Count)"
        } else {
            Add-Check -Name 'w17-mono-close-others' -Passed $false -Detail 'Close Others MenuItem missing'
        }
    }
    $rssEnd = Sample-Rss -ProcessId $pidVal -Label 'end-of-soak'
    Write-Host "[RSS_DELTA] start=${rssStart}MB end=${rssEnd}MB"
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
        Workspace       = $Workspace
        TotalChecks     = $script:Checks.Count
        FailedChecks    = $failedCount
        MaxPingMs       = $maxPing
        RssSamples      = $script:RssSamples.ToArray()
        RuntimeLogLines = $script:RuntimeLogLines.ToArray()
        Checks          = $script:Checks.ToArray()
        Pings           = $script:Pings.ToArray()
        Shots           = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir 'wave17-monorepo-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    if (Test-Path -LiteralPath $prof) { Remove-Item -LiteralPath $prof -Recurse -Force -ErrorAction SilentlyContinue }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
