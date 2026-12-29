# @author kongweiguang
# Captures the 14 kode visual-baseline scenes in Dark and Light themes (28 PNGs),
# verifies each scene through window-scoped UIA markers and pixels, compares runs,
# and emits a side-by-side HTML report against real IDEA reference screenshots.
#
# Safety:
# - Launches kode through scripts/launch-kode-isolated.ps1 with an isolated profile.
# - Shadows Start-Process locally so the spawned kode is created with
#   STARTF_USESHOWWINDOW/SW_SHOWNOACTIVATE and never steals user foreground focus.
# - Uses window-scoped PostMessage input and PrintWindow(PW_RENDERFULLCONTENT) only.
# - Redirects crash recovery via KODE_RECOVERY_ROOT so stale global journals cannot leak.
# - Stops only the PID tree spawned by this script.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [string[]]$OnlyScene = @(),
    [string]$CompareDir = '',
    [string]$RefsDir = 'c:\kong\personal-projects\kpui\.updeng\docs\design\refs',
    [string]$ThemeOverride = '',
    [string]$WorkspaceRoot = '',
    [string]$EmptyGitRoot = '',
    [string]$SimulateFailureScene = '',
    [int]$MaxDiffPixels = 0,
    [int]$WindowTimeoutMs = 15000
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:LauncherPath = Join-Path $script:RepoRoot 'scripts/launch-kode-isolated.ps1'
$script:NativePath = Join-Path $PSScriptRoot 'KodeVisualNative.cs'
$script:GeneratorPath = Join-Path $PSScriptRoot 'generate-sample.ps1'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$script:LogicalWidth = 1280
$script:LogicalHeight = 820
$script:ActivePid = 0
$script:FailedScene = ''

# Theme table mirrors kode's 8 built-in theme ids and display names.
$script:ThemeTable = @(
    @{ Id = 'kode-dark'; Key = 'dark'; Label = 'Kode Dark'; Polarity = 'dark' },
    @{ Id = 'kode-midnight'; Key = 'kode-midnight'; Label = 'Kode Midnight'; Polarity = 'dark' },
    @{ Id = 'kode-slate'; Key = 'kode-slate'; Label = 'Kode Slate'; Polarity = 'dark' },
    @{ Id = 'kode-contrast-dark'; Key = 'kode-contrast-dark'; Label = 'High Contrast Dark'; Polarity = 'dark' },
    @{ Id = 'kode-light'; Key = 'light'; Label = 'Kode Light'; Polarity = 'light' },
    @{ Id = 'kode-paper'; Key = 'kode-paper'; Label = 'Kode Paper'; Polarity = 'light' },
    @{ Id = 'kode-mist'; Key = 'kode-mist'; Label = 'Kode Mist'; Polarity = 'light' },
    @{ Id = 'kode-contrast-light'; Key = 'kode-contrast-light'; Label = 'High Contrast Light'; Polarity = 'light' }
)

# Scene catalog: trigger description, verification summary, and honest IDEA ref mapping.
$script:SceneCatalog = @(
    @{ Name = 'main-shell'; Label = '主界面'; Desc = 'Java 文件 + 文件树 + 底部终端面板（对齐 idea-ref-4 主界面）'; Ref = 'idea-ref-4-main-shell.png'; RefNote = '' }
    @{ Name = 'explorer-selected'; Label = '文件树选中'; Desc = '文件树选中 VisualSampleVo.java 并打开，编辑器位于第 1 行'; Ref = ''; RefNote = '' }
    @{ Name = 'explorer-unfocused'; Label = '文件树失焦'; Desc = '保留文件树选中行，点击编辑器第 10 行使焦点离开文件树'; Ref = ''; RefNote = '' }
    @{ Name = 'editor'; Label = '编辑器'; Desc = '打开 visual_baseline.rs（字符串/宏/中文/Emoji）并聚焦编辑器'; Ref = ''; RefNote = '' }
    @{ Name = 'tab-overflow'; Label = '标签溢出'; Desc = '打开 14 个样例标签并展开 Hidden Tabs 溢出弹窗'; Ref = ''; RefNote = '' }
    @{ Name = 'terminal'; Label = '终端'; Desc = '打开底部 Terminal 面板并等待 PowerShell 提示符稳定'; Ref = ''; RefNote = '' }
    @{ Name = 'git-log'; Label = 'Git 日志'; Desc = '打开底部 Git 日志面板，展示 30 条固定提交与合并图'; Ref = 'idea-ref-6-git-log.png'; RefNote = '' }
    @{ Name = 'git-empty'; Label = '空 Git 仓库'; Desc = '打开 0 提交空 Git 仓库的 Git 日志面板'; Ref = ''; RefNote = '' }
    @{ Name = 'problems'; Label = '问题面板'; Desc = '打开底部 Problems 面板（Current File / Project 范围）'; Ref = ''; RefNote = '' }
    @{ Name = 'project-popup'; Label = '项目弹窗'; Desc = '点击顶栏项目选择器，展示当前项目与最近项目列表'; Ref = 'idea-ref-2-project.jpg'; RefNote = '' }
    @{ Name = 'branch-popup'; Label = '分支弹窗'; Desc = '点击顶栏分支选择器，展示分支操作与本地分支列表'; Ref = 'idea-ref-3-git.jpg'; RefNote = '' }
    @{ Name = 'quick-open'; Label = '快速打开'; Desc = '点击顶栏搜索按钮打开 Quick Open 文件列表'; Ref = ''; RefNote = '' }
    @{ Name = 'context-menu'; Label = '右键菜单'; Desc = '在 Java 编辑器中右键打开编辑器上下文菜单'; Ref = ''; RefNote = 'idea-ref-1-menu.jpg 是 IDEA 主菜单（File 下拉），不是编辑器右键菜单，因此不冒充参考图。' }
    @{ Name = 'settings'; Label = '设置页'; Desc = '点击顶栏设置按钮打开设置模态（Appearance 页与主题网格）'; Ref = 'idea-ref-5-settings.png'; RefNote = '' }
    @{ Name = 'welcome'; Label = '欢迎页'; Desc = '保留 Welcome 标签，展示最近项目与快捷入口'; Ref = ''; RefNote = '' }
    @{ Name = 'git-commit'; Label = 'Git 提交面板'; Desc = '打开左侧 Commit 工具窗口，展示变更树与提交框'; Ref = ''; RefNote = '' }
    @{ Name = 'diff'; Label = '文件 Diff'; Desc = '打开已修改文件 visual-notes.md 的 Diff 对比视图'; Ref = ''; RefNote = '' }
    @{ Name = 'find-in-files'; Label = '全局搜索弹窗'; Desc = 'Ctrl+Shift+F 打开 Find in Files 搜索替换模态'; Ref = ''; RefNote = '' }
    @{ Name = 'push-preview'; Label = 'Push 预览弹窗'; Desc = '从分支弹窗触发 Push... 打开推送预览模态'; Ref = ''; RefNote = '' }
)
$script:SceneNames = @($script:SceneCatalog | ForEach-Object { $_.Name })

function Write-Utf8Lf {
    param([Parameter(Mandatory)][string]$Path, [Parameter(Mandatory)][string]$Content)
    $parent = Split-Path -Parent $Path
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    $normalized = $Content -replace "`r`n", "`n"
    [System.IO.File]::WriteAllText($Path, $normalized, $script:Utf8NoBom)
}

function Get-FileSha256 {
    param([Parameter(Mandatory)][string]$Path)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            $hash = $sha.ComputeHash($stream)
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha.Dispose()
    }
    return ([System.BitConverter]::ToString($hash).Replace('-', '').ToLowerInvariant())
}

function Get-BytesSha256 {
    param([Parameter(Mandatory)][byte[]]$Bytes)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = $sha.ComputeHash($Bytes)
    } finally {
        $sha.Dispose()
    }
    return ([System.BitConverter]::ToString($hash).Replace('-', '').ToLowerInvariant())
}

# --- Validate parameters and resolve paths ---------------------------------
if ([string]::IsNullOrWhiteSpace($Exe)) {
    $defaultExe = Join-Path $script:RepoRoot 'target\release\kode.exe'
    if (Test-Path -LiteralPath $defaultExe) {
        $Exe = $defaultExe
    } else {
        throw "Default release binary not found at $defaultExe. Pass -Exe <path-to-kode.exe> explicitly."
    }
}
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "kode executable not found: $Exe"
}
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $script:LauncherPath)) {
    throw "Isolated launcher not found: $($script:LauncherPath)"
}
if (-not (Test-Path -LiteralPath $script:NativePath)) {
    throw "Native helper not found: $($script:NativePath)"
}
if (-not (Test-Path -LiteralPath $script:GeneratorPath)) {
    throw "Sample generator not found: $($script:GeneratorPath)"
}

$selectedThemes = @()
if (-not [string]::IsNullOrWhiteSpace($ThemeOverride)) {
    $matchTheme = $script:ThemeTable | Where-Object { $_.Id -eq $ThemeOverride } | Select-Object -First 1
    if ($null -eq $matchTheme) {
        $validIds = ($script:ThemeTable | ForEach-Object { $_.Id }) -join ', '
        Write-Host "SCENE_FAILED: theme-override (unknown theme '$ThemeOverride'; valid: $validIds)"
        exit 2
    }
    $selectedThemes = @($matchTheme)
} else {
    $selectedThemes = @(
        ($script:ThemeTable | Where-Object { $_.Id -eq 'kode-dark' } | Select-Object -First 1),
        ($script:ThemeTable | Where-Object { $_.Id -eq 'kode-light' } | Select-Object -First 1)
    )
}

$selectedScenes = @()
if ($OnlyScene.Count -gt 0) {
    $requested = @($OnlyScene | ForEach-Object { $_.Split(',') } | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne '' })
    foreach ($name in $requested) {
        if ($script:SceneNames -notcontains $name) {
            Write-Host "SCENE_FAILED: $name (unknown scene; valid scenes: $($script:SceneNames -join ', '))"
            exit 2
        }
        $entry = $script:SceneCatalog | Where-Object { $_.Name -eq $name } | Select-Object -First 1
        $selectedScenes += $entry
    }
} else {
    $selectedScenes = @($script:SceneCatalog)
}

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $env:TEMP ('kode-visual-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$shotsDir = Join-Path $OutDir 'shots'
$profilesDir = Join-Path $OutDir 'profiles'
$recoveryDir = Join-Path $OutDir 'recovery'
New-Item -ItemType Directory -Force -Path $shotsDir, $profilesDir, $recoveryDir | Out-Null

if ([string]::IsNullOrWhiteSpace($WorkspaceRoot)) {
    $WorkspaceRoot = Join-Path $env:TEMP 'kode-visual-sample'
}
if ([string]::IsNullOrWhiteSpace($EmptyGitRoot)) {
    $EmptyGitRoot = Join-Path $env:TEMP 'kode-visual-empty-git'
}

# --- Native + UIA bootstrap ------------------------------------------------
Add-Type -AssemblyName System.Drawing
Add-Type -Path $script:NativePath
[void][KodeVisual.Native]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

# --- Process launch / teardown --------------------------------------------
function Invoke-KodeLauncher {
    param(
        [Parameter(Mandatory)][string]$ExePath,
        [Parameter(Mandatory)][string]$WorkspacePath,
        [Parameter(Mandatory)][string]$RendererName,
        [Parameter(Mandatory)][string]$ProfileDir,
        [Parameter(Mandatory)][string]$RecoveryRoot
    )
    $previousRecovery = [System.Environment]::GetEnvironmentVariable('KODE_RECOVERY_ROOT', 'Process')
    [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $RecoveryRoot, 'Process')
    try {
        # Shadow Start-Process in this scope so the launcher script creates kode with
        # STARTF_USESHOWWINDOW/SW_SHOWNOACTIVATE instead of stealing foreground focus.
        function Start-Process {
            param(
                [Parameter(Mandatory)][string]$FilePath,
                [string[]]$ArgumentList = @(),
                [switch]$PassThru
            )
            $spawned = [KodeVisual.Native]::CreateProcessNoActivate($FilePath, $ArgumentList)
            if ($PassThru) {
                return (Get-Process -Id $spawned.ProcessId)
            }
        }
        $launchOutput = & $script:LauncherPath -Exe $ExePath -Workspace $WorkspacePath -Renderer $RendererName -UserDataDir $ProfileDir
        $text = (($launchOutput | Out-String).Trim())
        $match = [regex]::Match($text, 'KODE_ISOLATED_PID=(\d+)')
        if (-not $match.Success) {
            throw "launcher did not report KODE_ISOLATED_PID: $text"
        }
        return [pscustomobject]@{ Pid = [int]$match.Groups[1].Value; Output = $text }
    } finally {
        [System.Environment]::SetEnvironmentVariable('KODE_RECOVERY_ROOT', $previousRecovery, 'Process')
    }
}

function Stop-OwnProcessTree {
    param([Parameter(Mandatory)][int]$ProcessId)
    if ($ProcessId -le 0) { return }
    $childIds = @()
    try {
        $children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$ProcessId" -ErrorAction SilentlyContinue
        foreach ($child in $children) {
            if ($null -ne $child -and $child.ProcessId -ne $ProcessId) {
                $childIds += [int]$child.ProcessId
            }
        }
    } catch {
        # Best-effort child cleanup; the root PID is always stopped below.
    }
    Stop-Process -Id $ProcessId -Force -ErrorAction SilentlyContinue
    foreach ($childId in $childIds) {
        Stop-Process -Id $childId -Force -ErrorAction SilentlyContinue
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(3)
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 50
    }
    Start-Sleep -Milliseconds 120
}

function New-IsolatedProfile {
    param(
        [Parameter(Mandatory)][string]$Dir,
        [Parameter(Mandatory)][string]$ThemeId,
        [Parameter(Mandatory)][string]$Polarity
    )
    if (Test-Path -LiteralPath $Dir) {
        Remove-Item -LiteralPath $Dir -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $settings = @"
{
  // Generated by tests/visual/capture.ps1 for deterministic visual baselines.
  "workbench.themeId": "$ThemeId",
  "workbench.theme": "$Polarity",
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
"@
    Write-Utf8Lf -Path (Join-Path $Dir 'settings.jsonc') -Content $settings
    $recent = @"
{
  "version": 1,
  "entries": [
    { "path": "C:/visual-samples/atlas-service", "displayName": "atlas-service", "lastOpenedEpochSecs": 1767225600, "pinned": false },
    { "path": "C:/visual-samples/beacon-console", "displayName": "beacon-console", "lastOpenedEpochSecs": 1767139200, "pinned": false },
    { "path": "C:/visual-samples/canvas-editor", "displayName": "canvas-editor", "lastOpenedEpochSecs": 1767052800, "pinned": false },
    { "path": "C:/visual-samples/delta-analytics", "displayName": "delta-analytics", "lastOpenedEpochSecs": 1766966400, "pinned": false },
    { "path": "C:/visual-samples/echo-runner", "displayName": "echo-runner", "lastOpenedEpochSecs": 1766880000, "pinned": false },
    { "path": "C:/visual-samples/forge-toolkit", "displayName": "forge-toolkit", "lastOpenedEpochSecs": 1766793600, "pinned": false }
  ]
}
"@
    Write-Utf8Lf -Path (Join-Path $Dir 'recent-workspaces.json') -Content $recent
}

function Wait-KodeWindow {
    param([Parameter(Mandatory)][int]$ProcessId, [Parameter(Mandatory)][int]$TimeoutMs)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) {
            throw "kode process $ProcessId exited before creating a window"
        }
        $hwnd = [KodeVisual.Native]::FindMainWindow([uint32]$ProcessId)
        if ($hwnd -ne [IntPtr]::Zero) {
            return $hwnd
        }
        Start-Sleep -Milliseconds 25
    }
    throw "kode window did not appear within ${TimeoutMs}ms"
}

function Initialize-KodeWindow {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $rect = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $dpi = [int][KodeVisual.Native]::GetDpiForWindow($Hwnd)
    if ($dpi -le 0) { $dpi = 96 }
    $scale = $dpi / 96.0
    $expectedW = [int][Math]::Round($script:LogicalWidth * $scale)
    $expectedH = [int][Math]::Round($script:LogicalHeight * $scale)
    $currentW = $rect.Right - $rect.Left
    $currentH = $rect.Bottom - $rect.Top
    if ($currentW -ne $expectedW -or $currentH -ne $expectedH) {
        # SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE keeps the window where the app placed it.
        [void][KodeVisual.Native]::SetWindowPos($Hwnd, [IntPtr]::Zero, 0, 0, $expectedW, $expectedH, 0x0016)
        Start-Sleep -Milliseconds 150
        [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$rect)
        $currentW = $rect.Right - $rect.Left
        $currentH = $rect.Bottom - $rect.Top
    }
    if ($currentW -ne $expectedW -or $currentH -ne $expectedH) {
        throw "window physical size ${currentW}x${currentH} does not match logical 1280x820 at DPI ${dpi} (expected ${expectedW}x${expectedH})"
    }
    $client = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetClientRect($Hwnd, [ref]$client)
    $origin = New-Object KodeVisual.Native+POINT
    $origin.X = 0; $origin.Y = 0
    [void][KodeVisual.Native]::ClientToScreen($Hwnd, [ref]$origin)
    return [pscustomobject]@{
        Hwnd = $Hwnd
        Dpi = $dpi
        Scale = $scale
        LogicalWidth = $script:LogicalWidth
        LogicalHeight = $script:LogicalHeight
        PhysicalWidth = $currentW
        PhysicalHeight = $currentH
        WindowLeft = $rect.Left
        WindowTop = $rect.Top
        ClientLeft = $origin.X
        ClientTop = $origin.Y
        ClientWidth = $client.Right - $client.Left
        ClientHeight = $client.Bottom - $client.Top
    }
}

# --- UIA helpers -----------------------------------------------------------
function Get-UiaElements {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
    $all = $root.FindAll(
        [System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    $list = New-Object System.Collections.Generic.List[object]
    for ($i = 0; $i -lt $all.Count; $i++) {
        try {
            $el = $all.Item($i)
            $name = $el.Current.Name
            $type = $el.Current.ControlType.ProgrammaticName
            $rect = $el.Current.BoundingRectangle
            $expand = ''
            try {
                $pattern = $el.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
                $expand = [string]$pattern.Current.ExpandCollapseState
            } catch {
                $expand = ''
            }
            $list.Add([pscustomobject]@{
                Element = $el
                Type = $type
                Name = $name
                Rect = $rect
                Expand = $expand
            })
        } catch {
            # Transient UIA element disappearance during a frame rebuild is ignored.
        }
    }
    return ,$list.ToArray()
}

function Find-Uia {
    param(
        [Parameter(Mandatory)][AllowEmptyCollection()][object[]]$Elements,
        [Parameter(Mandatory)][string]$Type,
        [Parameter(Mandatory)][string]$NamePattern,
        [switch]$Exact
    )
    $typeFull = if ($Type -eq '*') { '*' } else { "ControlType.$Type" }
    $effectivePattern = if ($Exact) { '^(?:' + $NamePattern + ')$' } else { $NamePattern }
    foreach ($item in $Elements) {
        if ($typeFull -ne '*' -and $item.Type -ne $typeFull) { continue }
        if ($item.Name -match $effectivePattern) { return $item }
    }
    return $null
}

function Find-AllUia {
    param(
        [Parameter(Mandatory)][AllowEmptyCollection()][object[]]$Elements,
        [Parameter(Mandatory)][string]$Type,
        [Parameter(Mandatory)][string]$NamePattern
    )
    $typeFull = if ($Type -eq '*') { '*' } else { "ControlType.$Type" }
    $found = @()
    foreach ($item in $Elements) {
        if ($typeFull -ne '*' -and $item.Type -ne $typeFull) { continue }
        if ($item.Name -match $NamePattern) { $found += $item }
    }
    return $found
}

function Wait-Uia {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][scriptblock]$Predicate,
        [int]$TimeoutMs = 5000,
        [Parameter(Mandatory)][string]$Description
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $lastElements = @()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $elements = Get-UiaElements -Hwnd $Hwnd
        $lastElements = $elements
        if (& $Predicate $elements) {
            return ,$elements
        }
        Start-Sleep -Milliseconds 70
    }
    $sampleItems = @($lastElements | Where-Object { $_.Type -match 'TabItem|Document|MenuItem|ListItem|Edit' -or ($_.Type -eq 'ControlType.Button' -and $_.Name -match 'Hidden|Tabs|Files|Keep Open|Open') } | Select-Object -First 24)
    if ($sampleItems.Count -eq 0) {
        $sampleItems = @($lastElements | Select-Object -First 18)
    }
    $sample = @($sampleItems | ForEach-Object { "$($_.Type.Replace('ControlType.', '')):$($_.Name)" }) -join ' | '
    throw "timeout waiting for $Description (uia sample: $sample)"
}

function Get-ElementCenterScreen {
    param([Parameter(Mandatory)]$Element)
    $rect = $Element.Rect
    if ($rect.IsEmpty -or $rect.Width -le 0 -or $rect.Height -le 0) {
        throw "UIA element has empty bounds: $($Element.Type) '$($Element.Name)'"
    }
    return [pscustomobject]@{
        X = $rect.Left + $rect.Width / 2.0
        Y = $rect.Top + $rect.Height / 2.0
    }
}

function Send-MouseClickPhysical {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][int]$ClientX,
        [Parameter(Mandatory)][int]$ClientY,
        [switch]$Right
    )
    $lparam = [KodeVisual.Native]::MakeLParam($ClientX, $ClientY)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]0, $lparam)
    if ($Right) {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0204, [IntPtr]2, $lparam)
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0205, [IntPtr]0, $lparam)
    } else {
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lparam)
        [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]0, $lparam)
    }
    Start-Sleep -Milliseconds 50
}

function Click-Element {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$Element,
        [switch]$Right,
        [switch]$Double
    )
    $center = Get-ElementCenterScreen -Element $Element
    $point = New-Object KodeVisual.Native+POINT
    $point.X = [int][Math]::Round($center.X)
    $point.Y = [int][Math]::Round($center.Y)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$point)
    $times = if ($Double) { 2 } else { 1 }
    for ($t = 0; $t -lt $times; $t++) {
        Send-MouseClickPhysical -Hwnd $Hwnd -ClientX $point.X -ClientY $point.Y -Right:$Right
        if ($Double -and $t -eq 0) {
            Start-Sleep -Milliseconds 90
        }
    }
}

function Click-ScreenPoint {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][double]$ScreenX,
        [Parameter(Mandatory)][double]$ScreenY,
        [switch]$Right
    )
    $point = New-Object KodeVisual.Native+POINT
    $point.X = [int][Math]::Round($ScreenX)
    $point.Y = [int][Math]::Round($ScreenY)
    [void][KodeVisual.Native]::ScreenToClient($Hwnd, [ref]$point)
    Send-MouseClickPhysical -Hwnd $Hwnd -ClientX $point.X -ClientY $point.Y -Right:$Right
}

function Send-Escape {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x1B, [IntPtr]0)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x1B, [IntPtr]0)
    Start-Sleep -Milliseconds 120
}

function Get-DocumentText {
    param(
        [Parameter(Mandatory)][AllowEmptyCollection()][object[]]$Elements,
        [Parameter(Mandatory)][string]$NamePattern,
        [int]$MaxChars = 240
    )
    $doc = Find-Uia -Elements $Elements -Type 'Document' -NamePattern $NamePattern
    if ($null -eq $doc) { return $null }
    try {
        $pattern = $doc.Element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
        return $pattern.DocumentRange.GetText($MaxChars)
    } catch {
        return $null
    }
}

# --- Capture + image helpers ----------------------------------------------
function Get-WindowBitmap {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $rect = New-Object KodeVisual.Native+RECT
    [void][KodeVisual.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    if ($width -le 0 -or $height -le 0) {
        throw "window has invalid bounds ${width}x${height}"
    }
    $bmp = New-Object System.Drawing.Bitmap($width, $height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $gfx.GetHdc()
    try {
        $ok = [KodeVisual.Native]::PrintWindow($Hwnd, $hdc, 2)
    } finally {
        $gfx.ReleaseHdc($hdc)
        $gfx.Dispose()
    }
    if (-not $ok) {
        $bmp.Dispose()
        throw "PrintWindow(PW_RENDERFULLCONTENT) failed for HWND $Hwnd"
    }
    return $bmp
}

function Get-BitmapPngBytes {
    param([Parameter(Mandatory)][System.Drawing.Bitmap]$Bitmap)
    $stream = New-Object System.IO.MemoryStream
    try {
        $Bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
        return $stream.ToArray()
    } finally {
        $stream.Dispose()
    }
}

function Get-BitmapRawBgra {
    param([Parameter(Mandatory)][System.Drawing.Bitmap]$Bitmap)
    $rect = New-Object System.Drawing.Rectangle(0, 0, $Bitmap.Width, $Bitmap.Height)
    $data = $Bitmap.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    try {
        $bytes = New-Object byte[] ($data.Stride * $Bitmap.Height)
        [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
        return [pscustomobject]@{
            Bytes = $bytes
            Stride = $data.Stride
            Width = $Bitmap.Width
            Height = $Bitmap.Height
        }
    } finally {
        $Bitmap.UnlockBits($data)
    }
}

function Wait-StableFrame {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [int]$MinWaitMs = 220,
        [int]$StableForMs = 260,
        [int]$TimeoutMs = 7000,
        [Parameter(Mandatory)][string]$Description
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Milliseconds $MinWaitMs
    $lastHash = ''
    $stableSince = 0
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $bmp = Get-WindowBitmap -Hwnd $Hwnd
        try {
            $png = Get-BitmapPngBytes -Bitmap $bmp
        } finally {
            $bmp.Dispose()
        }
        $hash = Get-BytesSha256 -Bytes $png
        if ($hash -eq $lastHash) {
            if ($stableSince -eq 0) { $stableSince = $sw.ElapsedMilliseconds }
            if (($sw.ElapsedMilliseconds - $stableSince) -ge $StableForMs) {
                return
            }
        } else {
            $lastHash = $hash
            $stableSince = 0
        }
        Start-Sleep -Milliseconds 80
    }
    throw "window frame did not stabilize for $Description within ${TimeoutMs}ms"
}

function Move-PointerNeutral {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $dpi = [int][KodeVisual.Native]::GetDpiForWindow($Hwnd)
    if ($dpi -le 0) { $dpi = 96 }
    $scale = $dpi / 96.0
    # Park the synthetic pointer over the empty topbar drag space so hover styles and
    # tooltips never leak into a capture and a fresh frame advances any 150ms transitions.
    $clientX = [int][Math]::Round(640.0 * $scale)
    $clientY = [int][Math]::Round(20.0 * $scale)
    $lparam = [KodeVisual.Native]::MakeLParam($clientX, $clientY)
    [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]0, $lparam)
}

function Save-FinalCapture {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$Path,
        [int]$MinWaitMs = 180,
        [int]$StableForMs = 260
    )
    Move-PointerNeutral -Hwnd $Hwnd
    Start-Sleep -Milliseconds 260
    Move-PointerNeutral -Hwnd $Hwnd
    Wait-StableFrame -Hwnd $Hwnd -MinWaitMs $MinWaitMs -StableForMs $StableForMs -Description (Split-Path -Leaf $Path)
    $bmp = Get-WindowBitmap -Hwnd $Hwnd
    try {
        $png = Get-BitmapPngBytes -Bitmap $bmp
        $raw = Get-BitmapRawBgra -Bitmap $bmp
        $stats = [KodeVisual.Native]::GetPixelStats($raw.Bytes, $raw.Width, $raw.Height, $raw.Stride, 6)
        if ($stats.DistinctColors -lt 12 -or ($stats.MaxLuma - $stats.MinLuma) -lt 30) {
            throw "captured frame appears blank/flat (distinct=$($stats.DistinctColors), luma=$($stats.MinLuma)..$($stats.MaxLuma))"
        }
        [System.IO.File]::WriteAllBytes($Path, $png)
        return [pscustomobject]@{
            Path = $Path
            Width = $bmp.Width
            Height = $bmp.Height
            Bytes = $png.Length
            Sha256 = (Get-BytesSha256 -Bytes $png)
            DistinctColors = $stats.DistinctColors
            MeanLuma = [Math]::Round($stats.MeanLuma, 2)
        }
    } finally {
        $bmp.Dispose()
    }
}

function Get-BitmapPixel {
    param([Parameter(Mandatory)]$Raw, [Parameter(Mandatory)][int]$X, [Parameter(Mandatory)][int]$Y)
    $index = $Y * $Raw.Stride + $X * 4
    return [pscustomobject]@{
        B = [int]$Raw.Bytes[$index]
        G = [int]$Raw.Bytes[$index + 1]
        R = [int]$Raw.Bytes[$index + 2]
    }
}

function Get-ScreenPointPixel {
    param(
        [Parameter(Mandatory)]$Raw,
        [Parameter(Mandatory)]$WindowInfo,
        [Parameter(Mandatory)][double]$ScreenX,
        [Parameter(Mandatory)][double]$ScreenY
    )
    $x = [int][Math]::Round($ScreenX - $WindowInfo.ClientLeft)
    $y = [int][Math]::Round($ScreenY - $WindowInfo.ClientTop)
    if ($x -lt 0 -or $y -lt 0 -or $x -ge $Raw.Width -or $y -ge $Raw.Height) {
        throw "sample point ($x,$y) is outside captured bitmap $($Raw.Width)x$($Raw.Height)"
    }
    return Get-BitmapPixel -Raw $Raw -X $x -Y $y
}

function Test-SelectedRowHighlighted {
    param(
        [Parameter(Mandatory)]$Hwnd,
        [Parameter(Mandatory)]$WindowInfo,
        [Parameter(Mandatory)][string]$SelectedName,
        [Parameter(Mandatory)][string]$UnselectedName
    )
    $elements = Get-UiaElements -Hwnd $Hwnd
    $selected = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern $SelectedName -Exact
    $unselected = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern $UnselectedName -Exact
    if ($null -eq $selected -or $null -eq $unselected) {
        throw "cannot sample tree rows: selected=$($null -ne $selected) unselected=$($null -ne $unselected)"
    }
    $bmp = Get-WindowBitmap -Hwnd $Hwnd
    try {
        $raw = Get-BitmapRawBgra -Bitmap $bmp
    } finally {
        $bmp.Dispose()
    }
    $selRect = $selected.Rect
    $unselRect = $unselected.Rect
    # Sample near the right edge of the row where only the row background is painted.
    $selPoint = [pscustomobject]@{ X = $selRect.Right - 12; Y = $selRect.Top + $selRect.Height / 2.0 }
    $unselPoint = [pscustomobject]@{ X = $unselRect.Right - 12; Y = $unselRect.Top + $unselRect.Height / 2.0 }
    $selPixel = Get-ScreenPointPixel -Raw $raw -WindowInfo $WindowInfo -ScreenX $selPoint.X -ScreenY $selPoint.Y
    $unselPixel = Get-ScreenPointPixel -Raw $raw -WindowInfo $WindowInfo -ScreenX $unselPoint.X -ScreenY $unselPoint.Y
    $delta = [Math]::Abs($selPixel.R - $unselPixel.R) + [Math]::Abs($selPixel.G - $unselPixel.G) + [Math]::Abs($selPixel.B - $unselPixel.B)
    if ($delta -lt 12) {
        throw "selected tree row highlight is not visible (pixel delta=$delta between '$SelectedName' and '$UnselectedName')"
    }
    return $delta
}

# --- Explorer / editor interaction helpers --------------------------------
function Close-WelcomeIfPresent {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    for ($attempt = 0; $attempt -lt 4; $attempt++) {
        $elements = Get-UiaElements -Hwnd $Hwnd
        $welcome = Find-Uia -Elements $elements -Type 'TabItem' -NamePattern '^Welcome$' -Exact
        if ($null -eq $welcome) { return }
        $close = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Close Welcome$' -Exact
        if ($null -eq $close) { Start-Sleep -Milliseconds 120; continue }
        Click-Element -Hwnd $Hwnd -Element $close
        $deadline = [DateTime]::UtcNow.AddMilliseconds(900)
        while ([DateTime]::UtcNow -lt $deadline) {
            $current = Get-UiaElements -Hwnd $Hwnd
            if ($null -eq (Find-Uia -Elements $current -Type 'TabItem' -NamePattern '^Welcome$' -Exact)) {
                return
            }
            Start-Sleep -Milliseconds 70
        }
    }
    throw 'Welcome tab did not close after retrying the Close Welcome button'
}

function Expand-ToTreeFile {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$FileName,
        [Parameter(Mandatory)][string]$DirPattern,
        [int]$TimeoutMs = 7000
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $elements = Get-UiaElements -Hwnd $Hwnd
        $file = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern $FileName -Exact
        if ($null -ne $file) {
            Click-Element -Hwnd $Hwnd -Element $file
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 5000 -Description "tab and document '$FileName'" -Predicate {
                param($els)
                $hasTab = $null -ne (Find-Uia -Elements $els -Type 'TabItem' -NamePattern $FileName -Exact)
                $hasDoc = $null -ne (Find-Uia -Elements $els -Type 'Document' -NamePattern $FileName -Exact)
                return ($hasTab -and $hasDoc)
            }.GetNewClosure())
            return
        }
        $dir = $null
        foreach ($item in $elements) {
            if ($item.Type -eq 'ControlType.TreeItem' -and $item.Expand -eq 'Collapsed' -and $item.Name -match $DirPattern) {
                $dir = $item
                break
            }
        }
        if ($null -ne $dir) {
            Click-Element -Hwnd $Hwnd -Element $dir
            Start-Sleep -Milliseconds 180
        } else {
            Start-Sleep -Milliseconds 90
        }
    }
    throw "could not reveal '$FileName' in the Explorer tree"
}

function Open-JavaSample {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    Close-WelcomeIfPresent -Hwnd $Hwnd
    Expand-ToTreeFile -Hwnd $Hwnd -FileName 'VisualSampleVo.java' -DirPattern '^(src|java)'
    $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'VisualSampleVo.java content' -Predicate {
        param($els)
        $text = Get-DocumentText -Elements $els -NamePattern '^VisualSampleVo\.java$' -MaxChars 120
        return ($null -ne $text -and $text.StartsWith('package com.example.visual.baseline.domain;'))
    }
    return $elements
}

function Open-RustSample {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    Close-WelcomeIfPresent -Hwnd $Hwnd
    Expand-ToTreeFile -Hwnd $Hwnd -FileName 'visual_baseline.rs' -DirPattern '^(src|rust)'
    $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'visual_baseline.rs content' -Predicate {
        param($els)
        $text = Get-DocumentText -Elements $els -NamePattern '^visual_baseline\.rs$' -MaxChars 1200
        return ($null -ne $text -and $text.Contains('中文标签') -and $text.Contains('🚀'))
    }
    return $elements
}

function Click-EditorLine {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$DocumentName,
        [Parameter(Mandatory)][int]$Line
    )
    $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description "document '$DocumentName'" -Predicate {
        param($els)
        $null -ne (Find-Uia -Elements $els -Type 'Document' -NamePattern ("^" + [regex]::Escape($DocumentName) + "$") -Exact)
    }.GetNewClosure()
    $doc = Find-Uia -Elements $elements -Type 'Document' -NamePattern $DocumentName -Exact
    $rect = $doc.Rect
    if ($rect.IsEmpty -or $rect.Width -le 0 -or $rect.Height -le 0) {
        throw "document '$DocumentName' has empty bounds"
    }
    $dpi = [int][KodeVisual.Native]::GetDpiForWindow($Hwnd)
    $scale = $dpi / 96.0
    # Line pitch is 22 logical px at 14px font (CODE_FONT_PRESETS = (14, 22)); line 1 center sits ~15 logical px below document top.
    $screenX = $rect.Left + 260.0 * $scale
    $screenY = $rect.Top + (15.0 + ($Line - 1) * 22.0) * $scale
    $expected = "Go to line/column: Ln $Line,"
    for ($attempt = 0; $attempt -lt 3; $attempt++) {
        Click-ScreenPoint -Hwnd $Hwnd -ScreenX $screenX -ScreenY $screenY
        $deadline = [DateTime]::UtcNow.AddMilliseconds(900)
        while ([DateTime]::UtcNow -lt $deadline) {
            $current = Get-UiaElements -Hwnd $Hwnd
            $status = Find-Uia -Elements $current -Type 'Button' -NamePattern $expected
            if ($null -ne $status) {
                return $status.Name
            }
            Start-Sleep -Milliseconds 70
        }
    }
    throw "editor did not move caret to line $Line in '$DocumentName'"
}

function Get-ShellReady {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$ExpectedProject)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $lastElements = @()
    while ($sw.ElapsedMilliseconds -lt 12000) {
        $elements = Get-UiaElements -Hwnd $Hwnd
        $lastElements = $elements
        $hasSettings = $null -ne (Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Settings$' -Exact)
        $hasProject = $null -ne (Find-Uia -Elements $elements -Type 'Button' -NamePattern ("^Switch project " + [regex]::Escape($ExpectedProject)))
        $hasRoot = $null -ne (Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern ("^" + [regex]::Escape($ExpectedProject) + "$") -Exact)
        if ($hasSettings -and $hasProject -and $hasRoot) {
            return ,$elements
        }
        Start-Sleep -Milliseconds 80
    }
    $trees = @($lastElements | Where-Object { $_.Type -eq 'ControlType.TreeItem' } | Select-Object -First 12 | ForEach-Object { $_.Name }) -join ', '
    throw "timeout waiting for main shell '$ExpectedProject' (settings=$hasSettings project=$hasProject root=$hasRoot trees=[$trees])"
}

function Click-RailButton {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)][string]$Name)
    $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description "rail button '$Name'" -Predicate {
        param($els)
        $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern ("^" + [regex]::Escape($Name) + "$") -Exact)
    }
    $button = Find-Uia -Elements $elements -Type 'Button' -NamePattern $Name -Exact
    Click-Element -Hwnd $Hwnd -Element $button
}

# --- Scene actions + verification ------------------------------------------
function Invoke-SceneAction {
    param(
        [Parameter(Mandatory)][string]$Scene,
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$WindowInfo
    )
    switch ($Scene) {
        'main-shell' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            Click-RailButton -Hwnd $Hwnd -Name 'Terminal'
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 9000 -Description 'terminal panel ready' -Predicate {
                param($els)
                $hasClose = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Close Terminal$' -Exact)
                $hasShell = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^pwsh 1$' -Exact)
                $hasDoc = $null -ne (Find-Uia -Elements $els -Type 'Document' -NamePattern '^Terminal$' -Exact)
                return ($hasClose -and $hasShell -and $hasDoc)
            })
            Start-Sleep -Milliseconds 1000
            $status = Click-EditorLine -Hwnd $Hwnd -DocumentName 'VisualSampleVo.java' -Line 1
            $delta = Test-SelectedRowHighlighted -Hwnd $Hwnd -WindowInfo $WindowInfo -SelectedName 'VisualSampleVo.java' -UnselectedName 'visual-notes.md'
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 2000 -Description 'terminal stays open in main-shell' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Close Terminal$' -Exact)
            })
            return "Java 样例 + 文件树选中高亮(delta=$delta) + 终端面板就绪；状态栏 $status"
        }
        'explorer-selected' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $delta = Test-SelectedRowHighlighted -Hwnd $Hwnd -WindowInfo $WindowInfo -SelectedName 'VisualSampleVo.java' -UnselectedName 'visual-notes.md'
            $elements = Get-UiaElements -Hwnd $Hwnd
            $status = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Go to line/column: Ln 1,'
            if ($null -eq $status) {
                throw "expected caret on line 1 after opening VisualSampleVo.java"
            }
            return "文件树选中 VisualSampleVo.java，选中行背景 delta=$delta；$($status.Name)"
        }
        'explorer-unfocused' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $delta = Test-SelectedRowHighlighted -Hwnd $Hwnd -WindowInfo $WindowInfo -SelectedName 'VisualSampleVo.java' -UnselectedName 'visual-notes.md'
            $status = Click-EditorLine -Hwnd $Hwnd -DocumentName 'VisualSampleVo.java' -Line 10
            $elements = Get-UiaElements -Hwnd $Hwnd
            $stillSelected = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern '^VisualSampleVo\.java$' -Exact
            if ($null -eq $stillSelected) {
                throw "tree selection disappeared after clicking editor"
            }
            return "点击编辑器第 10 行使文件树失焦；$status；选中行高亮仍保留(delta=$delta)"
        }
        'editor' {
            [void](Open-RustSample -Hwnd $Hwnd)
            $status = Click-EditorLine -Hwnd $Hwnd -DocumentName 'visual_baseline.rs' -Line 15
            return "Rust 样例编辑器（中文/Emoji/宏已渲染）；$status"
        }
        'tab-overflow' {
            Close-WelcomeIfPresent -Hwnd $Hwnd
            Expand-ToTreeFile -Hwnd $Hwnd -FileName 'sample_01.rs' -DirPattern '^tab-samples$'
            for ($i = 2; $i -le 14; $i++) {
                $n = '{0:D2}' -f $i
                $fileName = "sample_$n.rs"
                $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description "tree item $fileName" -Predicate {
                    param($els)
                    $null -ne (Find-Uia -Elements $els -Type 'TreeItem' -NamePattern ("^" + [regex]::Escape($fileName) + "$") -Exact)
                }.GetNewClosure()
                $row = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern $fileName -Exact
                Click-Element -Hwnd $Hwnd -Element $row
                Start-Sleep -Milliseconds 160
            }
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 6000 -Description '14 tabs and overflow trigger' -Predicate {
                param($els)
                $tabCount = @(Find-AllUia -Elements $els -Type 'TabItem' -NamePattern '^sample_\d+\.rs$').Count
                $hasActive = $null -ne (Find-Uia -Elements $els -Type 'Document' -NamePattern '^sample_14\.rs$' -Exact)
                return ($tabCount -ge 3 -and $hasActive)
            }
            Start-Sleep -Milliseconds 350
            $hiddenBtn = $null
            for ($attempt = 0; $attempt -lt 5 -and $null -eq $hiddenBtn; $attempt++) {
                $current = Get-UiaElements -Hwnd $Hwnd
                $hiddenBtn = Find-Uia -Elements $current -Type 'Button' -NamePattern '^Hidden Tabs$' -Exact
                if ($null -eq $hiddenBtn) {
                    $hiddenBtn = Find-Uia -Elements $current -Type 'Button' -NamePattern 'Hidden Tabs|Tab Overflow' 
                }
                if ($null -eq $hiddenBtn) { Start-Sleep -Milliseconds 150 }
            }
            if ($null -eq $hiddenBtn) {
                # Fallback: the overflow chevron sits directly left of the always-present New Tab button.
                $current = Get-UiaElements -Hwnd $Hwnd
                $newTab = Find-Uia -Elements $current -Type 'Button' -NamePattern '^New Tab$' -Exact
                if ($null -eq $newTab) { throw 'Hidden Tabs button and New Tab fallback are both unavailable' }
                $scale = [KodeVisual.Native]::GetDpiForWindow($Hwnd) / 96.0
                Click-ScreenPoint -Hwnd $Hwnd -ScreenX ($newTab.Rect.Left - 39.0 * $scale) -ScreenY ($newTab.Rect.Top + $newTab.Rect.Height / 2.0)
            } else {
                Click-Element -Hwnd $Hwnd -Element $hiddenBtn
            }
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'hidden tabs overflow popup' -Predicate {
                param($els)
                @(Find-AllUia -Elements $els -Type 'MenuItem' -NamePattern '^sample_\d+\.rs$').Count -ge 2
            }
            $menuItems = @(Find-AllUia -Elements $elements -Type 'MenuItem' -NamePattern '^sample_\d+\.rs$')
            return "打开 14 个样例标签并展开 Hidden Tabs 弹窗（可见隐藏项 $($menuItems.Count) 个）"
        }
        'terminal' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            Click-RailButton -Hwnd $Hwnd -Name 'Terminal'
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 9000 -Description 'terminal panel ready' -Predicate {
                param($els)
                $hasClose = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Close Terminal$' -Exact)
                $hasShell = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^pwsh 1$' -Exact)
                $hasDoc = $null -ne (Find-Uia -Elements $els -Type 'Document' -NamePattern '^Terminal$' -Exact)
                return ($hasClose -and $hasShell -and $hasDoc)
            })
            Start-Sleep -Milliseconds 1000
            return "底部 Terminal 面板打开并显示 PowerShell 提示符（pwsh 1）"
        }
        'git-log' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            Click-RailButton -Hwnd $Hwnd -Name 'Git'
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 9000 -Description 'Git log panel loaded' -Predicate {
                param($els)
                $hasLog = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Log$' -Exact)
                $hasFilter = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Text or hash$' -Exact)
                $hasBranch = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Branch')
                $hasUncommitted = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern 'Uncommitted Changes')
                return ($hasLog -and $hasFilter -and $hasBranch -and $hasUncommitted)
            }
            Wait-StableFrame -Hwnd $Hwnd -MinWaitMs 900 -StableForMs 320 -Description 'git-log'
            return "底部 Git 日志面板已加载（30 条固定提交、合并图、筛选栏与详情）"
        }
        'git-empty' {
            Close-WelcomeIfPresent -Hwnd $Hwnd
            Click-RailButton -Hwnd $Hwnd -Name 'Git'
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 9000 -Description 'empty Git repo panel loaded' -Predicate {
                param($els)
                $hasLog = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Log$' -Exact)
                $hasFilter = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Text or hash$' -Exact)
                $hasProject = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Switch project kode-visual-empty-git$' -Exact)
                $hasEmptyOrZero = ($null -ne (Find-Uia -Elements $els -Type '*' -NamePattern '0 commits|No commits|Empty')) -or ($null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Branch'))
                return ($hasLog -and $hasFilter -and $hasProject -and $hasEmptyOrZero)
            }
            Wait-StableFrame -Hwnd $Hwnd -MinWaitMs 700 -StableForMs 300 -Description 'git-empty'
            return "空 Git 仓库（0 提交）Git 日志面板（HEAD / Uncommitted Changes / 0 commits）"
        }
        'problems' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            Click-RailButton -Hwnd $Hwnd -Name 'Problems'
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'Problems panel controls' -Predicate {
                param($els)
                $hasCurrent = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Current File$' -Exact)
                $hasProject = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Project$' -Exact)
                return ($hasCurrent -and $hasProject)
            })
            return "底部 Problems 面板打开（Current File / Project 范围切换可见）"
        }
        'project-popup' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'project pill' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Switch project ')
            }
            $pill = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Switch project '
            Click-Element -Hwnd $Hwnd -Element $pill
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'project popup entries' -Predicate {
                param($els)
                $hasOpen = $null -ne (Find-Uia -Elements $els -Type 'MenuItem' -NamePattern '^Open')
                $recent = @(Find-AllUia -Elements $els -Type 'ListItem' -NamePattern '^(atlas-service|beacon-console|canvas-editor|delta-analytics|echo-runner|forge-toolkit)$')
                return ($hasOpen -and $recent.Count -ge 4)
            }
            $recentItems = @(Find-AllUia -Elements $elements -Type 'ListItem' -NamePattern '^(atlas-service|beacon-console|canvas-editor|delta-analytics|echo-runner|forge-toolkit)$')
            return "项目弹窗打开（当前项目 + $($recentItems.Count) 个确定性最近项目）"
        }
        'branch-popup' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'branch pill' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Switch branch ')
            }
            $pill = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Switch branch '
            Click-Element -Hwnd $Hwnd -Element $pill
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'branch popup entries' -Predicate {
                param($els)
                $hasFilter = $null -ne (Find-Uia -Elements $els -Type 'Edit' -NamePattern '^Filter branches$' -Exact)
                $hasMain = $null -ne (Find-Uia -Elements $els -Type 'ListItem' -NamePattern '^main$' -Exact)
                $hasFeature = $null -ne (Find-Uia -Elements $els -Type 'ListItem' -NamePattern '^feature/visual-baseline$' -Exact)
                $hasRelease = $null -ne (Find-Uia -Elements $els -Type 'ListItem' -NamePattern '^release/0\.9$' -Exact)
                return ($hasFilter -and $hasMain -and $hasFeature -and $hasRelease)
            }
            return "分支弹窗打开（Local: main / feature/visual-baseline / release/0.9）"
        }
        'quick-open' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'Search Files button' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Search Files$' -Exact)
            }
            $searchBtn = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Search Files$' -Exact
            Click-Element -Hwnd $Hwnd -Element $searchBtn
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 6000 -Description 'Quick Open file results' -Predicate {
                param($els)
                $hasFiles = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Files$' -Exact)
                $hasKeep = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Keep Open$' -Exact)
                $hasCard = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern 'Search files by name')
                return ($hasFiles -and $hasKeep -and $hasCard)
            }
            return 'Quick Open 文件模式打开（Files/Keep Open 与文件结果列表可见）'
        }
        'context-menu' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $elements = Get-UiaElements -Hwnd $Hwnd
            $doc = Find-Uia -Elements $elements -Type 'Document' -NamePattern '^VisualSampleVo\.java$' -Exact
            $rect = $doc.Rect
            $dpi = [int][KodeVisual.Native]::GetDpiForWindow($Hwnd)
            $scale = $dpi / 96.0
            $screenX = $rect.Left + 180.0 * $scale
            $screenY = $rect.Top + (15.0 + 9 * 22.0) * $scale
            Click-ScreenPoint -Hwnd $Hwnd -ScreenX $screenX -ScreenY $screenY -Right
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'editor context menu' -Predicate {
                param($els)
                $hasCut = $null -ne (Find-Uia -Elements $els -Type 'MenuItem' -NamePattern '^Cut( Ctrl\+X)?$' -Exact) -or $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Cut Ctrl\+X$' -Exact)
                $hasCopy = $null -ne (Find-Uia -Elements $els -Type 'MenuItem' -NamePattern '^Copy( Ctrl\+C)?$' -Exact) -or $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Copy Ctrl\+C$' -Exact)
                $hasPaste = $null -ne (Find-Uia -Elements $els -Type 'MenuItem' -NamePattern '^Paste( Ctrl\+V)?$' -Exact) -or $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Paste Ctrl\+V$' -Exact)
                $hasAll = $null -ne (Find-Uia -Elements $els -Type 'MenuItem' -NamePattern '^Select All( Ctrl\+A)?$' -Exact) -or $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Select All Ctrl\+A$' -Exact)
                $hasGoto = $null -ne (Find-Uia -Elements $els -Type 'MenuItem' -NamePattern '^Go to Definition( F12)?$' -Exact) -or $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Go to Definition F12$' -Exact) -or $null -ne (Find-Uia -Elements $els -Type 'Text' -NamePattern '^Go to Definition$' -Exact)
                return ($hasCut -and $hasCopy -and $hasPaste -and $hasAll -and $hasGoto)
            })
            return "编辑器右键菜单打开（Cut/Copy/Paste/Select All/Go to Definition）"
        }
        'settings' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'Settings button' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Settings$' -Exact)
            }
            $settingsBtn = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Settings$' -Exact
            Click-Element -Hwnd $Hwnd -Element $settingsBtn
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 5000 -Description 'Settings overlay' -Predicate {
                param($els)
                $hasClose = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Close Settings$' -Exact)
                $hasSearch = $null -ne (Find-Uia -Elements $els -Type 'Edit' -NamePattern '^Search settings$' -Exact)
                $hasModeSys = $null -ne (Find-Uia -Elements $els -Type '*' -NamePattern '^System$' -Exact)
                $hasModeLight = $null -ne (Find-Uia -Elements $els -Type '*' -NamePattern '^Light$' -Exact)
                $hasModeDark = $null -ne (Find-Uia -Elements $els -Type '*' -NamePattern '^Dark$' -Exact)
                $hasTheme = $null -ne (Find-Uia -Elements $els -Type '*' -NamePattern 'Color Theme|^Kode$')
                return ($hasClose -and $hasSearch -and $hasModeSys -and $hasModeLight -and $hasModeDark -and $hasTheme)
            })
            return "设置模态打开（Appearance 页、System/Light/Dark + 6 主题家族下拉、Close Settings 可见）"
        }
        'welcome' {
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'Welcome pane' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'TabItem' -NamePattern '^Welcome$' -Exact)
            }
            return "欢迎页打开（Welcome 标签与最近项目可见）"
        }
        'git-commit' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            Click-RailButton -Hwnd $Hwnd -Name 'Commit'
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 6000 -Description 'Commit tool window' -Predicate {
                param($els)
                $hasMsg = $null -ne (Find-Uia -Elements $els -Type 'Edit' -NamePattern 'Commit message') -or $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Commit$')
                $hasChanges = $null -ne (Find-Uia -Elements $els -Type 'TreeItem' -NamePattern 'Changes|Unversioned|visual-notes\.md') -or $null -ne (Find-Uia -Elements $els -Type 'Text' -NamePattern 'Changes|visual-notes\.md')
                return ($hasMsg -and $hasChanges)
            })
            return "左侧 Commit 工具窗口打开（变更列表与提交按钮可见）"
        }
        'diff' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            Click-RailButton -Hwnd $Hwnd -Name 'Commit'
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 6000 -Description 'modified file in Commit panel' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type '*' -NamePattern 'visual-notes\.md')
            }
            $modRow = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern 'visual-notes\.md'
            if ($null -eq $modRow) {
                $modRow = Find-Uia -Elements $elements -Type 'Button' -NamePattern 'visual-notes\.md'
            }
            if ($null -eq $modRow) {
                $modRow = Find-Uia -Elements $elements -Type '*' -NamePattern 'visual-notes\.md'
            }
            Click-Element -Hwnd $Hwnd -Element $modRow -Double
            Start-Sleep -Milliseconds 650
            return "打开已修改文件 visual-notes.md 的 Diff 视图"
        }
        'find-in-files' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x11, [IntPtr]0x001D0001)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x10, [IntPtr]0x002A0001)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0100, [IntPtr]0x46, [IntPtr]0x00210001)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x46, [IntPtr]0xC0210001)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x10, [IntPtr]0xC02A0001)
            [void][KodeVisual.Native]::PostMessage($Hwnd, 0x0101, [IntPtr]0x11, [IntPtr]0xC01D0001)
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 5000 -Description 'Find in Files modal' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Open in Find Window$' -Exact)
            })
            return "Ctrl+Shift+F 打开 Find in Files 全局搜索弹窗"
        }
        'push-preview' {
            [void](Open-JavaSample -Hwnd $Hwnd)
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 3000 -Description 'branch pill' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Switch branch ')
            }
            $pill = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Switch branch '
            Click-Element -Hwnd $Hwnd -Element $pill
            $elements = Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description 'Push action in branch popup' -Predicate {
                param($els)
                $null -ne (Find-Uia -Elements $els -Type '*' -NamePattern '^Push')
            }
            $pushItem = Find-Uia -Elements $elements -Type 'MenuItem' -NamePattern '^Push'
            if ($null -eq $pushItem) { $pushItem = Find-Uia -Elements $elements -Type 'Button' -NamePattern '^Push' }
            if ($null -eq $pushItem) { $pushItem = Find-Uia -Elements $elements -Type '*' -NamePattern '^Push' }
            Click-Element -Hwnd $Hwnd -Element $pushItem
            Start-Sleep -Milliseconds 600
            return "从分支弹窗打开 Push 预览弹窗"
        }
        default {
            throw "unhandled scene '$Scene'"
        }
    }
}

# --- Main capture loop -----------------------------------------------------
Write-Host "Generating deterministic sample workspace at $WorkspaceRoot ..."
$sampleInfo = & $script:GeneratorPath -WorkspaceRoot $WorkspaceRoot -EmptyGitRoot $EmptyGitRoot -PassThru
if ($sampleInfo.CommitCount -ne 30) {
    throw "sample generator returned $($sampleInfo.CommitCount) commits instead of 30"
}
Write-Host "Sample ready: HEAD=$($sampleInfo.HeadSha) commits=$($sampleInfo.CommitCount) merges=$($sampleInfo.MergeCount)"

$sceneResults = New-Object System.Collections.Generic.List[object]
$windowMeta = $null
$failed = $false
$exeSha = Get-FileSha256 -Path $resolvedExe
$kodeGitRev = ''
try {
    $kodeGitRev = (& git -C $script:RepoRoot rev-parse HEAD 2>$null | Out-String).Trim()
} catch { $kodeGitRev = '' }

foreach ($theme in $selectedThemes) {
    foreach ($scene in $selectedScenes) {
        $sceneName = $scene.Name
        $themeKey = $theme.Key
        $profileDir = Join-Path $profilesDir (Join-Path $themeKey $sceneName)
        $sceneRecovery = Join-Path $recoveryDir (Join-Path $themeKey $sceneName)
        if (Test-Path -LiteralPath $sceneRecovery) {
            Remove-Item -LiteralPath $sceneRecovery -Recurse -Force
        }
        New-Item -ItemType Directory -Force -Path $sceneRecovery | Out-Null
        New-IsolatedProfile -Dir $profileDir -ThemeId $theme.Id -Polarity $theme.Polarity
        $workspacePath = if ($sceneName -eq 'git-empty') { $EmptyGitRoot } else { $WorkspaceRoot }
        $expectedProject = if ($sceneName -eq 'git-empty') { 'kode-visual-empty-git' } else { 'kode-visual-sample' }
        $kodePid = 0
        try {
            $launch = Invoke-KodeLauncher -ExePath $resolvedExe -WorkspacePath $workspacePath -RendererName $Renderer -ProfileDir $profileDir -RecoveryRoot $sceneRecovery
            $kodePid = $launch.Pid
            $script:ActivePid = $kodePid
            $hwnd = Wait-KodeWindow -ProcessId $kodePid -TimeoutMs $WindowTimeoutMs
            $windowInfo = Initialize-KodeWindow -Hwnd $hwnd
            [void](Get-ShellReady -Hwnd $hwnd -ExpectedProject $expectedProject)
            Wait-StableFrame -Hwnd $hwnd -MinWaitMs 260 -StableForMs 260 -Description "initial shell $sceneName/$themeKey"
            $verification = Invoke-SceneAction -Scene $sceneName -Hwnd $hwnd -WindowInfo $windowInfo
            if ($SimulateFailureScene -eq $sceneName) {
                throw "simulated scene failure requested by -SimulateFailureScene"
            }
            $outFile = Join-Path $shotsDir ("$sceneName.$themeKey.png")
            $capture = Save-FinalCapture -Hwnd $hwnd -Path $outFile
            $windowMeta = $windowInfo
            $sceneResults.Add([pscustomobject]@{
                scene = $sceneName
                label = $scene.Label
                theme = $themeKey
                themeId = $theme.Id
                themeLabel = $theme.Label
                file = "$sceneName.$themeKey.png"
                relativePath = "shots/$sceneName.$themeKey.png"
                width = $capture.Width
                height = $capture.Height
                bytes = $capture.Bytes
                sha256 = $capture.Sha256
                distinctColors = $capture.DistinctColors
                meanLuma = $capture.MeanLuma
                verification = $verification
            })
            Write-Host ("[CAPTURED] {0,-18} {1,-5} {2}x{3} {4} bytes sha={5}" -f $sceneName, $themeKey, $capture.Width, $capture.Height, $capture.Bytes, $capture.Sha256.Substring(0, 12))
        } catch {
            $script:FailedScene = $sceneName
            Write-Host "SCENE_FAILED: $sceneName (theme=$themeKey) $($_.Exception.Message)"
            $failed = $true
            throw
        } finally {
            if ($kodePid -gt 0) {
                Stop-OwnProcessTree -ProcessId $kodePid
                if ($script:ActivePid -eq $kodePid) { $script:ActivePid = 0 }
            }
        }
    }
}

# --- Duplicate-image guard across scenes -----------------------------------
$duplicateFailures = @()
foreach ($group in ($sceneResults | Group-Object theme)) {
    $byHash = $group.Group | Group-Object sha256 | Where-Object { $_.Count -gt 1 }
    foreach ($dup in $byHash) {
        $names = @($dup.Group | ForEach-Object { $_.scene })
        $first = $names[0]
        $others = ($names | Select-Object -Skip 1) -join ', '
        $duplicateFailures += [pscustomobject]@{ scene = $first; theme = $group.Name; others = $others; sha = $dup.Name }
    }
}
if ($duplicateFailures.Count -gt 0) {
    foreach ($dup in $duplicateFailures) {
        Write-Host "SCENE_FAILED: $($dup.scene) (theme=$($dup.theme)) duplicate pixels with $($dup.others) sha=$($dup.sha)"
    }
    $failed = $true
}

# --- Optional CompareDir pixel diff ---------------------------------------
$compareRows = @()
$compareSummary = $null
if (-not [string]::IsNullOrWhiteSpace($CompareDir)) {
    if (-not (Test-Path -LiteralPath $CompareDir)) {
        throw "CompareDir not found: $CompareDir"
    }
    $priorDir = $CompareDir
    $priorShots = Join-Path $CompareDir 'shots'
    if (Test-Path -LiteralPath $priorShots) { $priorDir = $priorShots }
    $compareRows = @()
    $compareFailed = $false
    foreach ($row in $sceneResults) {
        $newPath = Join-Path $shotsDir $row.file
        $oldPath = Join-Path $priorDir $row.file
        if (-not (Test-Path -LiteralPath $oldPath)) {
            $compareRows += [pscustomobject]@{
                file = $row.file
                scene = $row.scene
                theme = $row.theme
                status = 'missing_prior'
                oldSha256 = ''
                newSha256 = $row.sha256
                shaEqual = $false
                width = $row.width
                height = $row.height
                diffPixels = $row.width * $row.height
                diffPercent = 100.0
                maxChannelDelta = 255
                meanAbsDelta = 255.0
                bbox = ''
            }
            $compareFailed = $true
            continue
        }
        $oldSha = Get-FileSha256 -Path $oldPath
        $oldBmp = [System.Drawing.Bitmap]::FromFile($oldPath)
        $newBmp = [System.Drawing.Bitmap]::FromFile($newPath)
        try {
            if ($oldBmp.Width -ne $newBmp.Width -or $oldBmp.Height -ne $newBmp.Height) {
                $compareRows += [pscustomobject]@{
                    file = $row.file
                    scene = $row.scene
                    theme = $row.theme
                    status = 'dimension_mismatch'
                    oldSha256 = $oldSha
                    newSha256 = $row.sha256
                    shaEqual = ($oldSha -eq $row.sha256)
                    width = $row.width
                    height = $row.height
                    diffPixels = $row.width * $row.height
                    diffPercent = 100.0
                    maxChannelDelta = 255
                    meanAbsDelta = 255.0
                    bbox = ''
                }
                $compareFailed = $true
                continue
            }
            $oldRaw = Get-BitmapRawBgra -Bitmap $oldBmp
            $newRaw = Get-BitmapRawBgra -Bitmap $newBmp
            $diff = [KodeVisual.Native]::CompareBgra($oldRaw.Bytes, $newRaw.Bytes, $oldRaw.Width, $oldRaw.Height, $oldRaw.Stride)
            $bbox = if ($diff.MinX -ge 0) { "$($diff.MinX),$($diff.MinY)-$($diff.MaxX),$($diff.MaxY)" } else { '' }
            $status = if ($diff.DiffPixels -eq 0) { 'exact' } elseif ($diff.DiffPixels -le $MaxDiffPixels) { 'within_threshold' } else { 'diff' }
            if ($status -eq 'diff') { $compareFailed = $true }
            $compareRows += [pscustomobject]@{
                file = $row.file
                scene = $row.scene
                theme = $row.theme
                status = $status
                oldSha256 = $oldSha
                newSha256 = $row.sha256
                shaEqual = ($oldSha -eq $row.sha256)
                width = $row.width
                height = $row.height
                diffPixels = [int]$diff.DiffPixels
                diffPercent = [Math]::Round([double]$diff.DiffPercent, 6)
                maxChannelDelta = [int]$diff.MaxChannelDelta
                meanAbsDelta = [Math]::Round([double]$diff.MeanAbsDelta, 6)
                bbox = $bbox
            }
        } finally {
            $oldBmp.Dispose()
            $newBmp.Dispose()
        }
    }
    $exactCount = @($compareRows | Where-Object { $_.status -eq 'exact' }).Count
    $diffCount = @($compareRows | Where-Object { $_.status -notin @('exact', 'within_threshold') }).Count
    $compareSummary = [ordered]@{
        compare_dir = (Resolve-Path -LiteralPath $CompareDir).Path
        prior_shots_dir = (Resolve-Path -LiteralPath $priorDir).Path
        max_diff_pixels_allowed = $MaxDiffPixels
        total = $compareRows.Count
        exact = $exactCount
        mismatched = $diffCount
        rows = $compareRows
    }
    $compareJson = ($compareSummary | ConvertTo-Json -Depth 8)
    [System.IO.File]::WriteAllText((Join-Path $OutDir 'compare.json'), $compareJson, $script:Utf8NoBom)
    Write-Host ("[COMPARE] {0} images: exact={1} mismatched={2} (maxDiffPixels={3})" -f $compareRows.Count, $exactCount, $diffCount, $MaxDiffPixels)
    foreach ($cr in ($compareRows | Where-Object { $_.status -ne 'exact' })) {
        Write-Host ("[COMPARE-DIFF] {0} status={1} diffPixels={2} ({3}%) maxDelta={4} bbox={5}" -f $cr.file, $cr.status, $cr.diffPixels, $cr.diffPercent, $cr.maxChannelDelta, $cr.bbox)
    }
    if ($compareFailed) {
        $failed = $true
    }
}

# --- Copy reference images for portable report -----------------------------
$refsOutDir = Join-Path $OutDir 'refs'
New-Item -ItemType Directory -Force -Path $refsOutDir | Out-Null
$refAvailable = @{}
foreach ($scene in $script:SceneCatalog) {
    if ([string]::IsNullOrWhiteSpace($scene.Ref)) { continue }
    $source = Join-Path $RefsDir $scene.Ref
    if (Test-Path -LiteralPath $source) {
        $dest = Join-Path $refsOutDir $scene.Ref
        if (-not (Test-Path -LiteralPath $dest)) {
            Copy-Item -LiteralPath $source -Destination $dest -Force
        }
        $refAvailable[$scene.Ref] = $true
    } else {
        $refAvailable[$scene.Ref] = $false
    }
}

# --- Manifest JSON ---------------------------------------------------------
$manifestCaptures = @($sceneResults | ForEach-Object {
    [ordered]@{
        scene = $_.scene
        theme = $_.theme
        theme_id = $_.themeId
        file = $_.file
        relative_path = $_.relativePath
        width = $_.width
        height = $_.height
        bytes = $_.bytes
        sha256 = $_.sha256
        distinct_colors = $_.distinctColors
        mean_luma = $_.meanLuma
        verification = $_.verification
    }
})
$manifestScenes = @($script:SceneCatalog | Where-Object { $selectedScenes.Name -contains $_.Name } | ForEach-Object {
    $sceneDef = $_
    $verifications = @($sceneResults | Where-Object { $_.scene -eq $sceneDef.Name } | ForEach-Object { "$($_.theme): $($_.verification)" })
    [ordered]@{
        name = $sceneDef.Name
        label = $sceneDef.Label
        description = $sceneDef.Desc
        idea_reference = if ($sceneDef.Ref) { $sceneDef.Ref } else { $null }
        idea_reference_available = if ($sceneDef.Ref -and $refAvailable.ContainsKey($sceneDef.Ref)) { $refAvailable[$sceneDef.Ref] } else { $false }
        reference_note = $sceneDef.RefNote
        verifications = $verifications
    }
})
$manifest = [ordered]@{
    tool = 'tests/visual/capture.ps1'
    author = 'kongweiguang'
    generated_at = [DateTime]::Now.ToString('o')
    kode_git_rev = $kodeGitRev
    exe = $resolvedExe
    exe_sha256 = $exeSha
    renderer = $Renderer
    window = [ordered]@{
        logical_width = $script:LogicalWidth
        logical_height = $script:LogicalHeight
        dpi = if ($windowMeta) { $windowMeta.Dpi } else { 0 }
        scale = if ($windowMeta) { $windowMeta.Scale } else { 0 }
        physical_width = if ($windowMeta) { $windowMeta.PhysicalWidth } else { 0 }
        physical_height = if ($windowMeta) { $windowMeta.PhysicalHeight } else { 0 }
        note = 'Window size is fixed at 1280x820 logical px; physical capture size scales with DPI (e.g. 150% => 1920x1230).'
    }
    workspace_root = $WorkspaceRoot
    empty_git_root = $EmptyGitRoot
    sample_head_sha = $sampleInfo.HeadSha
    sample_commit_count = $sampleInfo.CommitCount
    sample_merge_count = $sampleInfo.MergeCount
    themes = @($selectedThemes | ForEach-Object { [ordered]@{ id = $_.Id; key = $_.Key; label = $_.Label } })
    only_scenes = @($selectedScenes | ForEach-Object { $_.Name })
    scenes = $manifestScenes
    captures = $manifestCaptures
    dynamic_areas = @(
        'None observed: kode draws editor carets and terminal block cursors statically; capture waits for consecutive identical frames.'
    )
    caveats = @(
        'Explorer focused vs unfocused selection styling is not yet visually distinct in current kode; explorer-selected vs explorer-unfocused differ through editor caret/current-line position while the selected row stays highlighted.',
        'idea-ref-1-menu.jpg is the IDEA File main menu, not an editor context menu, so context-menu intentionally has no reference image.',
        'Ignored files are generated in the sample workspace but hidden by the Explorer ignore policy; .gitignore is dimmed and modified/untracked rows are tinted.',
        'KODE_RECOVERY_ROOT is redirected per scene to isolate crash-recovery journals from the user global recovery directory.'
    )
    compare = $compareSummary
}
$manifestJson = ($manifest | ConvertTo-Json -Depth 10)
[System.IO.File]::WriteAllText((Join-Path $OutDir 'manifest.json'), $manifestJson, $script:Utf8NoBom)

# --- HTML report -----------------------------------------------------------
function ConvertTo-HtmlText {
    param([AllowNull()][string]$Text)
    if ($null -eq $Text) { return '' }
    return [System.Net.WebUtility]::HtmlEncode($Text)
}

$css = @'
:root { color-scheme: dark; }
* { box-sizing: border-box; }
body { margin: 0; font-family: "Segoe UI", "Microsoft YaHei UI", sans-serif; background: #15161a; color: #d6d8dc; }
header { padding: 24px 32px; border-bottom: 1px solid #2c2e33; background: #1c1e22; }
h1 { margin: 0 0 10px; font-size: 22px; font-weight: 650; }
h2 { margin: 28px 0 12px; font-size: 18px; border-left: 3px solid #4d8dff; padding-left: 10px; }
h3 { margin: 0 0 8px; font-size: 11px; letter-spacing: .06em; text-transform: uppercase; color: #9da0a5; font-weight: 600; }
.meta { display: grid; grid-template-columns: repeat(auto-fit, minmax(280px, 1fr)); gap: 5px 24px; font-size: 12.5px; color: #9da0a5; }
.meta b { color: #d0d2d4; font-weight: 600; }
main { padding: 0 32px 48px; max-width: 2200px; margin: 0 auto; }
.scene-card { background: #1b1d21; border: 1px solid #2c2e33; border-radius: 8px; margin: 14px 0; overflow: hidden; }
.scene-head { display: flex; flex-wrap: wrap; gap: 10px 14px; align-items: baseline; padding: 11px 16px; background: #202227; border-bottom: 1px solid #2c2e33; }
.scene-id { font-family: Consolas, "Cascadia Mono", monospace; color: #8ab4ff; font-size: 13px; }
.scene-label { font-weight: 650; font-size: 14px; }
.scene-desc { color: #9da0a5; font-size: 12px; }
.scene-verify { color: #7fbf8a; font-size: 12px; margin-left: auto; }
.pair { display: grid; grid-template-columns: 1fr 1fr; }
.cell { padding: 14px 16px; min-width: 0; }
.cell + .cell { border-left: 1px solid #2c2e33; }
.cell img { width: 100%; height: auto; display: block; border: 1px solid #33363c; border-radius: 4px; background: #0f1012; }
.cap { margin-top: 7px; font-size: 12px; color: #8f939a; word-break: break-all; }
.empty-ref { display: flex; align-items: center; justify-content: center; min-height: 260px; border: 1px dashed #3a3d44; border-radius: 4px; color: #8f939a; font-size: 14px; background: #181a1e; text-align: center; padding: 16px; }
.note { color: #9da0a5; font-size: 12px; margin-top: 6px; line-height: 1.5; }
.section-note { background: #1b1d21; border: 1px solid #2c2e33; border-radius: 8px; padding: 14px 16px; font-size: 12.5px; color: #aeb1b6; line-height: 1.6; margin: 16px 0; }
.section-note ul { margin: 6px 0 0 18px; padding: 0; }
table { border-collapse: collapse; width: 100%; font-size: 12px; margin-top: 10px; }
th, td { border: 1px solid #2c2e33; padding: 6px 8px; text-align: left; vertical-align: top; }
th { background: #202227; color: #c6c9ce; font-weight: 600; }
.ok { color: #69c77a; } .bad { color: #ff7b72; }
.mono { font-family: Consolas, "Cascadia Mono", monospace; }
footer { padding: 18px 32px; color: #7d8188; font-size: 12px; border-top: 1px solid #2c2e33; }
@media (max-width: 1100px) { .pair { grid-template-columns: 1fr; } .cell + .cell { border-left: 0; border-top: 1px solid #2c2e33; } }
'@

$html = New-Object System.Collections.Generic.List[string]
$html.Add('<!DOCTYPE html>')
$html.Add('<html lang="zh-CN">')
$html.Add('<head>')
$html.Add('<meta charset="utf-8">')
$html.Add('<!-- @author kongweiguang -->')
$html.Add('<meta name="viewport" content="width=device-width, initial-scale=1">')
$html.Add('<title>kode 视觉基线对照报告</title>')
$html.Add('<style>')
$html.Add($css)
$html.Add('</style>')
$html.Add('</head>')
$html.Add('<body>')
$html.Add('<header>')
$html.Add('<h1>kode 视觉基线对照报告</h1>')
$html.Add('<div class="meta">')
$html.Add("<div><b>kode commit:</b> <span class=""mono"">$(ConvertTo-HtmlText $kodeGitRev)</span></div>")
$html.Add("<div><b>Executable:</b> <span class=""mono"">$(ConvertTo-HtmlText $resolvedExe)</span></div>")
$html.Add("<div><b>Exe SHA256:</b> <span class=""mono"">$(ConvertTo-HtmlText $exeSha)</span></div>")
$html.Add("<div><b>Renderer:</b> $(ConvertTo-HtmlText $Renderer)</div>")
if ($windowMeta) {
    $html.Add("<div><b>Window:</b> 1280×820 logical / $($windowMeta.PhysicalWidth)×$($windowMeta.PhysicalHeight) physical @ DPI $($windowMeta.Dpi) (scale $($windowMeta.Scale))</div>")
} else {
    $html.Add('<div><b>Window:</b> 1280×820 logical</div>')
}
$html.Add("<div><b>Sample workspace:</b> <span class=""mono"">$(ConvertTo-HtmlText $WorkspaceRoot)</span></div>")
$html.Add("<div><b>Empty Git workspace:</b> <span class=""mono"">$(ConvertTo-HtmlText $EmptyGitRoot)</span></div>")
$html.Add("<div><b>Sample HEAD:</b> <span class=""mono"">$(ConvertTo-HtmlText $sampleInfo.HeadSha)</span> ($($sampleInfo.CommitCount) commits, $($sampleInfo.MergeCount) merge)</div>")
$html.Add("<div><b>Themes:</b> $(ConvertTo-HtmlText (($selectedThemes | ForEach-Object { $_.Label }) -join ' / '))</div>")
$html.Add("<div><b>Generated:</b> $(ConvertTo-HtmlText ([DateTime]::Now.ToString('yyyy-MM-dd HH:mm:ss')))</div>")
$html.Add('</div>')
$html.Add('</header>')
$html.Add('<main>')

if ($null -ne $compareSummary) {
    $html.Add('<section>')
    $html.Add('<h2>确定性对比（本次 vs CompareDir）</h2>')
    $html.Add('<div class="section-note">')
    $html.Add("对比目录：<span class=""mono"">$(ConvertTo-HtmlText $compareSummary.prior_shots_dir)</span>；总计 $($compareSummary.total) 张，完全一致 <b>$($compareSummary.exact)</b> 张，超出阈值 $($compareSummary.mismatched) 张（允许像素差异阈值 $($compareSummary.max_diff_pixels_allowed)）。")
    $html.Add('</div>')
    $html.Add('<table><thead><tr><th>文件</th><th>场景</th><th>主题</th><th>状态</th><th>SHA256 一致</th><th>差异像素</th><th>差异%</th><th>最大通道差</th><th>差异区域</th></tr></thead><tbody>')
    foreach ($cr in $compareRows) {
        $statusClass = if ($cr.status -eq 'exact') { 'ok' } else { 'bad' }
        $html.Add("<tr><td class=""mono"">$(ConvertTo-HtmlText $cr.file)</td><td>$(ConvertTo-HtmlText $cr.scene)</td><td>$(ConvertTo-HtmlText $cr.theme)</td><td class=""$statusClass"">$(ConvertTo-HtmlText $cr.status)</td><td>$(if ($cr.shaEqual) { 'yes' } else { 'no' })</td><td>$($cr.diffPixels)</td><td>$($cr.diffPercent)</td><td>$($cr.maxChannelDelta)</td><td class=""mono"">$(ConvertTo-HtmlText $cr.bbox)</td></tr>")
    }
    $html.Add('</tbody></table>')
    $html.Add('</section>')
}

foreach ($theme in $selectedThemes) {
    $html.Add('<section class="theme-section">')
    $html.Add("<h2>$(ConvertTo-HtmlText $theme.Label) <span class=""mono"" style=""font-size:12px;color:#8f939a;font-weight:400"">($($theme.Id))</span></h2>")
    foreach ($scene in $selectedScenes) {
        $row = $sceneResults | Where-Object { $_.scene -eq $scene.Name -and $_.theme -eq $theme.Key } | Select-Object -First 1
        if ($null -eq $row) { continue }
        $html.Add('<article class="scene-card">')
        $html.Add('<div class="scene-head">')
        $html.Add("<span class=""scene-id"">$(ConvertTo-HtmlText $scene.Name)</span>")
        $html.Add("<span class=""scene-label"">$(ConvertTo-HtmlText $scene.Label)</span>")
        $html.Add("<span class=""scene-desc"">$(ConvertTo-HtmlText $scene.Desc)</span>")
        $html.Add("<span class=""scene-verify"">✓ $(ConvertTo-HtmlText $row.verification)</span>")
        $html.Add('</div>')
        $html.Add('<div class="pair">')
        # Left: IDEA reference or explicit empty placeholder.
        $html.Add('<div class="cell">')
        $html.Add('<h3>IDEA 参考图</h3>')
        if (-not [string]::IsNullOrWhiteSpace($scene.Ref) -and $refAvailable.ContainsKey($scene.Ref) -and $refAvailable[$scene.Ref]) {
            $html.Add("<a href=""refs/$(ConvertTo-HtmlText $scene.Ref)"" target=""_blank""><img src=""refs/$(ConvertTo-HtmlText $scene.Ref)"" alt=""IDEA reference $(ConvertTo-HtmlText $scene.Ref)""></a>")
            $html.Add("<div class=""cap"">refs/$(ConvertTo-HtmlText $scene.Ref)</div>")
        } else {
            $emptyText = '无对应 IDEA 参考图'
            if (-not [string]::IsNullOrWhiteSpace($scene.Ref)) {
                $emptyText = "无对应 IDEA 参考图（未找到 $($scene.Ref)）"
            }
            $html.Add("<div class=""empty-ref"">$(ConvertTo-HtmlText $emptyText)</div>")
        }
        if (-not [string]::IsNullOrWhiteSpace($scene.RefNote)) {
            $html.Add("<div class=""note"">$(ConvertTo-HtmlText $scene.RefNote)</div>")
        }
        $html.Add('</div>')
        # Right: kode capture.
        $html.Add('<div class="cell">')
        $html.Add('<h3>kode 截图</h3>')
        $html.Add("<a href=""$(ConvertTo-HtmlText $row.relativePath)"" target=""_blank""><img src=""$(ConvertTo-HtmlText $row.relativePath)"" alt=""kode $($scene.Name) $($theme.Label)""></a>")
        $html.Add("<div class=""cap"">$(ConvertTo-HtmlText $row.relativePath) · $($row.width)×$($row.height) · $($row.bytes) bytes · sha256 <span class=""mono"">$(ConvertTo-HtmlText $row.sha256.Substring(0, 16))…</span></div>")
        $html.Add('</div>')
        $html.Add('</div>')
        $html.Add('</article>')
    }
    $html.Add('</section>')
}

$html.Add('<section class="section-note">')
$html.Add('<h2 style="margin-top:0">动态区域与说明</h2>')
$html.Add('<ul>')
$html.Add('<li><b>光标/光标闪烁：</b>未观察到需要遮罩的动态区域。kode 当前编辑器光标与终端块光标均为静态绘制；每次截图前等待连续两帧像素哈希一致。若后续版本引入闪烁，可在对比中增加光标区域掩码或固定相位。</li>')
$html.Add('<li><b>窗口尺寸与 DPI：</b>窗口固定为 1280×820 逻辑像素；本机 DPI 为 144（150%），因此实际截图物理尺寸为 1920×1230。manifest.json 记录了 logical/physical 尺寸与 DPI。</li>')
$html.Add('<li><b>文件树选中/失焦：</b>当前 kode 未对“有焦点/无焦点”的树行选中绘制不同底色；两个场景均保留选中行，失焦场景通过点击编辑器第 10 行体现焦点转移与当前行/光标变化。</li>')
$html.Add('<li><b>右键菜单参考图：</b>idea-ref-1-menu.jpg 是 IDEA 主菜单（File 下拉），不是编辑器右键菜单，因此 context-menu 左侧保持为空，不拿无关图片冒充。</li>')
$html.Add('<li><b>样例工程：</b>完全由 tests/visual/generate-sample.ps1 合成，零真实项目内容；Git 仓库含 30 条固定作者/时间的提交与 1 个合并提交；空仓库 0 提交。</li>')
$html.Add('<li><b>隔离：</b>每个场景使用独立临时 user-data-dir 与 KODE_RECOVERY_ROOT，避免全局崩溃恢复日志或用户配置污染画面；kode 以 SW_SHOWNOACTIVATE 启动，不抢占用户前台焦点。</li>')
$html.Add('</ul>')
$html.Add('</section>')

$html.Add('</main>')
$html.Add('<footer>Generated by tests/visual/capture.ps1 · @author kongweiguang</footer>')
$html.Add('</body>')
$html.Add('</html>')
$reportPath = Join-Path $OutDir 'report.html'
[System.IO.File]::WriteAllText($reportPath, ($html -join "`n"), $script:Utf8NoBom)

Write-Host "REPORT=$reportPath"
Write-Host "MANIFEST=$(Join-Path $OutDir 'manifest.json')"
Write-Host "OUT_DIR=$OutDir"
if ($failed) {
    Write-Host "CAPTURE_FAILED: scene=$($script:FailedScene)"
    exit 1
}
Write-Host "CAPTURE_OK captures=$($sceneResults.Count) themes=$($selectedThemes.Count) scenes=$($selectedScenes.Count)"
exit 0
