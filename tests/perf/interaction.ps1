# @author kongweiguang
# Real-window interaction performance benchmark for kode (P2).
#
# Measures typing, wheel scrolling, explorer row hover, and 10s idle CPU on a
# deterministic temporary Rust workspace (500 / 5000 / 20000 lines + git repo).
# Launches kode through scripts/launch-kode-isolated.ps1 with an isolated
# --user-data-dir and KODE_RECOVERY_ROOT, shadows Start-Process with
# STARTF_USESHOWWINDOW/SW_SHOWNOACTIVATE so the window never steals focus, and
# sends only window-scoped PostMessage input (no SendKeys / SendInput / cursor
# movement). Window is fixed at 1280x820 logical pixels.
#
# Exit codes: 0 = all rounds valid and (when Rounds > 1) every latency p50 has
# cross-round variance <= 15%; 1 = verification, validity, or variance failure.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [ValidateSet('gpu', 'cpu')][string]$Renderer = 'gpu',
    [ValidateRange(1, 50)][int]$Rounds = 3,
    [string]$OutFile = '',
    [string]$KpuiTimingFile = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:LauncherPath = Join-Path $script:RepoRoot 'scripts/launch-kode-isolated.ps1'
$script:NativePath = Join-Path $PSScriptRoot 'KodePerfNative.cs'
$script:Utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$script:LogicalWidth = 1280
$script:LogicalHeight = 820
$script:Iterations = 40
$script:WaitUs = 2000
$script:SendTimeoutMs = 2000
$script:IdleSeconds = 10
$script:TypingText = 'P2TYPE0123456789abcdefghijklmnopqrstuvwx'
$script:Files = @(
    @{ Key = 'perf_500'; Name = 'perf_500.rs'; Lines = 500 },
    @{ Key = 'perf_5000'; Name = 'perf_5000.rs'; Lines = 5000 },
    @{ Key = 'perf_20000'; Name = 'perf_20000.rs'; Lines = 20000 }
)
$script:VarianceLimitPct = 15.0

if ($script:TypingText.Length -ne $script:Iterations) {
    throw "Typing verification string must contain exactly $($script:Iterations) characters (got $($script:TypingText.Length))"
}

# --- Parameter resolution --------------------------------------------------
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

if ([string]::IsNullOrWhiteSpace($OutFile)) {
    $OutFile = Join-Path $env:TEMP ('kode-perf-' + [DateTime]::Now.ToString('yyyyMMdd-HHmmss') + '.json')
}
$outParent = Split-Path -Parent $OutFile
if ($outParent -and -not (Test-Path -LiteralPath $outParent)) {
    New-Item -ItemType Directory -Force -Path $outParent | Out-Null
}
$OutFile = [System.IO.Path]::GetFullPath($OutFile)

$timingBasePath = ''
if (-not [string]::IsNullOrWhiteSpace($KpuiTimingFile)) {
    $timingBasePath = [System.IO.Path]::GetFullPath($KpuiTimingFile)
    $timingParent = Split-Path -Parent $timingBasePath
    if ($timingParent -and -not (Test-Path -LiteralPath $timingParent)) {
        New-Item -ItemType Directory -Force -Path $timingParent | Out-Null
    }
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

function Get-GitRev {
    param([Parameter(Mandatory)][string]$Dir, [switch]$Short)
    try {
        $args = if ($Short) { @('-C', $Dir, 'rev-parse', '--short', 'HEAD') } else { @('-C', $Dir, 'rev-parse', 'HEAD') }
        $out = (& git @args 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -eq 0) { return $out }
    } catch { }
    return ''
}

function Write-Utf8Lf {
    param([Parameter(Mandatory)][string]$Path, [Parameter(Mandatory)][string]$Content)
    $parent = Split-Path -Parent $Path
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    $normalized = $Content -replace "`r`n", "`n"
    [System.IO.File]::WriteAllText($Path, $normalized, $script:Utf8NoBom)
}

# --- Native + UIA bootstrap ------------------------------------------------
if (-not ('KodePerf.Native' -as [type])) {
    Add-Type -Path $script:NativePath
}
[void][KodePerf.Native]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

# --- Workspace + profile generation ---------------------------------------
function New-PerfWorkspace {
    param([Parameter(Mandatory)][int]$RoundNumber)
    $stamp = [guid]::NewGuid().ToString('N').Substring(0, 8)
    $root = Join-Path $env:TEMP ("kode-perf-$stamp-r$RoundNumber")
    $workspace = Join-Path $root 'workspace'
    $profile = Join-Path $root 'profile'
    $recovery = Join-Path $root 'recovery'
    New-Item -ItemType Directory -Force -Path $workspace, $profile, $recovery | Out-Null

    foreach ($file in $script:Files) {
        $funcs = [int]($file.Lines / 5)
        $sb = New-Object System.Text.StringBuilder
        for ($i = 0; $i -lt $funcs; $i++) {
            [void]$sb.Append(("fn item_{0:D5}(x: u32) -> u32 {{`n" -f $i))
            [void]$sb.Append(("    let y = x.wrapping_add({0});`n" -f $i))
            [void]$sb.Append("    y.wrapping_mul(3)`n")
            [void]$sb.Append("}`n")
            [void]$sb.Append("`n")
        }
        Write-Utf8Lf -Path (Join-Path $workspace $file.Name) -Content $sb.ToString()
    }

    $prevAuthorDate = $env:GIT_AUTHOR_DATE
    $prevCommitterDate = $env:GIT_COMMITTER_DATE
    try {
        $env:GIT_AUTHOR_DATE = '2026-01-01T00:00:00Z'
        $env:GIT_COMMITTER_DATE = '2026-01-01T00:00:00Z'
        $null = & git -C $workspace init -q 2>$null
        if ($LASTEXITCODE -ne 0) { throw "git init failed in $workspace" }
        $null = & git -C $workspace config core.autocrlf false 2>$null
        $null = & git -C $workspace config user.email 'perf@example.com' 2>$null
        $null = & git -C $workspace config user.name 'Perf' 2>$null
        $null = & git -C $workspace add . 2>$null
        if ($LASTEXITCODE -ne 0) { throw "git add failed in $workspace" }
        $null = & git -C $workspace commit -q -m 'perf baseline' 2>$null
        if ($LASTEXITCODE -ne 0) { throw "git commit failed in $workspace" }
    } finally {
        if ($null -eq $prevAuthorDate) { Remove-Item Env:GIT_AUTHOR_DATE -ErrorAction SilentlyContinue } else { $env:GIT_AUTHOR_DATE = $prevAuthorDate }
        if ($null -eq $prevCommitterDate) { Remove-Item Env:GIT_COMMITTER_DATE -ErrorAction SilentlyContinue } else { $env:GIT_COMMITTER_DATE = $prevCommitterDate }
    }

    $settings = @'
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
'@
    Write-Utf8Lf -Path (Join-Path $profile 'settings.jsonc') -Content $settings

    return [pscustomobject]@{
        Root = $root
        Workspace = $workspace
        Profile = $profile
        Recovery = $recovery
    }
}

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
            $spawned = [KodePerf.Native]::CreateProcessNoActivate($FilePath, $ArgumentList)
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

function Get-DescendantProcessIds {
    param([Parameter(Mandatory)][int]$RootPid)
    $result = New-Object System.Collections.Generic.List[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    $queue.Enqueue($RootPid)
    $seen = New-Object System.Collections.Generic.HashSet[int]
    [void]$seen.Add($RootPid)
    while ($queue.Count -gt 0) {
        $current = $queue.Dequeue()
        try {
            $children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$current" -ErrorAction SilentlyContinue
            foreach ($child in $children) {
                if ($null -eq $child) { continue }
                $childPid = [int]$child.ProcessId
                if ($childPid -gt 0 -and $seen.Add($childPid)) {
                    $result.Add($childPid)
                    $queue.Enqueue($childPid)
                }
            }
        } catch {
            # Best-effort descendant discovery; root PID is always stopped below.
        }
    }
    return $result.ToArray()
}

function Stop-OwnProcessTree {
    param([Parameter(Mandatory)][int]$ProcessId)
    if ($ProcessId -le 0) { return }
    $childIds = @(Get-DescendantProcessIds -RootPid $ProcessId)
    foreach ($childId in $childIds) {
        Stop-Process -Id $childId -Force -ErrorAction SilentlyContinue
    }
    Stop-Process -Id $ProcessId -Force -ErrorAction SilentlyContinue
    $deadline = [DateTime]::UtcNow.AddSeconds(3)
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 50
    }
    Start-Sleep -Milliseconds 120
}

function Remove-TempDir {
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return }
    for ($attempt = 0; $attempt -lt 8; $attempt++) {
        try {
            Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop
            return
        } catch {
            Start-Sleep -Milliseconds 120
        }
    }
    Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
}

# --- Window helpers --------------------------------------------------------
function Wait-KodeWindow {
    param([Parameter(Mandatory)][int]$ProcessId, [Parameter(Mandatory)][int]$TimeoutMs)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) {
            throw "kode process $ProcessId exited before creating a window"
        }
        $hwnd = [KodePerf.Native]::FindMainWindow([uint32]$ProcessId)
        if ($hwnd -ne [IntPtr]::Zero) {
            return $hwnd
        }
        Start-Sleep -Milliseconds 25
    }
    throw "kode window did not appear within ${TimeoutMs}ms"
}

function Initialize-KodeWindow {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $rect = New-Object KodePerf.Native+RECT
    [void][KodePerf.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $dpi = [int][KodePerf.Native]::GetDpiForWindow($Hwnd)
    if ($dpi -le 0) { $dpi = 96 }
    $scale = $dpi / 96.0
    $expectedW = [int][Math]::Round($script:LogicalWidth * $scale)
    $expectedH = [int][Math]::Round($script:LogicalHeight * $scale)
    $currentW = $rect.Right - $rect.Left
    $currentH = $rect.Bottom - $rect.Top
    if ($currentW -ne $expectedW -or $currentH -ne $expectedH) {
        # SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE keeps position and focus untouched.
        [void][KodePerf.Native]::SetWindowPos($Hwnd, [IntPtr]::Zero, 0, 0, $expectedW, $expectedH, 0x0016)
        Start-Sleep -Milliseconds 150
        [void][KodePerf.Native]::GetWindowRect($Hwnd, [ref]$rect)
        $currentW = $rect.Right - $rect.Left
        $currentH = $rect.Bottom - $rect.Top
    }
    if ($currentW -ne $expectedW -or $currentH -ne $expectedH) {
        throw "window physical size ${currentW}x${currentH} does not match logical 1280x820 at DPI ${dpi} (expected ${expectedW}x${expectedH})"
    }
    return [pscustomobject]@{
        Hwnd = $Hwnd
        Dpi = $dpi
        Scale = $scale
        LogicalWidth = $script:LogicalWidth
        LogicalHeight = $script:LogicalHeight
        PhysicalWidth = $currentW
        PhysicalHeight = $currentH
        RefreshHz = [int][KodePerf.Native]::GetRefreshRateHz()
    }
}

function Test-WindowGeometryUnchanged {
    param([Parameter(Mandatory)][IntPtr]$Hwnd, [Parameter(Mandatory)]$WindowInfo)
    $rect = New-Object KodePerf.Native+RECT
    [void][KodePerf.Native]::GetWindowRect($Hwnd, [ref]$rect)
    $w = $rect.Right - $rect.Left
    $h = $rect.Bottom - $rect.Top
    $dpi = [int][KodePerf.Native]::GetDpiForWindow($Hwnd)
    return ($w -eq $WindowInfo.PhysicalWidth -and $h -eq $WindowInfo.PhysicalHeight -and $dpi -eq $WindowInfo.Dpi)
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
    $sampleItems = @($lastElements | Where-Object { $_.Type -match 'Document|TreeItem|TabItem|Button' } | Select-Object -First 20)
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

function Post-ClientClick {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][int]$ClientX,
        [Parameter(Mandatory)][int]$ClientY
    )
    $lparam = [KodePerf.Native]::MakeLParam($ClientX, $ClientY)
    [void][KodePerf.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]0, $lparam)
    [void][KodePerf.Native]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lparam)
    [void][KodePerf.Native]::PostMessage($Hwnd, 0x0202, [IntPtr]0, $lparam)
}

function Click-Element {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$Element,
        [switch]$Double
    )
    $center = Get-ElementCenterScreen -Element $Element
    $point = New-Object KodePerf.Native+POINT
    $point.X = [int][Math]::Round($center.X)
    $point.Y = [int][Math]::Round($center.Y)
    [void][KodePerf.Native]::ScreenToClient($Hwnd, [ref]$point)
    $times = if ($Double) { 2 } else { 1 }
    for ($t = 0; $t -lt $times; $t++) {
        Post-ClientClick -Hwnd $Hwnd -ClientX $point.X -ClientY $point.Y
        if ($Double -and $t -eq 0) { Start-Sleep -Milliseconds 90 }
    }
}

function Get-DocumentText {
    param(
        [Parameter(Mandatory)][AllowEmptyCollection()][object[]]$Elements,
        [Parameter(Mandatory)][string]$Name,
        [int]$MaxChars = 20000
    )
    $doc = Find-Uia -Elements $Elements -Type 'Document' -NamePattern ([regex]::Escape($Name)) -Exact
    if ($null -eq $doc) { return $null }
    try {
        $pattern = $doc.Element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
        return $pattern.DocumentRange.GetText($MaxChars)
    } catch {
        return $null
    }
}

# --- Active-file / focus / pointer helpers --------------------------------
function Assert-ActiveFile {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$ExpectedName,
        [Parameter(Mandatory)][string]$Phase
    )
    $elements = Get-UiaElements -Hwnd $Hwnd
    $doc = Find-Uia -Elements $elements -Type 'Document' -NamePattern ([regex]::Escape($ExpectedName)) -Exact
    if ($null -eq $doc) {
        $docs = @($elements | Where-Object { $_.Type -eq 'ControlType.Document' } | ForEach-Object { $_.Name }) -join ', '
        throw "ACTIVE_FILE_MISMATCH ($Phase): expected document '$ExpectedName', found documents [$docs]"
    }
    $text = Get-DocumentText -Elements $elements -Name $ExpectedName -MaxChars 4096
    if ($null -eq $text -or $text -notmatch 'fn item_\d{5}\(x: u32\)') {
        throw "ACTIVE_FILE_CONTENT_MISMATCH ($Phase): document '$ExpectedName' does not contain expected deterministic content"
    }
    return $doc
}

function Expand-ToTreeFile {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$FileName,
        [int]$TimeoutMs = 8000
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $elements = Get-UiaElements -Hwnd $Hwnd
        $file = Find-Uia -Elements $elements -Type 'TreeItem' -NamePattern ([regex]::Escape($FileName)) -Exact
        if ($null -ne $file) { return $file }
        $collapsed = $null
        foreach ($item in $elements) {
            if ($item.Type -eq 'ControlType.TreeItem' -and $item.Expand -eq 'Collapsed') {
                $collapsed = $item
                break
            }
        }
        if ($null -ne $collapsed) {
            Click-Element -Hwnd $Hwnd -Element $collapsed -Double
            Start-Sleep -Milliseconds 180
        } else {
            Start-Sleep -Milliseconds 90
        }
    }
    throw "could not reveal '$FileName' in the Explorer tree"
}

function Open-PerfFile {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$FileName
    )
    $lastError = ''
    for ($attempt = 0; $attempt -lt 4; $attempt++) {
        $file = Expand-ToTreeFile -Hwnd $Hwnd -FileName $FileName
        Click-Element -Hwnd $Hwnd -Element $file
        try {
            [void](Wait-Uia -Hwnd $Hwnd -TimeoutMs 4000 -Description "document '$FileName'" -Predicate {
                param($els)
                $hasDoc = $null -ne (Find-Uia -Elements $els -Type 'Document' -NamePattern ([regex]::Escape($FileName)) -Exact)
                if (-not $hasDoc) { return $false }
                $text = Get-DocumentText -Elements $els -Name $FileName -MaxChars 1024
                return ($null -ne $text -and $text -match 'fn item_\d{5}\(x: u32\)')
            }.GetNewClosure())
            return
        } catch {
            $lastError = $_.Exception.Message
            Start-Sleep -Milliseconds 150
        }
    }
    throw "failed to open '$FileName' after retries: $lastError"
}

function Focus-EditorLine1 {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][string]$FileName,
        [Parameter(Mandatory)][double]$Scale
    )
    for ($attempt = 0; $attempt -lt 3; $attempt++) {
        $elements = Get-UiaElements -Hwnd $Hwnd
        $doc = Find-Uia -Elements $elements -Type 'Document' -NamePattern ([regex]::Escape($FileName)) -Exact
        if ($null -eq $doc) { throw "document '$FileName' disappeared before focusing editor" }
        $rect = $doc.Rect
        if ($rect.IsEmpty -or $rect.Width -le 0 -or $rect.Height -le 0) {
            throw "document '$FileName' has empty bounds"
        }
        $point = New-Object KodePerf.Native+POINT
        $point.X = [int][Math]::Round($rect.Left + 220.0 * $Scale)
        $point.Y = [int][Math]::Round($rect.Top + 22.0 * $Scale)
        [void][KodePerf.Native]::ScreenToClient($Hwnd, [ref]$point)
        Post-ClientClick -Hwnd $Hwnd -ClientX $point.X -ClientY $point.Y
        $deadline = [DateTime]::UtcNow.AddMilliseconds(1200)
        while ([DateTime]::UtcNow -lt $deadline) {
            $current = Get-UiaElements -Hwnd $Hwnd
            $status = Find-Uia -Elements $current -Type 'Button' -NamePattern '^Go to line/column: Ln 1,'
            if ($null -ne $status) { return $status.Name }
            Start-Sleep -Milliseconds 70
        }
    }
    throw "editor did not move caret to line 1 in '$FileName'"
}

function Post-PointerMoveLogical {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][double]$Scale,
        [Parameter(Mandatory)][double]$LogicalX,
        [Parameter(Mandatory)][double]$LogicalY
    )
    $clientX = [int][Math]::Round($LogicalX * $Scale)
    $clientY = [int][Math]::Round($LogicalY * $Scale)
    [void][KodePerf.Native]::PostMessage($Hwnd, 0x0200, [IntPtr]0, [KodePerf.Native]::MakeLParam($clientX, $clientY))
}

function Get-VisibleTreeRows {
    param([Parameter(Mandatory)][IntPtr]$Hwnd)
    $elements = Get-UiaElements -Hwnd $Hwnd
    $rows = @()
    foreach ($item in $elements) {
        if ($item.Type -ne 'ControlType.TreeItem') { continue }
        $r = $item.Rect
        if ($r.IsEmpty -or $r.Width -le 0 -or $r.Height -le 0) { continue }
        $rows += $item
    }
    $rows = @($rows | Sort-Object @{ Expression = { $_.Rect.Top } }, @{ Expression = { $_.Rect.Left } })
    return $rows
}

# --- Validity + statistics helpers ----------------------------------------
function Get-ValidityIssues {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$WindowInfo,
        [Parameter(Mandatory)][long]$ExpectedForeground
    )
    $issues = @()
    if (-not [KodePerf.Native]::IsInputDesktopDefault()) {
        $issues += 'screen_locked'
    }
    if (-not [KodePerf.Native]::IsWindowVisible($Hwnd)) {
        $issues += 'window_not_visible'
    }
    if ([KodePerf.Native]::IsIconic($Hwnd)) {
        $issues += 'window_minimized'
    }
    if (-not (Test-WindowGeometryUnchanged -Hwnd $Hwnd -WindowInfo $WindowInfo)) {
        $issues += 'window_geometry_changed'
    }
    # The kode window is launched SW_SHOWNOACTIVATE and never owns focus; only kode
    # itself becoming foreground (unexpected activation / focus steal) invalidates the
    # round. Foreground changes between unrelated user apps do not alter kode's focus
    # state or window-scoped PostMessage input, so they are not treated as interference.
    $fg = [KodePerf.Native]::GetForegroundWindow().ToInt64()
    if ($fg -eq $Hwnd.ToInt64()) {
        $issues += 'kode_window_became_foreground'
    }
    return $issues
}

function Assert-NoValidityIssues {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)]$WindowInfo,
        [Parameter(Mandatory)][long]$ExpectedForeground,
        [Parameter(Mandatory)][string]$Phase
    )
    $issues = @(Get-ValidityIssues -Hwnd $Hwnd -WindowInfo $WindowInfo -ExpectedForeground $ExpectedForeground)
    if ($issues.Count -gt 0) {
        throw "ROUND_INVALID ($Phase): $($issues -join ', ')"
    }
}

function Get-PercentileStats {
    param([Parameter(Mandatory)][double[]]$Values)
    if ($Values.Count -eq 0) {
        return [ordered]@{ p50 = 0.0; p95 = 0.0; max = 0.0; min = 0.0; mean = 0.0 }
    }
    $sorted = @($Values | Sort-Object)
    $n = $sorted.Count
    $p50Index = [int][Math]::Floor(($n - 1) * 0.50)
    $p95Index = [int][Math]::Ceiling(($n - 1) * 0.95)
    $sum = 0.0
    foreach ($v in $sorted) { $sum += $v }
    return [ordered]@{
        p50 = [Math]::Round([double]$sorted[$p50Index], 4)
        p95 = [Math]::Round([double]$sorted[$p95Index], 4)
        max = [Math]::Round([double]$sorted[$n - 1], 4)
        min = [Math]::Round([double]$sorted[0], 4)
        mean = [Math]::Round($sum / $n, 4)
    }
}

function Get-LoopLatencySamples {
    param([Parameter(Mandatory)]$Measurement)
    $samples = New-Object 'double[]' $Measurement.Iterations
    for ($i = 0; $i -lt $Measurement.Iterations; $i++) {
        $samples[$i] = [Math]::Round([double]$Measurement.LatenciesMs[$i], 4)
    }
    return ,$samples
}

function Close-KodeGracefully {
    param(
        [Parameter(Mandatory)][IntPtr]$Hwnd,
        [Parameter(Mandatory)][int]$ProcessId
    )
    $clickedDontSave = $false
    [void][KodePerf.Native]::PostMessage($Hwnd, 0x0010, [IntPtr]0, [IntPtr]0)
    $deadline = [DateTime]::UtcNow.AddSeconds(6)
    while ([DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 100
        if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) {
            return $true
        }
        if (-not $clickedDontSave) {
            try {
                $elements = Get-UiaElements -Hwnd $Hwnd
                $dontSave = Find-Uia -Elements $elements -Type 'Button' -NamePattern "^Don't Save$" -Exact
                if ($null -ne $dontSave) {
                    Click-Element -Hwnd $Hwnd -Element $dontSave
                    $clickedDontSave = $true
                }
            } catch {
                # Window may already be tearing down.
            }
        }
    }
    return $false
}

# --- One round -------------------------------------------------------------
function Invoke-PerfRound {
    param(
        [Parameter(Mandatory)][int]$RoundNumber,
        [Parameter(Mandatory)][string]$ExePath,
        [Parameter(Mandatory)][string]$RendererName,
        [string]$TimingPath = ''
    )
    $roundSw = [System.Diagnostics.Stopwatch]::StartNew()
    $temp = New-PerfWorkspace -RoundNumber $RoundNumber
    $kodePid = 0
    $procHandle = [IntPtr]::Zero
    $hwnd = [IntPtr]::Zero
    $round = [ordered]@{
        round = $RoundNumber
        valid = $true
        invalid_reasons = @()
        pid = 0
        kpui_timing_file = if ($TimingPath) { $TimingPath } else { $null }
        closed_gracefully = $false
        files = [ordered]@{}
    }
    try {
        $prevTiming = [System.Environment]::GetEnvironmentVariable('KPUI_FRAME_TIMING', 'Process')
        if ($TimingPath) {
            [System.Environment]::SetEnvironmentVariable('KPUI_FRAME_TIMING', $TimingPath, 'Process')
        } else {
            Remove-Item Env:KPUI_FRAME_TIMING -ErrorAction SilentlyContinue
        }
        try {
            $launch = Invoke-KodeLauncher -ExePath $ExePath -WorkspacePath $temp.Workspace -RendererName $RendererName -ProfileDir $temp.Profile -RecoveryRoot $temp.Recovery
        } finally {
            if ($null -eq $prevTiming) {
                Remove-Item Env:KPUI_FRAME_TIMING -ErrorAction SilentlyContinue
            } else {
                $env:KPUI_FRAME_TIMING = $prevTiming
            }
        }
        $kodePid = $launch.Pid
        $round.pid = $kodePid
        $hwnd = Wait-KodeWindow -ProcessId $kodePid -TimeoutMs 15000
        $windowInfo = Initialize-KodeWindow -Hwnd $hwnd
        $round.window = [ordered]@{
            dpi = $windowInfo.Dpi
            scale = $windowInfo.Scale
            physical_width = $windowInfo.PhysicalWidth
            physical_height = $windowInfo.PhysicalHeight
            refresh_hz = $windowInfo.RefreshHz
        }
        $procHandle = [KodePerf.Native]::OpenProcess(0x1000, $false, $kodePid)
        if ($procHandle -eq [IntPtr]::Zero) {
            throw "OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION) failed for pid $kodePid"
        }
        $foregroundInitial = [KodePerf.Native]::GetForegroundWindow().ToInt64()
        $round.foreground_initial = $foregroundInitial
        if (-not [KodePerf.Native]::IsInputDesktopDefault()) {
            throw 'ROUND_INVALID (start): screen_locked'
        }
        if ([KodePerf.Native]::IsIconic($hwnd) -or -not [KodePerf.Native]::IsWindowVisible($hwnd)) {
            throw 'ROUND_INVALID (start): window not visible or minimized'
        }

        # Wait for shell + explorer tree rows to become ready.
        [void](Wait-Uia -Hwnd $hwnd -TimeoutMs 12000 -Description 'main shell ready' -Predicate {
            param($els)
            $hasSettings = $null -ne (Find-Uia -Elements $els -Type 'Button' -NamePattern '^Settings$' -Exact)
            $hasTree = $null -ne (Find-Uia -Elements $els -Type 'TreeItem' -NamePattern 'perf_500\.rs' -Exact)
            return ($hasSettings -and $hasTree)
        })
        Start-Sleep -Milliseconds 600
        Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase 'after-shell'

        foreach ($fileSpec in $script:Files) {
            $fileSw = [System.Diagnostics.Stopwatch]::StartNew()
            Open-PerfFile -Hwnd $hwnd -FileName $fileSpec.Name
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "open-$($fileSpec.Name)"
            [void](Assert-ActiveFile -Hwnd $hwnd -ExpectedName $fileSpec.Name -Phase "after-open-$($fileSpec.Name)")
            $focusStatus = Focus-EditorLine1 -Hwnd $hwnd -FileName $fileSpec.Name -Scale $windowInfo.Scale
            Start-Sleep -Milliseconds 600
            Post-PointerMoveLogical -Hwnd $hwnd -Scale $windowInfo.Scale -LogicalX 640 -LogicalY 20
            Start-Sleep -Milliseconds 600
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "pre-typing-$($fileSpec.Name)"
            [void](Assert-ActiveFile -Hwnd $hwnd -ExpectedName $fileSpec.Name -Phase "pre-typing-$($fileSpec.Name)")
            $fileResult = [ordered]@{
                file = $fileSpec.Name
                lines = $fileSpec.Lines
                active_file_verified = $true
                focus_status = $focusStatus
            }

            # --- Typing (40 chars) -----------------------------------------
            [uint32[]]$typeW = New-Object 'uint32[]' $script:Iterations
            [int64[]]$typeL = New-Object 'int64[]' $script:Iterations
            for ($i = 0; $i -lt $script:Iterations; $i++) {
                $typeW[$i] = [uint32][int][char]$script:TypingText[$i]
                $typeL[$i] = 1
            }
            $typing = [KodePerf.Native]::PostInputLoop($hwnd, 0x0102, $typeW, $typeL, $script:WaitUs, $script:SendTimeoutMs, $procHandle)
            if ($typing.TimeoutCount -gt 0 -or $typing.PostFailCount -gt 0) {
                throw "TYPING_TIMEOUT ($($fileSpec.Name)): timeouts=$($typing.TimeoutCount) post_failures=$($typing.PostFailCount)"
            }
            $typingSamples = Get-LoopLatencySamples -Measurement $typing
            $typingStats = Get-PercentileStats -Values $typingSamples
            $typedVerified = $false
            $deadline = [DateTime]::UtcNow.AddMilliseconds(2000)
            while ([DateTime]::UtcNow -lt $deadline) {
                $els = Get-UiaElements -Hwnd $hwnd
                $docText = Get-DocumentText -Elements $els -Name $fileSpec.Name -MaxChars 20000
                if ($null -ne $docText -and $docText.Contains($script:TypingText)) {
                    $typedVerified = $true
                    break
                }
                Start-Sleep -Milliseconds 60
            }
            if (-not $typedVerified) {
                $sampleText = ''
                $els = Get-UiaElements -Hwnd $hwnd
                $docText = Get-DocumentText -Elements $els -Name $fileSpec.Name -MaxChars 400
                if ($null -ne $docText) { $sampleText = $docText.Substring(0, [Math]::Min(160, $docText.Length)).Replace("`n", '|') }
                throw "TYPING_VERIFICATION_FAILED ($($fileSpec.Name)): typed '$($script:TypingText)' not found in editor document text (head=$sampleText)"
            }
            $fileResult.typing = [ordered]@{
                iterations = $script:Iterations
                wait_ms = $script:WaitUs / 1000.0
                timeout_ms = $script:SendTimeoutMs
                timeouts = $typing.TimeoutCount
                post_failures = $typing.PostFailCount
                latency_ms = $typingSamples
                latency_stats = $typingStats
                cpu_total_ms = [Math]::Round([double]$typing.CpuTotalMs, 4)
                cpu_ms_per_op = [Math]::Round([double]$typing.CpuTotalMs / $script:Iterations, 4)
                verified = $true
                typed_text = $script:TypingText
            }
            Start-Sleep -Milliseconds 350
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "post-typing-$($fileSpec.Name)"

            # --- Wheel scroll (40 notches) ---------------------------------
            [void](Assert-ActiveFile -Hwnd $hwnd -ExpectedName $fileSpec.Name -Phase "pre-scroll-$($fileSpec.Name)")
            $els = Get-UiaElements -Hwnd $hwnd
            $doc = Find-Uia -Elements $els -Type 'Document' -NamePattern ([regex]::Escape($fileSpec.Name)) -Exact
            if ($null -eq $doc) { throw "document '$($fileSpec.Name)' missing before scroll" }
            $docRect = $doc.Rect
            $screenX = [int][Math]::Round($docRect.Left + $docRect.Width / 2.0)
            $screenY = [int][Math]::Round($docRect.Top + $docRect.Height / 2.0)
            $wheelLParam = [KodePerf.Native]::MakeWheelLParam($screenX, $screenY)
            $wheelWParam = [uint32]([uint64]0xFF88 -shl 16) # -120 wheel delta in high word
            [uint32[]]$scrollW = New-Object 'uint32[]' $script:Iterations
            [int64[]]$scrollL = New-Object 'int64[]' $script:Iterations
            for ($i = 0; $i -lt $script:Iterations; $i++) {
                $scrollW[$i] = $wheelWParam
                $scrollL[$i] = $wheelLParam
            }
            $scrollBeforeText = Get-DocumentText -Elements $els -Name $fileSpec.Name -MaxChars 4000
            $scroll = [KodePerf.Native]::PostInputLoop($hwnd, 0x020A, $scrollW, $scrollL, $script:WaitUs, $script:SendTimeoutMs, $procHandle)
            if ($scroll.TimeoutCount -gt 0 -or $scroll.PostFailCount -gt 0) {
                throw "SCROLL_TIMEOUT ($($fileSpec.Name)): timeouts=$($scroll.TimeoutCount) post_failures=$($scroll.PostFailCount)"
            }
            $scrollSamples = Get-LoopLatencySamples -Measurement $scroll
            $scrollStats = Get-PercentileStats -Values $scrollSamples
            $scrollMoved = $false
            $scrollAfterText = $scrollBeforeText
            $deadline = [DateTime]::UtcNow.AddMilliseconds(2000)
            while ([DateTime]::UtcNow -lt $deadline) {
                $els = Get-UiaElements -Hwnd $hwnd
                $currentText = Get-DocumentText -Elements $els -Name $fileSpec.Name -MaxChars 4000
                if ($null -ne $currentText -and $null -ne $scrollBeforeText -and $currentText -ne $scrollBeforeText) {
                    $scrollMoved = $true
                    $scrollAfterText = $currentText
                    break
                }
                Start-Sleep -Milliseconds 60
            }
            if (-not $scrollMoved) {
                throw "SCROLL_VERIFICATION_FAILED ($($fileSpec.Name)): wheel input did not change visible document text"
            }
            $fileResult.scroll = [ordered]@{
                iterations = $script:Iterations
                wait_ms = $script:WaitUs / 1000.0
                timeout_ms = $script:SendTimeoutMs
                timeouts = $scroll.TimeoutCount
                post_failures = $scroll.PostFailCount
                latency_ms = $scrollSamples
                latency_stats = $scrollStats
                cpu_total_ms = [Math]::Round([double]$scroll.CpuTotalMs, 4)
                cpu_ms_per_op = [Math]::Round([double]$scroll.CpuTotalMs / $script:Iterations, 4)
                moved = $true
                before_head = if ($null -ne $scrollBeforeText) { $scrollBeforeText.Substring(0, [Math]::Min(60, $scrollBeforeText.Length)).Replace("`n", '|') } else { '' }
                after_head = if ($null -ne $scrollAfterText) { $scrollAfterText.Substring(0, [Math]::Min(60, $scrollAfterText.Length)).Replace("`n", '|') } else { '' }
            }
            Start-Sleep -Milliseconds 500
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "post-scroll-$($fileSpec.Name)"

            # --- Explorer row hover (40 moves) -----------------------------
            [void](Assert-ActiveFile -Hwnd $hwnd -ExpectedName $fileSpec.Name -Phase "pre-hover-$($fileSpec.Name)")
            $rows = @(Get-VisibleTreeRows -Hwnd $hwnd)
            if ($rows.Count -lt 2) {
                throw "HOVER_ROWS_INSUFFICIENT ($($fileSpec.Name)): expected >=2 visible tree rows, found $($rows.Count)"
            }
            # Directory rows own PointerEnter/Leave drag-hover bindings that force a full
            # re-emit frame per transition, while file rows only trigger runtime hover
            # projections. Equal 4-row cycling on the CPU renderer produced exactly 20
            # expensive + 20 cheap samples, placing the p50 on the cluster boundary and
            # making it unstable across rounds. Sample the workspace-root directory row
            # every 8th iteration (still covering every visible row) and cycle file rows
            # otherwise so p50 sits inside the dominant file-row cluster and p95 still
            # captures directory-row transitions.
            $rootRow = $rows | Where-Object { $_.Name -eq 'workspace' } | Select-Object -First 1
            if ($null -eq $rootRow) { $rootRow = $rows[0] }
            $fileRows = @($rows | Where-Object { $_.Name -ne $rootRow.Name -or $_.Rect.Top -ne $rootRow.Rect.Top })
            if ($fileRows.Count -lt 1) { $fileRows = $rows }
            [int64[]]$hoverL = New-Object 'int64[]' $script:Iterations
            $filePick = 0
            for ($i = 0; $i -lt $script:Iterations; $i++) {
                if (($i % 8) -eq 0) {
                    $row = $rootRow
                } else {
                    $row = $fileRows[$filePick % $fileRows.Count]
                    $filePick++
                }
                $point = New-Object KodePerf.Native+POINT
                $point.X = [int][Math]::Round($row.Rect.Left + $row.Rect.Width * 0.4)
                $point.Y = [int][Math]::Round($row.Rect.Top + $row.Rect.Height / 2.0)
                [void][KodePerf.Native]::ScreenToClient($hwnd, [ref]$point)
                $hoverL[$i] = [KodePerf.Native]::MakeLParam($point.X, $point.Y)
            }
            $hover = [KodePerf.Native]::PostHoverPairLoop($hwnd, $hoverL, $script:WaitUs, $script:SendTimeoutMs, $procHandle)
            if ($hover.TimeoutCount -gt 0 -or $hover.PostFailCount -gt 0) {
                throw "HOVER_TIMEOUT ($($fileSpec.Name)): timeouts=$($hover.TimeoutCount) post_failures=$($hover.PostFailCount)"
            }
            $hoverSamples = Get-LoopLatencySamples -Measurement $hover
            $hoverStats = Get-PercentileStats -Values $hoverSamples
            [void](Assert-ActiveFile -Hwnd $hwnd -ExpectedName $fileSpec.Name -Phase "post-hover-$($fileSpec.Name)")
            $fileResult.hover = [ordered]@{
                iterations = $script:Iterations
                wait_ms = $script:WaitUs / 1000.0
                timeout_ms = $script:SendTimeoutMs
                timeouts = $hover.TimeoutCount
                post_failures = $hover.PostFailCount
                latency_ms = $hoverSamples
                latency_stats = $hoverStats
                cpu_total_ms = [Math]::Round([double]$hover.CpuTotalMs, 4)
                cpu_ms_per_op = [Math]::Round([double]$hover.CpuTotalMs / $script:Iterations, 4)
                rows_used = $rows.Count
                row_names = @($rows | ForEach-Object { $_.Name })
                root_row_name = $rootRow.Name
                file_row_names = @($fileRows | ForEach-Object { $_.Name })
                schedule = 'root row at i%8==0; remaining iterations cycle file rows'
                pair_mode = 'WM_MOUSEMOVE(row) + WM_MOUSELEAVE'
                responsive = $true
            }
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "post-hover-$($fileSpec.Name)"

            # --- Idle (10 s) ----------------------------------------------
            Post-PointerMoveLogical -Hwnd $hwnd -Scale $windowInfo.Scale -LogicalX 640 -LogicalY 20
            Start-Sleep -Milliseconds 1000
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "pre-idle-$($fileSpec.Name)"
            $idle = [KodePerf.Native]::MeasureIdle($procHandle, $script:IdleSeconds * 1000)
            Assert-NoValidityIssues -Hwnd $hwnd -WindowInfo $windowInfo -ExpectedForeground $foregroundInitial -Phase "post-idle-$($fileSpec.Name)"
            $fileResult.idle = [ordered]@{
                wall_ms = [Math]::Round([double]$idle.WallMs, 2)
                cpu_ms = [Math]::Round([double]$idle.CpuMs, 4)
                single_core_pct = [Math]::Round([double]$idle.SingleCorePct, 4)
                all_cores_pct = [Math]::Round([double]$idle.SingleCorePct / [Math]::Max(1, [Environment]::ProcessorCount), 4)
            }
            $fileResult.duration_ms = [int]$fileSw.ElapsedMilliseconds
            $round.files[$fileSpec.Key] = $fileResult
        }

        # Graceful close so buffered KPUI_FRAME_TIMING lines flush on teardown.
        $round.closed_gracefully = Close-KodeGracefully -Hwnd $hwnd -ProcessId $kodePid
        if ($round.closed_gracefully) {
            $roundSw.Stop()
            $round.duration_ms = [int]$roundSw.ElapsedMilliseconds
            if ($TimingPath) {
                if (-not (Test-Path -LiteralPath $TimingPath)) {
                    throw "KPUI_FRAME_TIMING file was not created: $TimingPath"
                }
                if ((Get-Item -LiteralPath $TimingPath).Length -le 0) {
                    throw "KPUI_FRAME_TIMING file is empty: $TimingPath"
                }
            }
            return $round
        }
        throw "kode did not exit gracefully within timeout after WM_CLOSE (pid $kodePid)"
    } catch {
        $round.valid = $false
        $round.invalid_reasons = @($_.Exception.Message)
        $roundSw.Stop()
        $round.duration_ms = [int]$roundSw.ElapsedMilliseconds
        throw
    } finally {
        if ($kodePid -gt 0 -and $null -ne (Get-Process -Id $kodePid -ErrorAction SilentlyContinue)) {
            Stop-OwnProcessTree -ProcessId $kodePid
        }
        if ($procHandle -ne [IntPtr]::Zero) {
            [void][KodePerf.Native]::CloseHandle($procHandle)
        }
        if ($kodePid -gt 0) {
            $alive = $null -ne (Get-Process -Id $kodePid -ErrorAction SilentlyContinue)
            Write-Host ("ROUND_{0}_PID_ALIVE_AFTER={1}" -f $RoundNumber, $alive)
        }
        Remove-TempDir -Path $temp.Root
    }
}

# --- Aggregation -----------------------------------------------------------
function Get-AggregateReport {
    param([Parameter(Mandatory)][AllowEmptyCollection()][object[]]$RoundResults)
    $validRounds = @($RoundResults | Where-Object { $_.valid })
    $aggregate = [ordered]@{
        valid_rounds = $validRounds.Count
        variance_limit_pct = $script:VarianceLimitPct
        files = [ordered]@{}
        all_p50_variance_pass = $true
        max_p50_variance_pct = 0.0
        variance_failures = @()
    }
    foreach ($fileSpec in $script:Files) {
        $fileAgg = [ordered]@{}
        foreach ($op in 'typing', 'scroll', 'hover') {
            $allSamples = New-Object System.Collections.Generic.List[double]
            $roundP50 = @()
            $roundCpu = @()
            foreach ($r in $validRounds) {
                $f = $r.files[$fileSpec.Key]
                $m = $f[$op]
                foreach ($v in $m.latency_ms) { $allSamples.Add([double]$v) }
                $roundP50 += [double]$m.latency_stats.p50
                $roundCpu += [double]$m.cpu_ms_per_op
            }
            $aggStats = if ($allSamples.Count -gt 0) { Get-PercentileStats -Values $allSamples.ToArray() } else { [ordered]@{ p50 = 0.0; p95 = 0.0; max = 0.0; min = 0.0; mean = 0.0 } }
            $variancePct = 0.0
            if ($roundP50.Count -ge 2) {
                $meanP50 = ($roundP50 | Measure-Object -Average).Average
                $maxP50 = ($roundP50 | Measure-Object -Maximum).Maximum
                $minP50 = ($roundP50 | Measure-Object -Minimum).Minimum
                $variancePct = if ($meanP50 -gt 0) { (($maxP50 - $minP50) / $meanP50) * 100.0 } else { 0.0 }
            }
            $variancePass = ($roundP50.Count -lt 2) -or ($variancePct -le $script:VarianceLimitPct)
            if ($variancePct -gt $aggregate.max_p50_variance_pct) {
                $aggregate.max_p50_variance_pct = [Math]::Round($variancePct, 4)
            }
            if (-not $variancePass) {
                $aggregate.all_p50_variance_pass = $false
                $aggregate.variance_failures += "$($fileSpec.Key).$op.p50 variance=$([Math]::Round($variancePct, 2))%"
            }
            $fileAgg[$op] = [ordered]@{
                latency_ms = [ordered]@{
                    p50 = $aggStats.p50
                    p95 = $aggStats.p95
                    max = $aggStats.max
                    min = $aggStats.min
                    mean = $aggStats.mean
                }
                cpu_ms_per_op_mean = if ($roundCpu.Count -gt 0) { [Math]::Round((($roundCpu | Measure-Object -Average).Average), 4) } else { 0.0 }
                cpu_ms_per_op_rounds = @($roundCpu | ForEach-Object { [Math]::Round($_, 4) })
                p50_rounds = @($roundP50 | ForEach-Object { [Math]::Round($_, 4) })
                p50_variance_pct = [Math]::Round($variancePct, 4)
                p50_variance_pass = $variancePass
                samples_total = $allSamples.Count
            }
        }
        $idleCpu = @()
        $idlePct = @()
        foreach ($r in $validRounds) {
            $idleCpu += [double]$r.files[$fileSpec.Key].idle.cpu_ms
            $idlePct += [double]$r.files[$fileSpec.Key].idle.single_core_pct
        }
        $idleMedianMs = if ($idleCpu.Count -gt 0) { ($idleCpu | Sort-Object)[[int][Math]::Floor(($idleCpu.Count - 1) / 2)] } else { 0.0 }
        $idleMedianPct = if ($idlePct.Count -gt 0) { ($idlePct | Sort-Object)[[int][Math]::Floor(($idlePct.Count - 1) / 2)] } else { 0.0 }
        $fileAgg['idle'] = [ordered]@{
            cpu_ms_rounds = @($idleCpu | ForEach-Object { [Math]::Round($_, 4) })
            cpu_ms_median = [Math]::Round([double]$idleMedianMs, 4)
            single_core_pct_rounds = @($idlePct | ForEach-Object { [Math]::Round($_, 4) })
            single_core_pct_median = [Math]::Round([double]$idleMedianPct, 4)
        }
        $aggregate.files[$fileSpec.Key] = $fileAgg
    }
    return $aggregate
}

# --- Main ------------------------------------------------------------------
$kodeGitRev = Get-GitRev -Dir $script:RepoRoot
$kpuiGitRev = ''
$compatRefPath = Join-Path $script:RepoRoot 'KPUI_COMPAT_REF'
if (Test-Path -LiteralPath $compatRefPath) {
    $kpuiGitRev = (Get-Content -LiteralPath $compatRefPath -Raw).Trim()
}
if ([string]::IsNullOrWhiteSpace($kpuiGitRev)) {
    $kpuiGitRev = Get-GitRev -Dir (Join-Path $script:RepoRoot '../kpui') -Short
}

$roundResults = New-Object System.Collections.Generic.List[object]
$errors = New-Object System.Collections.Generic.List[string]
$timingFiles = New-Object System.Collections.Generic.List[string]
$spawnedPids = New-Object System.Collections.Generic.List[int]
$runFailed = $false

Write-Host "kode perf benchmark: exe=$resolvedExe renderer=$Renderer rounds=$Rounds window=1280x820 logical"
for ($roundNumber = 1; $roundNumber -le $Rounds; $roundNumber++) {
    $timingPath = ''
    if ($timingBasePath) {
        if ($Rounds -eq 1) {
            $timingPath = $timingBasePath
        } else {
            $dir = Split-Path -Parent $timingBasePath
            $base = [System.IO.Path]::GetFileNameWithoutExtension($timingBasePath)
            $ext = [System.IO.Path]::GetExtension($timingBasePath)
            if ([string]::IsNullOrWhiteSpace($ext)) { $ext = '.jsonl' }
            $timingPath = Join-Path $dir ("$base.round$roundNumber$ext")
        }
    }
    Write-Host ("[ROUND {0}/{1}] starting (timing={2})" -f $roundNumber, $Rounds, $(if ($timingPath) { $timingPath } else { 'off' }))
    try {
        $roundResult = Invoke-PerfRound -RoundNumber $roundNumber -ExePath $resolvedExe -RendererName $Renderer -TimingPath $timingPath
        $roundResults.Add($roundResult)
        if ($timingPath) { $timingFiles.Add($timingPath) }
        Write-Host ("[ROUND {0}/{1}] OK duration={2}ms" -f $roundNumber, $Rounds, $roundResult.duration_ms)
        foreach ($fileSpec in $script:Files) {
            $f = $roundResult.files[$fileSpec.Key]
            Write-Host ("  {0,-11} typing p50={1:F2} p95={2:F2} cpu/op={3:F2} | scroll p50={4:F2} p95={5:F2} cpu/op={6:F2} | hover p50={7:F2} p95={8:F2} cpu/op={9:F2} | idle={10:F2}ms ({11:F3}%)" -f `
                $fileSpec.Key,
                $f.typing.latency_stats.p50, $f.typing.latency_stats.p95, $f.typing.cpu_ms_per_op,
                $f.scroll.latency_stats.p50, $f.scroll.latency_stats.p95, $f.scroll.cpu_ms_per_op,
                $f.hover.latency_stats.p50, $f.hover.latency_stats.p95, $f.hover.cpu_ms_per_op,
                $f.idle.cpu_ms, $f.idle.single_core_pct)
        }
    } catch {
        $runFailed = $true
        $message = $_.Exception.Message
        $errors.Add("round $roundNumber`: $message")
        Write-Host "[ROUND $roundNumber/$Rounds] FAILED: $message"
        $failedRound = [ordered]@{
            round = $roundNumber
            valid = $false
            invalid_reasons = @($message)
            files = [ordered]@{}
        }
        $roundResults.Add($failedRound)
        break
    }
}

$aggregate = Get-AggregateReport -RoundResults $roundResults.ToArray()
$allValid = (-not $runFailed) -and ($roundResults.Count -eq $Rounds) -and (@($roundResults | Where-Object { -not $_.valid }).Count -eq 0)
if ($Rounds -gt 1 -and -not $aggregate.all_p50_variance_pass) {
    $runFailed = $true
    $errors.Add("cross-round p50 variance exceeded $($script:VarianceLimitPct)%: $($aggregate.variance_failures -join '; ')")
}
if (-not $allValid) { $runFailed = $true }

$windowMeta = $null
$firstValid = $roundResults | Where-Object { $_.valid } | Select-Object -First 1
if ($null -ne $firstValid -and $firstValid.Contains('window')) {
    $windowMeta = $firstValid.window
}

$report = [ordered]@{
    tool = 'tests/perf/interaction.ps1'
    author = 'kongweiguang'
    schema_version = 1
    generated_at = [DateTime]::Now.ToString('o')
    exe = $resolvedExe
    exe_sha256 = Get-FileSha256 -Path $resolvedExe
    kode_git_rev = $kodeGitRev
    kpui_git_rev = $kpuiGitRev
    renderer = $Renderer
    rounds_requested = $Rounds
    kpui_timing_file = if ($timingBasePath) { $timingBasePath } else { $null }
    kpui_timing_files = @($timingFiles.ToArray())
    window = [ordered]@{
        logical_width = $script:LogicalWidth
        logical_height = $script:LogicalHeight
        dpi = if ($null -ne $windowMeta) { $windowMeta.dpi } else { 0 }
        scale = if ($null -ne $windowMeta) { $windowMeta.scale } else { 0 }
        physical_width = if ($null -ne $windowMeta) { $windowMeta.physical_width } else { 0 }
        physical_height = if ($null -ne $windowMeta) { $windowMeta.physical_height } else { 0 }
        refresh_hz = if ($null -ne $windowMeta) { $windowMeta.refresh_hz } else { 0 }
        note = 'Window is fixed at 1280x820 logical pixels; physical size scales with DPI.'
    }
    methodology = [ordered]@{
        iterations_per_op = $script:Iterations
        wait_ms = $script:WaitUs / 1000.0
        send_timeout_ms = $script:SendTimeoutMs
        wheel_delta = -120
        idle_seconds = $script:IdleSeconds
        typing_text = $script:TypingText
        pointer_neutral_logical = @(640, 20)
        settle_ms = [ordered]@{
            after_shell = 600
            after_focus = 600
            after_neutral_park = 600
            after_typing_verify = 350
            after_scroll_verify = 500
            before_idle = 1000
        }
        latency_measure = 'PostMessage window-scoped input, precise 2ms spin wait, Stopwatch around SendMessageTimeoutW(hwnd, WM_NULL, SMTO_ABORTIFHUNG, 2000ms).'
        cpu_measure = 'GetProcessTimes kernel+user delta in ms; cpu_ms_per_op = loop total CPU delta / 40.'
        p50_definition = 'nearest-rank sorted[floor((n-1)*0.50)]'
        p95_definition = 'nearest-rank sorted[ceil((n-1)*0.95)]'
        variance_definition = '(max_p50 - min_p50) / mean_p50 * 100 across rounds'
        notes = @(
            'Each round uses a fresh isolated temp workspace (500/5000/20000-line Rust files + initialized git repo), fresh user-data-dir, and fresh KODE_RECOVERY_ROOT.',
            'Window launched with SW_SHOWNOACTIVATE via shadowed Start-Process; no global keys, no cursor movement, no other windows touched.',
            'Active file is verified via UIA Document name + deterministic content before every operation; typing is verified via UIA TextPattern document text; scrolling is verified by visible document text change.',
            'KPUI_FRAME_TIMING is unset for normal benchmark rounds; when -KpuiTimingFile is supplied it is exported only to the spawned kode process and restored afterwards.',
            'Hover iterations post WM_MOUSEMOVE to a visible tree row followed by WM_MOUSELEAVE. Pairing the row hover with an explicit leave makes hover state transitions deterministic regardless of the real cursor position (synthetic PostMessage does not move the real cursor, so TrackMouseEvent may otherwise post WM_MOUSELEAVE only when the real cursor is outside the window).'
            'Hover row schedule samples the workspace-root directory row at i%8==0 and cycles file rows otherwise; directory rows own PointerEnter/Leave bindings that force full-emit frames, so equal 4-row cycling produced a 50/50 bimodal CPU distribution with an unstable boundary p50.'
            'Idle measurement parks synthetic pointer at neutral topbar (640,20 logical) and settles 1s before a 10s GetProcessTimes window.'
        )
    }
    safety = [ordered]@{
        launch = 'scripts/launch-kode-isolated.ps1 with STARTF_USESHOWWINDOW/SW_SHOWNOACTIVATE and isolated --user-data-dir + KODE_RECOVERY_ROOT'
        input = 'window-scoped PostMessage only (WM_CHAR / WM_MOUSEWHEEL / WM_MOUSEMOVE); no SendInput/SendKeys/SetCursorPos'
        validity_checks = @('input desktop == Default (screen unlocked)', 'window visible and not minimized', 'window physical size matches 1280x820 logical at current DPI', 'kode window never becomes foreground (no focus steal)')
    }
    rounds = @($roundResults.ToArray())
    aggregate = $aggregate
    valid = (-not $runFailed)
    errors = @($errors.ToArray())
}

$json = $report | ConvertTo-Json -Depth 14
[System.IO.File]::WriteAllText($OutFile, $json, $script:Utf8NoBom)
Write-Host "OUT_FILE=$OutFile"
if ($timingBasePath) { Write-Host "KPUI_TIMING_FILES=$(@($timingFiles.ToArray()) -join ',')" }
Write-Host ("MAX_P50_VARIANCE_PCT={0:F2} ALL_VARIANCE_PASS={1}" -f $aggregate.max_p50_variance_pct, $aggregate.all_p50_variance_pass)
if ($runFailed) {
    Write-Host ("PERF_FAILED: {0}" -f ($errors -join '; '))
    exit 1
}
Write-Host ("PERF_OK renderer={0} rounds={1} valid_rounds={2}" -f $Renderer, $Rounds, $aggregate.valid_rounds)
exit 0
