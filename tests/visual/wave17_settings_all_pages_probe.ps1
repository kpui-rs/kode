# @author kongweiguang
# Wave 17 live discovery probe A: Settings completeness & localization audit.
# Captures all 6 remaining Settings pages in BOTH en-US and zh-CN (12 PNGs):
#   - w17-set-keymap-{en,zh}.png
#   - w17-set-editor-general-{en,zh}.png
#   - w17-set-editor-font-{en,zh}.png
#   - w17-set-vcs-{en,zh}.png
#   - w17-set-terminal-{en,zh}.png
#   - w17-set-about-{en,zh}.png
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
    $OutDir = Join-Path $env:TEMP ('kode-w17-settings-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W17SetNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W17SetNative {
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
$script:NavDump = New-Object System.Collections.Generic.List[object]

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
    $ok = [W17SetNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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

function Click-Screen {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [int]$SettleMs = 220)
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
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W17SetNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W17SetNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W17SetNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W17SetNative]::KeyLParam(0x10, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W17SetNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W17SetNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 260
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

function Find-NavButton {
    param([Parameter(Mandatory)][object[]]$Elements, [Parameter(Mandatory)][string]$Pattern, [double]$MaxRight)
    $hits = @($Elements | Where-Object {
        $_.Type -in @('Button', 'ListItem', 'TreeItem') -and
        -not $_.Rect.IsEmpty -and
        $_.Rect.Left -lt $MaxRight -and
        $_.Rect.Top -gt 60 -and
        $_.Name -match $Pattern
    } | Sort-Object { $_.Rect.Top })
    if ($hits.Count -gt 0) { return $hits[0] }
    return $null
}

function Run-LocalePass {
    param([Parameter(Mandatory)][string]$Locale, [Parameter(Mandatory)][string]$Tag)
    Write-Host "=== Settings Pass: $Locale ($Tag) ==="
    $fix = Join-Path $env:TEMP ('kode-w17-set-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $prof = Join-Path $env:TEMP ('kode-w17-set-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    $rec = Join-Path $prof 'recovery'
    $pidVal = 0
    $prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
    try {
        New-Item -ItemType Directory -Force -Path $fix, $prof, $rec | Out-Null
        [System.IO.File]::WriteAllText((Join-Path $fix 'README.md'), "# Settings Audit ($Locale)`n", $script:Utf8NoBom)
        $settings = @"
{
  "workbench.themeId": "kode-dark",
  "workbench.theme": "dark",
  "workbench.locale": "$Locale",
  "workbench.followSystemTheme": false,
  "editor.fontSize": 14,
  "editor.tabSize": 4,
  "terminal.confirmClose": "never",
  "lsp.enabled": false,
  "plugins.autoActivate": false
}
"@
        [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $settings, $script:Utf8NoBom)
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $rec, 'Process')
        $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $prof, '--renderer', $Renderer, $fix))
        $pidVal = $sp.ProcessId
        $hwnd = [IntPtr]::Zero
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        while ($sw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
            if ($null -eq (Get-Process -Id $pidVal -ErrorAction SilentlyContinue)) { throw "kode exited early ($Locale)" }
            $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$pidVal)
            if ($hwnd -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 50
        }
        if ($hwnd -eq [IntPtr]::Zero) { throw "main window not found ($Locale)" }
        $dpi = [int][KodeVisual.Native]::GetDpiForWindow($hwnd)
        if ($dpi -le 0) { $dpi = 96 }
        $scale = $dpi / 96.0
        [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round(1280 * $scale), [int][Math]::Round(820 * $scale), 0x0016)
        Start-Sleep -Milliseconds 1400
        $wr = New-Object KodeVisual.Native+RECT
        [void][KodeVisual.Native]::GetWindowRect($hwnd, [ref]$wr)
        $maxNavRight = $wr.Left + 460 * $scale

        # Open Settings via Ctrl+,
        Send-Chord -Hwnd $hwnd -Vk 0xBC -Ctrl
        Start-Sleep -Milliseconds 500
        [void](Ping-Window -Hwnd $hwnd -Label "settings-open-$Tag" -BudgetMs 50)

        $els = @(Get-UiaElements -Hwnd $hwnd)
        $navNames = @($els | Where-Object {
            $_.Type -in @('Button', 'ListItem', 'TreeItem') -and -not $_.Rect.IsEmpty -and
            $_.Rect.Left -gt ($wr.Left + 40 * $scale) -and $_.Rect.Left -lt $maxNavRight -and
            $_.Rect.Top -gt ($wr.Top + 70 * $scale)
        } | Sort-Object { $_.Rect.Top } | ForEach-Object { "$($_.Type):$($_.Name)" })
        $script:NavDump.Add([pscustomobject]@{ Locale = $Locale; NavItems = $navNames })
        Write-Host "[NAV:$Tag] $($navNames -join ' | ')"

        $pages = @(
            @{ Slug = 'keymap';         Pattern = '^(Keymap|快捷键|按键映射)$' },
            @{ Slug = 'editor-general'; Pattern = '^(General|常规)$'; Parent = '^(Editor|编辑器)$' },
            @{ Slug = 'editor-font';    Pattern = '^(Font & Indentation|字体与缩进)$'; Parent = '^(Editor|编辑器)$' },
            @{ Slug = 'vcs';            Pattern = '^(Version Control|版本控制|Git)$' },
            @{ Slug = 'terminal';       Pattern = '^(Terminal|终端)$' },
            @{ Slug = 'about';          Pattern = '^(About|关于|Plugins & About|插件与关于)$' }
        )

        foreach ($p in $pages) {
            $els = @(Get-UiaElements -Hwnd $hwnd)
            $btn = Find-NavButton -Elements $els -Pattern $p.Pattern -MaxRight $maxNavRight
            if ($null -eq $btn -and $p.ContainsKey('Parent')) {
                $par = Find-NavButton -Elements $els -Pattern $p.Parent -MaxRight $maxNavRight
                if ($null -ne $par) {
                    Click-Element -Hwnd $hwnd -El $par -SettleMs 320
                    $els = @(Get-UiaElements -Hwnd $hwnd)
                    $btn = Find-NavButton -Elements $els -Pattern $p.Pattern -MaxRight $maxNavRight
                }
            }
            $shotName = "w17-set-$($p.Slug)-$Tag.png"
            $clicked = $false
            if ($null -ne $btn) {
                Click-Element -Hwnd $hwnd -El $btn -SettleMs 320
                $clicked = $true
            }
            $ping = Ping-Window -Hwnd $hwnd -Label "settings-$($p.Slug)-$Tag" -BudgetMs 50
            [void](Save-Shot -Hwnd $hwnd -FileName $shotName -WaitMs 260)
            $matchedLabel = if ($null -ne $btn) { $btn.Name } else { '' }
            $leakMsg = ''
            $leakOk = $true
            if ($Tag -eq 'zh' -and $p.Slug -in @('keymap', 'about')) {
                $elsCheck = @(Get-UiaElements -Hwnd $hwnd)
                $allText = ($elsCheck | ForEach-Object { $_.Name }) -join "`n"
                if ($p.Slug -eq 'keymap') {
                    if ($allText -match 'Workbench: Recent Files') { $leakOk = $false; $leakMsg += ' leak=Workbench:RecentFiles' }
                    if ($allText -match 'Project / Git') { $leakOk = $false; $leakMsg += ' leak=Project/Git' }
                }
                if ($p.Slug -eq 'about') {
                    if ($allText -match '5-tier JSONC') { $leakOk = $false; $leakMsg += ' leak=5-tierJSONC' }
                }
            }
            Add-Check -Name "w17-set-$($p.Slug)-$Tag" -Passed ($clicked -and $leakOk -and $ping -le 50) `
                -Detail "clicked=$clicked label='$matchedLabel' leakOk=$leakOk$leakMsg pingMs=$ping shot=$shotName"
        }
    } finally {
        if ($pidVal -gt 0) { Stop-OwnProcessTree -ProcessId $pidVal }
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $prevRec, 'Process')
        $rtLog = Join-Path $prof 'logs\runtime.log'
        if (Test-Path -LiteralPath $rtLog) {
            Get-Content -LiteralPath $rtLog | ForEach-Object {
                if (-not [string]::IsNullOrWhiteSpace($_)) { $script:RuntimeLogLines.Add("[$Tag] $_") }
            }
        }
        foreach ($d in @($fix, $prof)) {
            if ($d -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
        }
    }
}

$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"
Run-LocalePass -Locale 'en-US' -Tag 'en'
Run-LocalePass -Locale 'zh-CN' -Tag 'zh'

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
    NavDump         = $script:NavDump.ToArray()
    Checks          = $script:Checks.ToArray()
    Pings           = $script:Pings.ToArray()
    Shots           = $script:Shots.ToArray()
}
$mp = Join-Path $OutDir 'wave17-settings-manifest.json'
[System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
$left = @(Get-Process kode -ErrorAction SilentlyContinue)
Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count)"
Write-Host "KODE_PROCS_LEFT=$($left.Count)"
if ($failedCount -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
