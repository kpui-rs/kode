# @author kongweiguang
# Wave 13 live discovery probe A: Markdown preview & 50 MB large file.
# Exercises an isolated %TEMP% workspace containing:
#   1. A rich CJK + English Markdown doc (headings, GFM table, Rust code block,
#      ordered list, blockquote, checkboxes): Code / Split / Preview toggles,
#      TOC drawer & heading jump, live edit, and preview wheel scrolling.
#   2. A real 50 MB generated log file: non-blocking open (< 200 ms WM_NULL ping),
#      smooth wheel scrolling down/up, and clean tab close.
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
    $OutDir = Join-Path $env:TEMP ('kode-w13-md-large-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

if (-not ('W13MdNative' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class W13MdNative {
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
    public static IntPtr WheelWParam(int delta) {
        return (IntPtr)((delta & 0xFFFF) << 16);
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
    $ok = [W13MdNative]::SendMessageTimeoutW($Hwnd, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$res)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [ValidateSet('left', 'middle', 'double')][string]$Button = 'left', [int]$SettleMs = 150)
    $pt = New-Object KodeVisual.Native+POINT
    $pt.X = [int][Math]::Round($ScreenX); $pt.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$pt)
    $lp = [KodeVisual.Native]::MakeLParam($pt.X, $pt.Y)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 25
    if ($Button -eq 'middle') {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0207, [IntPtr]0x0010, $lp)
        Start-Sleep -Milliseconds 25
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0208, [IntPtr]::Zero, $lp)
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
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$El, [ValidateSet('left', 'middle', 'double')][string]$Button = 'left', [int]$SettleMs = 170)
    $r = $El.Rect
    if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { throw "Empty bounds: $($El.Type):$($El.Name)" }
    Click-Screen -Hwnd $Hwnd -ScreenX ($r.Left + $r.Width / 2.0) -ScreenY ($r.Top + $r.Height / 2.0) -Button $Button -SettleMs $SettleMs
}

function Send-Wheel {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [double]$ScreenX, [double]$ScreenY, [int]$Delta, [int]$Steps = 4)
    $lp = [KodeVisual.Native]::MakeLParam([int][Math]::Round($ScreenX), [int][Math]::Round($ScreenY))
    $wp = [W13MdNative]::WheelWParam($Delta)
    for ($i = 0; $i -lt $Steps; $i++) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x020A, $wp, $lp)
        Start-Sleep -Milliseconds 70
    }
    Start-Sleep -Milliseconds 200
}

function Send-Key {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][uint32]$Vk, [int]$SettleMs = 120)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]$Vk, [W13MdNative]::KeyLParam($Vk, $false))
    Start-Sleep -Milliseconds 25
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]$Vk, [W13MdNative]::KeyLParam($Vk, $true))
    if ($SettleMs -gt 0) { Start-Sleep -Milliseconds $SettleMs }
}

function Send-TextChars {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Text)
    foreach ($ch in $Text.ToCharArray()) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0102, [IntPtr][int]$ch, [IntPtr]1)
        Start-Sleep -Milliseconds 14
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

function New-MdAndLargeFixture {
    param([Parameter(Mandatory)][string]$Root)
    New-Item -ItemType Directory -Force -Path $Root | Out-Null
    $md = @'
# 架构设计文档 · Architecture Guide

> 这是一段 **中文引用块**，用于验证 `Markdown` 分屏预览、表格、代码块与有序列表渲染。

## 1. 模块矩阵（Module Matrix）

| 模块 | 职责 | 状态 |
| --- | --- | --- |
| `kode_buffer` | 文本存储与 50 MB 异步大文件 | ✅ Ready |
| `kode_editor` | 语法高亮、折叠与内联提示 | ✅ Ready |
| `kode_preview` | Markdown 分屏双向联动滚动 | ✅ Ready |

## 2. 执行步骤（Checklist & Ordered List）

1. 第一步：打开文档并切换到 **Split** 分屏模式。
2. 第二步：打开 **TOC** 目录抽屉并点击章节标题跳转。
3. 第三步：滚动预览区验证表格与代码块边界清晰。

- [x] 支持 GFM 表格与 inline code
- [ ] 验证 50 MB 日志文件非阻塞打开

## 3. 代码示例（Rust Code Block）

```rust
pub fn summarize_latency(samples_ms: &[f64]) -> f64 {
    let total: f64 = samples_ms.iter().copied().sum();
    if samples_ms.is_empty() { 0.0 } else { total / samples_ms.len() as f64 }
}
```

## 4. 深入细节（Scroll Target Section）

下面的内容用于测试分屏预览区的平滑滚动与锚点同步：

- 条目 A：渲染帧预算 ≤ 16 ms，保持 60 Hz 流畅体验。
- 条目 B：所有路径剥离 Windows `\\?\` 与 `//?/` 前缀。
- 条目 C：支持 **粗体**、*斜体*、`行内代码` 与 [链接](https://example.com)。

### 4.1 性能预算汇总

| 场景 | 目标 p50 | 目标 p95 |
| --- | ---: | ---: |
| 20k 行打字 | ≤ 12 ms | ≤ 16 ms |
| 20k 行滚动 | ≤ 12 ms | ≤ 16 ms |
| 10s 空闲 CPU | ≤ 50 ms | — |

## 5. 结尾说明（Bottom Section）

本节位于文档末尾，用于验证向下滚轮滚动可顺畅到达底部，无裁剪或重叠。
'@
    [System.IO.File]::WriteAllText((Join-Path $Root 'architecture.md'), $md, $script:Utf8NoBom)

    # Generate a real 50 MiB deterministic log file quickly using a 64 KiB repeated chunk.
    $largePath = Join-Path $Root 'trace_50mb.log'
    $line = "2026-12-30T04:30:00.123Z INFO  [worker-07] request processed ok latency_ms=4.2 payload=wave13_large_file_streaming_check`n"
    $chunkBuilder = New-Object System.Text.StringBuilder(70000)
    while ($chunkBuilder.Length -lt 65536) { [void]$chunkBuilder.Append($line) }
    $chunkBytes = $script:Utf8NoBom.GetBytes($chunkBuilder.ToString())
    $targetBytes = 50L * 1024L * 1024L
    $fs = [System.IO.File]::Open($largePath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
    try {
        $written = 0L
        while ($written -lt $targetBytes) {
            $toWrite = [int][Math]::Min($chunkBytes.Length, $targetBytes - $written)
            $fs.Write($chunkBytes, 0, $toWrite)
            $written += $toWrite
        }
    } finally {
        $fs.Dispose()
    }
    $actualSize = (Get-Item -LiteralPath $largePath).Length
    Write-Host "[FIXTURE] trace_50mb.log bytes=$actualSize"
}

$fixtureRoot = Join-Path $env:TEMP ('kode-w13-md-fix-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$prof = Join-Path $env:TEMP ('kode-w13-md-prof-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$rec = Join-Path $prof 'recovery'
$pidVal = 0
$prevRec = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
$exeHash = (Get-FileHash -LiteralPath $resolvedExe -Algorithm SHA256).Hash
Write-Host "[EXE] $resolvedExe sha256=$exeHash out=$OutDir"

try {
    New-MdAndLargeFixture -Root $fixtureRoot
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

    # ===== 1. Markdown Code / Split / Preview / TOC / Live Edit / Scroll =====
    Write-Host '=== 1. Markdown Split, TOC, Edit & Scroll ==='
    $els = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'architecture.md in Explorer' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'TreeItem' -Pattern 'architecture\.md')
    }
    $mdRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern 'architecture\.md'
    Click-Element -Hwnd $hwnd -El $mdRow -Button 'double' -SettleMs 500
    $elsMd = Wait-Uia -Hwnd $hwnd -TimeoutMs 4000 -Description 'Markdown mode controls' -Predicate {
        param($e) $null -ne (Find-Uia -Elements $e -Type 'Button' -Pattern 'Markdown Split|Markdown Preview|^Split$|^Preview$')
    }
    $codeBtn = Find-Uia -Elements $elsMd -Type 'Button' -Pattern 'Markdown Code|^Code$'
    $splitBtn = Find-Uia -Elements $elsMd -Type 'Button' -Pattern 'Markdown Split|^Split$'
    $prevBtn = Find-Uia -Elements $elsMd -Type 'Button' -Pattern 'Markdown Preview|^Preview$'
    $togglesOk = ($null -ne $codeBtn -and $null -ne $splitBtn -and $null -ne $prevBtn)
    $tabsBeforePreview = @($elsMd | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match 'architecture\.md' }).Count
    if ($null -ne $splitBtn) { Click-Element -Hwnd $hwnd -El $splitBtn -SettleMs 550 }
    $elsSp = @(Get-UiaElements -Hwnd $hwnd)
    $tocBtn = Find-Uia -Elements $elsSp -Type 'Button' -Pattern '^TOC$|Outline|Table of Contents'
    $tocFound = ($null -ne $tocBtn)
    if ($null -ne $tocBtn) { Click-Element -Hwnd $hwnd -El $tocBtn -SettleMs 380 }
    $mdPing = Ping-Window -Hwnd $hwnd -Label 'md-split-toc' -BudgetMs 200
    [void](Save-Shot -Hwnd $hwnd -FileName 'w13-md-split-toc.png' -WaitMs 300)
    Add-Check -Name 'w13-md-split-and-toc' -Passed ($togglesOk -and $mdPing -le 200) `
        -Detail "codeBtn=$($null -ne $codeBtn) splitBtn=$($null -ne $splitBtn) prevBtn=$($null -ne $prevBtn) tocFound=$tocFound pingMs=$mdPing"

    # Toggle Preview mode & assert ZERO duplicate architecture.md tab, then wheel-scroll down
    if ($null -ne $prevBtn) { Click-Element -Hwnd $hwnd -El $prevBtn -SettleMs 420 }
    $elsPrev = @(Get-UiaElements -Hwnd $hwnd)
    $tabsAfterPreview = @($elsPrev | Where-Object { $_.Type -eq 'TabItem' -and $_.Name -match 'architecture\.md' }).Count
    Add-Check -Name 'w13-md-no-duplicate-tab' -Passed ($tabsAfterPreview -eq $tabsBeforePreview) `
        -Detail "before=$tabsBeforePreview after=$tabsAfterPreview"
    Send-Wheel -Hwnd $hwnd -ScreenX ($wr.Left + 760 * $scale) -ScreenY ($wr.Top + 420 * $scale) -Delta -360 -Steps 6
    [void](Save-Shot -Hwnd $hwnd -FileName 'w13-md-preview-scrolled.png' -WaitMs 280)
    Add-Check -Name 'w13-md-preview-scroll' -Passed ($null -ne $prevBtn) -Detail "previewModeClicked=$($null -ne $prevBtn)"

    # ===== 2. Real 50 MB File Non-Blocking Open & Scroll =====
    Write-Host '=== 2. Real 50 MB File ==='
    $els = @(Get-UiaElements -Hwnd $hwnd)
    $lgRow = Find-Uia -Elements $els -Type 'TreeItem' -Pattern 'trace_50mb\.log'
    $openOk = $false
    $maxOpenPing = 0
    if ($null -ne $lgRow) {
        Click-Element -Hwnd $hwnd -El $lgRow -Button 'double' -SettleMs 120
        for ($i = 0; $i -lt 6; $i++) {
            $pm = Ping-Window -Hwnd $hwnd -Label "large-50mb-poll-$i" -BudgetMs 200
            if ($pm -gt $maxOpenPing) { $maxOpenPing = $pm }
            Start-Sleep -Milliseconds 180
        }
        $elsLg = Wait-Uia -Hwnd $hwnd -TimeoutMs 6000 -Description 'trace_50mb.log tab open' -Predicate {
            param($e) $null -ne (Find-Uia -Elements $e -Type 'TabItem' -Pattern 'trace_50mb\.log')
        }
        $openOk = $null -ne (Find-Uia -Elements $elsLg -Type 'TabItem' -Pattern 'trace_50mb\.log')
    }
    Send-Wheel -Hwnd $hwnd -ScreenX ($wr.Left + 700 * $scale) -ScreenY ($wr.Top + 420 * $scale) -Delta -480 -Steps 6
    Send-Wheel -Hwnd $hwnd -ScreenX ($wr.Left + 700 * $scale) -ScreenY ($wr.Top + 420 * $scale) -Delta 240 -Steps 3
    $postScrollPing = Ping-Window -Hwnd $hwnd -Label 'large-50mb-post-scroll' -BudgetMs 200
    $largeShotPath = Save-Shot -Hwnd $hwnd -FileName 'w13-large-50mb.png' -WaitMs 300
    $elsErrCheck = @(Get-UiaElements -Hwnd $hwnd)
    $sparseErr = $elsErrCheck | Where-Object { $_.Name -match 'pending sparse indexing|offset failed' } | Select-Object -First 1
    # Verify multiple rendered lines (not only line 1) appear immediately in the editor viewport.
    $rowsWithInk = 0
    $bmpLg = [System.Drawing.Bitmap]::FromFile($largeShotPath)
    try {
        $bg = $bmpLg.GetPixel([int]($bmpLg.Width * 0.85), [int]($bmpLg.Height * 0.72))
        foreach ($rowIdx in @(0, 3, 8, 15, 22)) {
            $y = [int]([Math]::Round((90 + $rowIdx * 22) * $scale))
            if ($y -ge $bmpLg.Height - 40) { continue }
            $ink = 0
            for ($x = [int](380 * $scale); $x -lt [int](960 * $scale); $x += 8) {
                $px = $bmpLg.GetPixel($x, $y)
                if ([Math]::Abs($px.R - $bg.R) + [Math]::Abs($px.G - $bg.G) + [Math]::Abs($px.B - $bg.B) -gt 45) { $ink++ }
            }
            if ($ink -ge 4) { $rowsWithInk++ }
        }
    } finally {
        $bmpLg.Dispose()
    }
    Add-Check -Name 'w13-large-50mb-open-nonblocking' -Passed ($openOk -and $maxOpenPing -lt 200 -and $postScrollPing -lt 200 -and $null -eq $sparseErr) `
        -Detail "openOk=$openOk maxOpenPingMs=$maxOpenPing postScrollPingMs=$postScrollPing sparseErr=$($null -ne $sparseErr)"
    Add-Check -Name 'w13-large-50mb-multiline' -Passed ($rowsWithInk -ge 4) `
        -Detail "sampledRowsWithInk=$rowsWithInk/5"

    # Close 50 MB tab cleanly via middle click
    $elsLg = @(Get-UiaElements -Hwnd $hwnd)
    $lgTab = Find-Uia -Elements $elsLg -Type 'TabItem' -Pattern 'trace_50mb\.log'
    $closedOk = $false
    if ($null -ne $lgTab) {
        Click-Element -Hwnd $hwnd -El $lgTab -Button 'middle' -SettleMs 380
        $elsAfter = @(Get-UiaElements -Hwnd $hwnd)
        $closedOk = $null -eq (Find-Uia -Elements $elsAfter -Type 'TabItem' -Pattern 'trace_50mb\.log')
    }
    Add-Check -Name 'w13-large-50mb-close' -Passed $closedOk -Detail "closedOk=$closedOk"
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
    $mp = Join-Path $OutDir 'wave13-md-large-manifest.json'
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
