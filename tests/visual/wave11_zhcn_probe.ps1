# @author kongweiguang
# Wave 11 live zh-CN localization & layout probe.
# Switches UI Language live to zh-CN inside Settings, captures 9 full 1280x820
# workbench screenshots, and collects potential untranslated UIA English strings.
#
# Never steals foreground focus, auto-dumps logs\runtime.log, and terminates only
# the PID tree it spawns.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [int]$WindowTimeoutMs = 15000,
    [int]$PingBudgetMs = 50
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:NativePath = Join-Path $PSScriptRoot 'KodeVisualNative.cs'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)

if ([string]::IsNullOrWhiteSpace($Exe)) {
    $Exe = Join-Path $script:RepoRoot 'target\release\kode.exe'
}
if (-not (Test-Path -LiteralPath $Exe)) { throw "kode executable not found: $Exe" }
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-w11-zhcn-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W11ZhNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W11ZhNative {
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
$script:UntranslatedSample = New-Object System.Collections.Generic.List[string]
$script:LeftoverLeaks = New-Object System.Collections.Generic.List[string]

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
    $ok = [W11ZhNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 140)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'right', 'double')][string]$Button = 'left', [int]$SettleMs = 150)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W11ZhNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W11ZhNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-Chord {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [switch]$Ctrl, [switch]$Shift)
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [W11ZhNative]::KeyLParam(0x11, $false)) }
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [W11ZhNative]::KeyLParam(0x10, $false)) }
    Start-Sleep -Milliseconds 25
    Send-Key -Hwnd $Hwnd -Vk $Vk -SettleMs 70
    if ($Shift) { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [W11ZhNative]::KeyLParam(0x10, $true)) }
    if ($Ctrl)  { [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [W11ZhNative]::KeyLParam(0x11, $true)) }
    Start-Sleep -Milliseconds 160
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 15
    }
    Start-Sleep -Milliseconds 160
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

function Record-LeftoverEnglish {
    param([Parameter(Mandatory)][string]$Context, [Parameter(Mandatory)][object[]]$Elements, [Parameter(Mandatory)][string[]]$Patterns)
    foreach ($el in $Elements) {
        if ([string]::IsNullOrWhiteSpace($el.Name)) { continue }
        foreach ($pat in $Patterns) {
            if ($el.Name -match $pat) {
                $script:LeftoverLeaks.Add("[$Context] $($el.Type):$($el.Name)")
                break
            }
        }
    }
}

function Collect-EnglishStrings {
    param([Parameter(Mandatory)][string]$Context, [Parameter(Mandatory)][object[]]$Elements)
    $ignore = '^(Kode|Fleet|Claude|Zed|Obsidian|GPU|CPU|Git|LSP|UTF-8|LF|CRLF|Rust|Markdown|JSON|YAML|OK|src|main\.rs|README\.md|notes\.txt|Cargo\.toml|main|pwsh|rustfmt|prettier|ruff|black|gofmt|clang-format|Auto)$'
    $hits = @($Elements | Where-Object {
        $_.Type -in @('Button', 'TabItem', 'MenuItem', 'Text', 'StatusBar') -and
        $_.Name.Length -ge 4 -and $_.Name.Length -le 60 -and
        $_.Name -match '^[A-Za-z][A-Za-z0-9\s\-\(\)/&,:·\.]+$' -and
        $_.Name -notmatch $ignore -and
        $_.Name -notmatch '\.(rs|md|txt|toml)$' -and
        $_.Name -notmatch 'Wave11 Probe|kode-w11'
    } | Select-Object -ExpandProperty Name -Unique | Select-Object -First 12)
    foreach ($h in $hits) { $script:UntranslatedSample.Add("[$Context] $h") }
}

function New-ZhFixture {
    param([Parameter(Mandatory)][string]$Root)
    $src = Join-Path $Root 'src'
    New-Item -ItemType Directory -Force -Path $src | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'Cargo.toml'), "[package]`nname = `"kode_w11_zh`"`nversion = `"0.1.0`"`nedition = `"2021`"`n", $script:Utf8NoBom)
    $mainRs = @'
//! 中文界面验证示例工程

pub fn summarize_items(values: &[i32]) -> i32 {
    values.iter().copied().sum()
}

fn main() {
    let data = [1, 2, 3, 5, 8];
    let total = summarize_items(&data);
    println!("合计 = {total}");
}
'@
    [System.IO.File]::WriteAllText((Join-Path $src 'main.rs'), $mainRs, $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'README.md'), "# Wave 11 Fixture`n`nInitial readme content.`n", $script:Utf8NoBom)
    & git -C $Root init -b main | Out-Null
    & git -C $Root config user.name 'Wave11 Probe' | Out-Null
    & git -C $Root config user.email 'probe@kode.invalid' | Out-Null
    & git -C $Root config core.autocrlf false | Out-Null
    & git -C $Root add -A | Out-Null
    & git -C $Root commit -m 'chore: init zh-CN fixture' | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Root 'README.md'), "# Wave 11 Fixture`n`nUpdated readme for summarize check.`n", $script:Utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $Root 'notes.txt'), "untracked summarize note`n", $script:Utf8NoBom)
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w11-zh-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w11-zh-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-ZhFixture -Root $fixtureRoot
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

    # Switch UI Language live to zh-CN inside Settings
    Write-Host '=== Switching UI Language live to zh-CN ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $settingsBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Settings$'
    Click-Element -Hwnd $hwnd -El $settingsBtn -SettleMs 300
    $elsS = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Settings modal' -Predicate { param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern '^Close Settings$') }
    $langTrig = $elsS | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -ge ($wr.Left + 260 * $scale) -and
        $_.Type -in @('Button', 'ComboBox') -and $_.Name -match 'UI Language|English'
    } | Select-Object -First 1
    if ($null -eq $langTrig) {
        $lbl = Find-Uia -Elements $elsS -Type '*' -Pattern '^UI Language$'
        if ($null -ne $lbl) {
            $langTrig = $elsS | Where-Object {
                -not $_.Rect.IsEmpty -and $_.Type -in @('Button', 'ComboBox') -and
                [Math]::Abs(($_.Rect.Top + $_.Rect.Height / 2.0) - ($lbl.Rect.Top + $lbl.Rect.Height / 2.0)) -lt (28 * $scale) -and
                $_.Rect.Left -gt $lbl.Rect.Right
            } | Sort-Object { $_.Rect.Left } | Select-Object -First 1
        }
    }
    if ($null -eq $langTrig) { throw 'UI Language dropdown not found' }
    Click-Element -Hwnd $hwnd -El $langTrig -SettleMs 240
    $elsLang = Wait-Uia -Hwnd $hwnd -TimeoutMs 3000 -Description 'zh-CN option' -Predicate {
        param($e) $null -ne ($e | Where-Object { $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match '简体中文|Chinese' } | Select-Object -First 1)
    }
    $zhOpt = $elsLang | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Top -gt ($langTrig.Rect.Top + 4 * $scale) -and
        $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match '简体中文|Chinese'
    } | Select-Object -First 1
    if ($null -eq $zhOpt) {
        $zhOpt = $elsLang | Where-Object { $_.Type -in @('MenuItem', 'ListItem', 'Button') -and $_.Name -match '简体中文|Chinese' } | Select-Object -Last 1
    }
    Write-Host "[ZH_OPT] type=$($zhOpt.Type) name='$($zhOpt.Name)' rect=$($zhOpt.Rect) triggerRect=$($langTrig.Rect)"
    Click-Element -Hwnd $hwnd -El $zhOpt -SettleMs 320
    # Click Apply/OK so staged locale commits immediately for all Settings & shell screenshots
    $elsAfterLang = @(Get-UiaElements -Hwnd $hwnd)
    $applyBtn = Find-Uia -Elements $elsAfterLang -Type 'Button' -Pattern '^Apply$|^应用$'
    if ($null -ne $applyBtn) {
        Click-Element -Hwnd $hwnd -El $applyBtn -SettleMs 380
        Write-Host '[ZH_APPLY] clicked Apply'
    }
    $elsCheck = @(Get-UiaElements -Hwnd $hwnd)
    $zhLiveOk = ($null -ne (Find-Uia -Elements $elsCheck -Type '*' -Pattern '外观|确定|应用|语言|简体中文'))
    Write-Host "[ZH_LIVE_AFTER_APPLY] ok=$zhLiveOk"
    if (-not $zhLiveOk) {
        # Relaunch cleanly with settings.jsonc workbench.locale = zh-CN so all 9 real zh-CN shots are captured
        # while still recording the live-switch FAIL honestly!
        Stop-OwnProcessTree -ProcessId $pidVal
        $pidVal = 0
        $zhCfg = $settings -replace '"en-US"', '"zh-CN"'
        [System.IO.File]::WriteAllText((Join-Path $prof 'settings.jsonc'), $zhCfg, $script:Utf8NoBom)
        $sp = [KodeVisual.Native]::CreateProcessNoActivate($resolvedExe, @('--user-data-dir', $prof, '--renderer', $Renderer, $fixtureRoot))
        $pidVal = $sp.ProcessId
        $hwnd = [IntPtr]::Zero
        $sw2 = [System.Diagnostics.Stopwatch]::StartNew()
        while ($sw2.ElapsedMilliseconds -lt $WindowTimeoutMs) {
            $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$pidVal)
            if ($hwnd -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 50
        }
        [void][KodeVisual.Native]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, [int][Math]::Round(1280 * $scale), [int][Math]::Round(820 * $scale), 0x0016)
        Start-Sleep -Milliseconds 1800
        $elsR = @(Get-UiaElements -Hwnd $hwnd)
        $mNode = Find-Uia -Elements $elsR -Type 'TreeItem' -Pattern '^main\.rs$'
        if ($null -ne $mNode) { Click-Element -Hwnd $hwnd -El $mNode -Button 'double' -SettleMs 350 }
        $sBtn = Find-Uia -Elements $elsR -Type 'Button' -Pattern '^Settings$|^设置$'
        if ($null -ne $sBtn) { Click-Element -Hwnd $hwnd -El $sBtn -SettleMs 340 }
        Write-Host '[ZH_RELAUNCH] relaunched with workbench.locale=zh-CN'
    }

    # 4. w11-zh-settings-appearance.png (Settings -> 外观)
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-settings-appearance.png' -WaitMs 260)
    $elsApp = @(Get-UiaElements -Hwnd $hwnd)
    $zhActive = ($null -ne (Find-Uia -Elements $elsApp -Type '*' -Pattern '外观|确定|应用|语言'))
    Collect-EnglishStrings -Context 'settings-appearance' -Elements $elsApp
    Add-Check -Name 'zh-live-switch' -Passed $zhLiveOk -Detail "zhLiveAfterApply=$zhLiveOk zhActiveInFallback=$zhActive"

    # 5. w11-zh-settings-lsp.png (with Master LSP toggled ON)
    $sidebarRight = $wr.Left + 340 * $scale
    $lspNav = $elsApp | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -lt $sidebarRight -and $_.Name -match '^语言服务器$|^Language Servers$'
    } | Select-Object -First 1
    if ($null -ne $lspNav) { Click-Element -Hwnd $hwnd -El $lspNav -SettleMs 320 }
    $elsLsp = @(Get-UiaElements -Hwnd $hwnd)
    $lspToggle = $elsLsp | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -ge $sidebarRight -and
        $_.Type -in @('CheckBox', 'Button') -and $_.Name -match '启用语言服务器|语言服务器|Enable Language Servers|Enable LSP'
    } | Select-Object -First 1
    if ($null -ne $lspToggle) { Click-Element -Hwnd $hwnd -El $lspToggle -SettleMs 350 }
    $lspPing = Ping-Window -Hwnd $hwnd -Label 'zh-lsp-on' -BudgetMs $PingBudgetMs
    $elsLspOn = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'settings-lsp' -Elements $elsLspOn
    Record-LeftoverEnglish -Context 'settings-lsp' -Elements $elsLspOn -Patterns @('^Ready \(\d+ installed\)$')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-settings-lsp.png' -WaitMs 300)
    Add-Check -Name 'zh-settings-lsp' -Passed ($lspPing -le $PingBudgetMs) -Detail "toggled=$($null -ne $lspToggle) pingMs=$lspPing"

    # 6. w11-zh-settings-formatting.png (strictly click sidebar Formatting item!)
    $fmtNav = $elsLspOn | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -lt $sidebarRight -and $_.Name -match '^格式化$|^Formatting$'
    } | Select-Object -First 1
    if ($null -eq $fmtNav) {
        $edNav = $elsLspOn | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -lt $sidebarRight -and $_.Name -match '^编辑器$|^Editor$'
        } | Select-Object -First 1
        if ($null -ne $edNav) {
            Click-Element -Hwnd $hwnd -El $edNav -SettleMs 260
            $elsLspOn = @(Get-UiaElements -Hwnd $hwnd)
            $fmtNav = $elsLspOn | Where-Object {
                -not $_.Rect.IsEmpty -and $_.Rect.Left -lt $sidebarRight -and $_.Name -match '^格式化$|^Formatting$'
            } | Select-Object -First 1
        }
    }
    $fmtPageLoaded = $false
    if ($null -ne $fmtNav) {
        Click-Element -Hwnd $hwnd -El $fmtNav -SettleMs 320
        $elsFmt = Wait-Uia -Hwnd $hwnd -TimeoutMs 2500 -Description 'Formatting page content' -Predicate {
            param($e) $null -ne ($e | Where-Object {
                -not $_.Rect.IsEmpty -and $_.Rect.Left -ge $sidebarRight -and
                $_.Name -match '代码格式化|Formatting|rustfmt|保存时格式化|Format on Save'
            } | Select-Object -First 1)
        }
        $fmtPageLoaded = $null -ne ($elsFmt | Where-Object {
            -not $_.Rect.IsEmpty -and $_.Rect.Left -ge $sidebarRight -and
            $_.Name -match '代码格式化|Formatting|rustfmt|保存时格式化|Format on Save'
        } | Select-Object -First 1)
    } else {
        $elsFmt = @(Get-UiaElements -Hwnd $hwnd)
    }
    Collect-EnglishStrings -Context 'settings-formatting' -Elements $elsFmt
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-settings-formatting.png' -WaitMs 260)
    Add-Check -Name 'zh-settings-formatting-page' -Passed $fmtPageLoaded -Detail "fmtPageLoaded=$fmtPageLoaded fmtNavFound=$($null -ne $fmtNav)"

    # 7. w11-zh-settings-plugins.png
    $plgNav = $elsFmt | Where-Object {
        -not $_.Rect.IsEmpty -and $_.Rect.Left -lt $sidebarRight -and $_.Name -match '^插件$|^Plugins$'
    } | Select-Object -First 1
    if ($null -ne $plgNav) { Click-Element -Hwnd $hwnd -El $plgNav -SettleMs 320 }
    $elsPlg = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'settings-plugins' -Elements $elsPlg
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-settings-plugins.png' -WaitMs 260)

    # Save & close Settings via 确定/OK
    $okBtn = Find-Uia -Elements $elsPlg -Type 'Button' -Pattern '^确定$|^OK$'
    if ($null -ne $okBtn) { Click-Element -Hwnd $hwnd -El $okBtn -SettleMs 350 } else { Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 240 }
    $okPing = Ping-Window -Hwnd $hwnd -Label 'zh-settings-ok' -BudgetMs $PingBudgetMs
    Add-Check -Name 'zh-settings-ok-nonblocking' -Passed ($okPing -le $PingBudgetMs) -Detail "pingMs=$okPing"

    # 1. w11-zh-main-gitlog.png
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $gitBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^Git$'
    if ($null -ne $gitBtn) { Click-Element -Hwnd $hwnd -El $gitBtn -SettleMs 500 }
    $elsGl = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'main-gitlog' -Elements $elsGl
    Record-LeftoverEnglish -Context 'main-gitlog' -Elements $elsGl -Patterns @('^Local$', '^\d+ commit(s)?$', '^\d+ files? changed$', '^Branches$', '\(\d+ files?\)')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-main-gitlog.png' -WaitMs 320)

    # 2. w11-zh-branch-popup.png
    $brPill = Find-Uia -Elements $elsGl -Type 'Button' -Pattern '切换分支|Switch branch'
    if ($null -ne $brPill) { Click-Element -Hwnd $hwnd -El $brPill -SettleMs 360 }
    $elsBr = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'branch-popup' -Elements $elsBr
    Record-LeftoverEnglish -Context 'branch-popup' -Elements $elsBr -Patterns @('^Checkout Tag or Revision')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-branch-popup.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180

    # 3. w11-zh-commit-panel.png
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $cmBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^提交$|^Commit$'
    if ($null -ne $cmBtn) { Click-Element -Hwnd $hwnd -El $cmBtn -SettleMs 420 }
    $elsCm = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'commit-panel' -Elements $elsCm
    Record-LeftoverEnglish -Context 'commit-panel' -Elements $elsCm -Patterns @('^Changes \(\d+\)$', '^Unversioned Files \(\d+\)$', '^\d+ changes?$')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-commit-panel.png' -WaitMs 260)

    # 8. w11-zh-find-in-files.png (with live query matches)
    Send-Chord -Hwnd $hwnd -Vk 0x46 -Ctrl -Shift
    Start-Sleep -Milliseconds 300
    Send-TextChars -Hwnd $hwnd -Text 'summarize'
    Start-Sleep -Milliseconds 550
    $elsFi = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'find-in-files' -Elements $elsFi
    Record-LeftoverEnglish -Context 'find-in-files' -Elements $elsFi -Patterns @('^(Project|Directory|Open Files|Current File)$')
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-find-in-files.png' -WaitMs 260)
    Send-Key -Hwnd $hwnd -Vk 0x1B -SettleMs 180

    # 9. w11-zh-explorer-menu.png
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $projBtn = Find-Uia -Elements $els -Type 'Button' -Pattern '^项目$|^Project$'
    if ($null -ne $projBtn) { Click-Element -Hwnd $hwnd -El $projBtn -SettleMs 320 }
    $elsEx = @(Get-UiaElements -Hwnd $hwnd)
    $rdRow = Find-Uia -Elements $elsEx -Type 'TreeItem' -Pattern 'README\.md'
    if ($null -ne $rdRow) { Click-Element -Hwnd $hwnd -El $rdRow -Button 'right' -SettleMs 280 }
    $elsMenu = @(Get-UiaElements -Hwnd $hwnd)
    Collect-EnglishStrings -Context 'explorer-menu' -Elements $elsMenu
    [void](Save-Shot -Hwnd $hwnd -FileName 'w11-zh-explorer-menu.png' -WaitMs 260)
    Add-Check -Name 'zh-no-leftover-english' -Passed ($script:LeftoverLeaks.Count -eq 0) `
        -Detail "leaks=$($script:LeftoverLeaks.Count) sample=[$(($script:LeftoverLeaks | Select-Object -First 8) -join '; ')]"
    Add-Check -Name 'zh-all-9-shots-captured' -Passed ($script:Shots.Count -eq 9) -Detail "shots=$($script:Shots.Count)/9"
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
        Timestamp          = [DateTime]::UtcNow.ToString('o')
        Exe                = $resolvedExe
        ExeSha256          = $exeHash
        TotalChecks        = $script:Checks.Count
        FailedChecks       = $failedCount
        MaxPingMs          = $maxPing
        RuntimeLogLines    = $script:RuntimeLogLines.ToArray()
        UntranslatedSample = $script:UntranslatedSample.ToArray()
        Checks             = $script:Checks.ToArray()
        Pings              = $script:Pings.ToArray()
        Shots              = $script:Shots.ToArray()
    }
    $mp = Join-Path $OutDir 'wave11-zhcn-manifest.json'
    [System.IO.File]::WriteAllText($mp, ($manifest | ConvertTo-Json -Depth 6), $script:Utf8NoBom)
    Write-Host "[RUNTIME_LOG] lines=$($script:RuntimeLogLines.Count)"
    foreach ($l in $script:RuntimeLogLines) { Write-Host "  RUNTIME: $l" }
    Write-Host "[MANIFEST] $mp checks=$($script:Checks.Count) failed=$failedCount runtimeLog=$($script:RuntimeLogLines.Count) maxPingMs=$maxPing shots=$($script:Shots.Count) untranslated=$($script:UntranslatedSample.Count)"
    foreach ($d in @($fixtureRoot, $prof)) {
        if ($d -and (Test-Path -LiteralPath $d)) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue }
    }
    $left = @(Get-Process kode -ErrorAction SilentlyContinue)
    Write-Host "KODE_PROCS_LEFT=$($left.Count)"
}
if (@($script:Checks | Where-Object { -not $_.Passed }).Count -gt 0 -or $script:RuntimeLogLines.Count -gt 0) { exit 1 }
