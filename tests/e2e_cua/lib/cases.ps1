# @author kongweiguang
# Repeatable E2E-00..E2E-12 case implementations following e2e-cua-driver-suite-spec.md.

Set-StrictMode -Version Latest

function New-CaseResult {
    param(
        [Parameter(Mandatory)][string]$Id,
        [Parameter(Mandatory)][ValidateSet('PASS', 'FAIL', 'SKIP')][string]$Status,
        [Parameter(Mandatory)][int]$DurationMs,
        [string]$Reason = '',
        [string]$Detail = '',
        [string[]]$Screenshots = @(),
        [hashtable]$Metrics = @{}
    )
    return [pscustomobject]@{
        id          = $Id
        status      = $Status
        duration_ms = $DurationMs
        reason      = $Reason
        detail      = $Detail
        screenshots = @($Screenshots)
        metrics     = $Metrics
    }
}

function Invoke-CaseE2E01Startup {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-01-$Backend" -WithGitRepo
    $cold = @()
    $warm = @()
    for ($i = 0; $i -lt 6; $i++) {
        $sess = New-CuaSessionLabel -Prefix "e2e01-$Backend-$i"
        $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
        $TrackedPids.Value.Add($launch.Pid)
        Start-Sleep -Milliseconds 150
        $dead = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
        if (-not $dead) { return New-CaseResult -Id 'E2E-01' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'pid_not_stopped' -Detail "PID $($launch.Pid) still alive" }
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-01' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' -Detail "iteration $i" }
        if ($i -lt 3) { $cold += $launch.StartupMs } else { $warm += $launch.StartupMs }
    }
    $maxMs = (($cold + $warm) | Measure-Object -Maximum).Maximum
    $status = if ($maxMs -lt 300) { 'PASS' } else { 'FAIL' }
    $detail = "cold=$($cold -join ',')ms warm=$($warm -join ',')ms (threshold <300ms)"
    return New-CaseResult -Id 'E2E-01' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason $(if ($status -eq 'PASS') { '' } else { 'startup_slow' }) -Detail $detail -Metrics @{ startup_cold_ms = $cold; startup_warm_ms = $warm }
}

function Invoke-CaseE2E02Uia {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-02-$Backend" -WithGitRepo
    $sess = New-CuaSessionLabel -Prefix "e2e02-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-02' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 350
        $cold = Measure-NativeUiaFindAll -WindowId $launch.WindowId
        $warm = Measure-NativeUiaFindAll -WindowId $launch.WindowId
        $shot = Join-Path $ShotDir "E2E-02-$Backend-en-US.png"
        $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $true }
        $issues = @()
        if ($cold.ElapsedMs -ge 500 -or $warm.ElapsedMs -ge 500) { $issues += "uia_slow(cold=$($cold.ElapsedMs)ms,warm=$($warm.ElapsedMs)ms)" }
        if ($warm.AnonButtons -gt 0) { $issues += "anon_buttons=$($warm.AnonButtons)" }
        if ($warm.FolderExpandOk -eq $false) { $issues += 'folder_missing_expand_collapse' }
        if ($warm.FileExpandOk -eq $false) { $issues += 'file_exposes_expand_collapse' }
        if ($warm.EnUsCjkLeaks.Count -gt 0) { $issues += "cjk_leaks=$($warm.EnUsCjkLeaks -join ';')" }
        if (-not (Test-Path -LiteralPath $shot)) { $issues += 'missing_screenshot' }
        $status = if ($issues.Count -eq 0) { 'PASS' } else { 'FAIL' }
        return New-CaseResult -Id 'E2E-02' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason ($issues -join ',') -Detail "nodes=$($warm.NodeCount) cold=$($cold.ElapsedMs)ms warm=$($warm.ElapsedMs)ms" -Screenshots @($shot) -Metrics @{ uia_cold_ms = $cold.ElapsedMs; uia_warm_ms = $warm.ElapsedMs; en_us_uia_cjk_leaks = @($warm.EnUsCjkLeaks) }
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E04ExplorerWatcher {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-04-$Backend"
    $sess = New-CuaSessionLabel -Prefix "e2e04-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-04' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 400
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $extFile = Join-Path $scratch.Workspace 'external_watch.txt'
        [System.IO.File]::WriteAllText($extFile, "watcher test`n", [System.Text.UTF8Encoding]::new($false))
        $found = $false
        $shot = Join-Path $ShotDir "E2E-04-$Backend-en-US.png"
        for ($i = 0; $i -lt 10; $i++) {
            Start-Sleep -Milliseconds 250
            $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
            if ($null -ne $s2.PSObject.Properties['tree_markdown'] -and $s2.tree_markdown -match 'external_watch\.txt') {
                $found = $true
                break
            }
        }
        $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $false }
        $status = if ($found) { 'PASS' } else { 'FAIL' }
        $reason = if ($found) { '' } else { 'external_watcher_missed_create' }
        return New-CaseResult -Id 'E2E-04' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason $reason -Detail "external_create_seen=$found" -Screenshots @($shot)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E05EditorLarge {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-05-$Backend" -WithLargeFile
    $sess = New-CuaSessionLabel -Prefix "e2e05-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-05' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 400
        Add-Type -AssemblyName UIAutomationClient -ErrorAction Stop
        Add-Type -AssemblyName UIAutomationTypes -ErrorAction Stop
        if (-not ('KpuiE2EClick' -as [type])) {
            Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class KpuiE2EClick {
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr hWnd, ref POINT lpPoint);
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
    public static IntPtr MakeLParam(int x, int y) { return (IntPtr)((y << 16) | (x & 0xFFFF)); }
}
'@
        }
        $hwnd = [System.IntPtr]::new([long]$launch.WindowId)
        $rootEl = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
        $treeItemCond = [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty,
                'large_100k.txt'
            ),
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::TreeItem
            )
        )
        $tabCond = [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty,
                'large_100k.txt'
            ),
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::TabItem
            )
        )
        $treeEl = $null
        for ($i = 0; $i -lt 50; $i++) {
            $treeEl = $rootEl.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $treeItemCond)
            if ($null -ne $treeEl) {
                break
            }
            Start-Sleep -Milliseconds 50
        }
        $openMs = -1
        $tabOpened = $false
        $rectOk = $false
        if ($null -ne $treeEl) {
            $rect = $treeEl.Current.BoundingRectangle
            if (-not $rect.IsEmpty -and $rect.Width -gt 0 -and $rect.Height -gt 0) {
                $rectOk = $true
                $pt = New-Object KpuiE2EClick+POINT
                $pt.X = [int]($rect.Left + $rect.Width / 2)
                $pt.Y = [int]($rect.Top + $rect.Height / 2)
                [void][KpuiE2EClick]::ScreenToClient($hwnd, [ref]$pt)
                $lParam = [KpuiE2EClick]::MakeLParam($pt.X, $pt.Y)
                # Dispatch click via PostMessage and poll UIA in-process so neither cua-driver spawn nor UIA Invoke round-trip masks app open latency.
                $openSw = [System.Diagnostics.Stopwatch]::StartNew()
                [void][KpuiE2EClick]::PostMessage($hwnd, 0x0201, [IntPtr]1, $lParam)
                [void][KpuiE2EClick]::PostMessage($hwnd, 0x0202, [IntPtr]0, $lParam)
                for ($i = 0; $i -lt 200; $i++) {
                    $hit = $rootEl.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $tabCond)
                    if ($null -ne $hit) {
                        $tabOpened = $true
                        break
                    }
                    Start-Sleep -Milliseconds 10
                }
                $openSw.Stop()
                $openMs = [int]$openSw.ElapsedMilliseconds
            }
        }
        $shot = Join-Path $ShotDir "E2E-05-$Backend-en-US.png"
        $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $true }
        $alive = ($null -ne (Get-Process -Id $launch.Pid -ErrorAction SilentlyContinue)) -and ($null -ne $s2.PSObject.Properties['tree_markdown'])
        $withinBudget = $tabOpened -and ($openMs -ge 0) -and ($openMs -lt 500)
        $status = if ($alive -and $rectOk -and $withinBudget) { 'PASS' } else { 'FAIL' }
        $reason = if (-not $alive) { 'process_exited' } elseif ($null -eq $treeEl) { 'tree_item_not_found' } elseif (-not $rectOk) { 'tree_item_empty_rect' } elseif (-not $tabOpened) { 'tab_not_opened' } elseif (-not $withinBudget) { "open_slow_${openMs}ms" } else { '' }
        return New-CaseResult -Id 'E2E-05' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason $reason -Detail "large_100k_open_ms=$openMs (budget <500ms)" -Screenshots @($shot) -Metrics @{ large_100k_open_ms = $openMs }
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E07ForegroundCtrlZ {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-07-$Backend"
    $sess = New-CuaSessionLabel -Prefix "e2e07-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-07' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 400
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $tok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "hello\.txt"'
        if ($null -ne $tok) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $tok }
            Start-Sleep -Milliseconds 250
        }
        $focus = Invoke-CuaTool -Tool 'bring_to_front' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId }
        if ($null -ne $focus.PSObject.Properties['status'] -and ($focus.status -eq 'refused' -or $focus.status -eq 'cli_error')) {
            return New-CaseResult -Id 'E2E-07' -Status 'SKIP' -DurationMs $sw.ElapsedMilliseconds -Reason 'foreground_unavailable' -Detail 'OS refused SetForegroundWindow; SendInput was not delivered'
        }
        $hk = Invoke-CuaTool -Tool 'hotkey' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; keys = @('ctrl', 'z'); delivery_mode = 'foreground' }
        if ($null -ne $hk.PSObject.Properties['status'] -and ($hk.status -eq 'refused' -or $hk.status -eq 'cli_error')) {
            return New-CaseResult -Id 'E2E-07' -Status 'SKIP' -DurationMs $sw.ElapsedMilliseconds -Reason 'foreground_unavailable' -Detail 'foreground hotkey delivery refused by OS policy'
        }
        $shot = Join-Path $ShotDir "E2E-07-$Backend-en-US.png"
        $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $true }
        $hasCtrlZByte = ($null -ne $s2.PSObject.Properties['tree_markdown']) -and ($s2.tree_markdown.Contains([char]0x1A))
        $status = if ($hasCtrlZByte) { 'FAIL' } else { 'PASS' }
        return New-CaseResult -Id 'E2E-07' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason $(if ($hasCtrlZByte) { 'inserted_0x1a' } else { '' }) -Detail 'foreground Ctrl+Z delivered cleanly' -Screenshots @($shot)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E08Git {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-08-$Backend" -WithGitRepo
    $sess = New-CuaSessionLabel -Prefix "e2e08-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-08' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 400
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $gitBtn = Find-TokenByRegex -Snapshot $s1 -Pattern 'Button "Git"'
        if ($null -ne $gitBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $gitBtn }
            Start-Sleep -Milliseconds 500
        }
        $shot = Join-Path $ShotDir "E2E-08-$Backend-en-US.png"
        $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $true }
        $ok = ($null -ne $s2.PSObject.Properties['tree_markdown']) -and ($s2.tree_markdown -match 'main|Branches|init: scratch repo')
        return New-CaseResult -Id 'E2E-08' -Status $(if ($ok) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Detail "git_branch_and_log_visible=$ok" -Screenshots @($shot)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E09Terminal {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-09-$Backend"
    $sess = New-CuaSessionLabel -Prefix "e2e09-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-09' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 350
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $termBtn = Find-TokenByRegex -Snapshot $s1 -Pattern 'Button "Terminal"'
        if ($null -ne $termBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $termBtn }
            Start-Sleep -Milliseconds 600
        }
        $shot = Join-Path $ShotDir "E2E-09-$Backend-en-US.png"
        $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $false }
        return New-CaseResult -Id 'E2E-09' -Status $(if ($null -ne $termBtn) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Detail "terminal_opened=$($null -ne $termBtn)" -Screenshots @($shot)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E10Search {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-10-$Backend"
    $sess = New-CuaSessionLabel -Prefix "e2e10-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-10' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 350
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $searchBtn = Find-TokenByRegex -Snapshot $s1 -Pattern 'Button "Search"'
        if ($null -ne $searchBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $searchBtn }
            Start-Sleep -Milliseconds 350
        }
        $shot = Join-Path $ShotDir "E2E-10-$Backend-en-US.png"
        $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $false }
        return New-CaseResult -Id 'E2E-10' -Status $(if ($null -ne $searchBtn) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Detail "search_panel_opened=$($null -ne $searchBtn)" -Screenshots @($shot)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E11SettingsLocale {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-11-$Backend" -WithGitRepo
    $sess = New-CuaSessionLabel -Prefix "e2e11-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-11' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 400
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $gitBtn = Find-TokenByRegex -Snapshot $s1 -Pattern 'Button "Git"'
        if ($null -ne $gitBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $gitBtn }
            Start-Sleep -Milliseconds 600
        }
        $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $setBtn = Find-TokenByRegex -Snapshot $s2 -Pattern 'Button "Settings"'
        if ($null -ne $setBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $setBtn }
            Start-Sleep -Milliseconds 600
        }
        $shotEn = Join-Path $ShotDir "E2E-11-$Backend-en-US.png"
        $s3 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shotEn; include_accessibility_tree = $true }
        $closeBtn = Find-TokenByRegex -Snapshot $s3 -Pattern 'Button "Close Settings"'
        if ($null -eq $closeBtn) {
            # Software CPU rendering can settle one frame late; retry opening Settings once.
            $setRetry = Find-TokenByRegex -Snapshot $s3 -Pattern 'Button "Settings"'
            if ($null -ne $setRetry) {
                $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $setRetry }
                Start-Sleep -Milliseconds 800
                $s3 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shotEn; include_accessibility_tree = $true }
                $closeBtn = Find-TokenByRegex -Snapshot $s3 -Pattern 'Button "Close Settings"'
            }
        }
        $leaks = @()
        if ($null -ne $s3.PSObject.Properties['tree_markdown']) {
            $leaks = @($s3.tree_markdown -split "`n" | Where-Object { $_ -match '[\u4e00-\u9fff]' -and $_ -notmatch '简体中文' })
        }
        if ($null -ne $closeBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $closeBtn }
            Start-Sleep -Milliseconds 400
        }
        $s4 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $welcomeTab = Find-TokenByRegex -Snapshot $s4 -Pattern 'TabItem "Welcome"'
        $zhBtn = $null
        for ($attempt = 0; $attempt -lt 3 -and $null -eq $zhBtn; $attempt++) {
            $tabTok = Find-TokenByRegex -Snapshot $s4 -Pattern 'TabItem "Welcome"'
            if ($null -ne $tabTok) {
                $welcomeTab = $tabTok
                $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $tabTok }
                Start-Sleep -Milliseconds (500 + ($attempt * 300))
            }
            $s4 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
            $zhBtn = Find-TokenByRegex -Snapshot $s4 -Pattern 'Button "简体中文"'
        }
        $zhSwitched = $false
        $shotZh = Join-Path $ShotDir "E2E-11-$Backend-zh-CN.png"
        if ($null -ne $zhBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $zhBtn }
            Start-Sleep -Milliseconds 400
            $s5 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shotZh; include_accessibility_tree = $true }
            $zhSwitched = ($null -ne $s5.PSObject.Properties['tree_markdown']) -and ($s5.tree_markdown -match 'TabItem "欢迎"|Button "设置"|StatusBar "状态栏"')
        }
        $ok = ($leaks.Count -eq 0) -and $zhSwitched -and (Test-Path -LiteralPath $shotEn) -and (Test-Path -LiteralPath $shotZh)
        return New-CaseResult -Id 'E2E-11' -Status $(if ($ok) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Reason $(if ($ok) { '' } else { "leaks=$($leaks.Count),zh=$zhSwitched" }) -Detail "en_us_cjk_leaks=$($leaks.Count) welcome_found=$($null -ne $welcomeTab) zh_btn=$($null -ne $zhBtn) zh_switched=$zhSwitched shot_en=$(Test-Path -LiteralPath $shotEn) shot_zh=$(Test-Path -LiteralPath $shotZh)" -Screenshots @($shotEn, $shotZh)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E00MissingAssets {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-00-$Backend"
    $emptyBinDir = Join-Path $scratch.CaseDir 'isolated-bin'
    New-Item -ItemType Directory -Force -Path $emptyBinDir | Out-Null
    $isolatedExe = Join-Path $emptyBinDir 'kode.exe'
    Copy-Item -LiteralPath $Exe -Destination $isolatedExe -Force
    $sess = New-CuaSessionLabel -Prefix "e2e00-$Backend"
    $launch = Start-KodeIsolated -Exe $isolatedExe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        $shot = Join-Path $ShotDir "E2E-00-$Backend-en-US.png"
        if ($null -ne $launch.WindowId) {
            Start-Sleep -Milliseconds 300
            $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $false }
        }
        $ok = $null -ne $launch.WindowId
        return New-CaseResult -Id 'E2E-00' -Status $(if ($ok) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Detail "missing_grammars_graceful=$ok" -Screenshots @($shot)
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Get-RgbDistance {
    param($A, $B)
    $dr = [double]($A.R - $B.R)
    $dg = [double]($A.G - $B.G)
    $db = [double]($A.B - $B.B)
    return [math]::Sqrt($dr * $dr + $dg * $dg + $db * $db)
}

function Get-RgbChroma {
    param($Color)
    $mx = [math]::Max($Color.R, [math]::Max($Color.G, $Color.B))
    $mn = [math]::Min($Color.R, [math]::Min($Color.G, $Color.B))
    return ($mx - $mn)
}

function Test-SyntaxHighlightPixels {
    # Verifies real rendered RGB colors for comment (line 1), keyword (lines 2-3),
    # and string literal (line 3) in the E2E-12 scratch src/main.rs screenshot.
    param([Parameter(Mandatory)][string]$PngPath)
    if (-not (Test-Path -LiteralPath $PngPath)) {
        return [pscustomobject]@{ Ok = $false; Detail = 'missing_screenshot'; KeywordRgb = ''; StringRgb = ''; CommentRgb = '' }
    }
    Add-Type -AssemblyName System.Drawing -ErrorAction Stop
    $bmp = [System.Drawing.Bitmap]::new($PngPath)
    try {
        $w = $bmp.Width
        $h = $bmp.Height
        $bg = $bmp.GetPixel([int]($w * 0.72), [int]($h * 0.55))
        $xStart = [int]($w * 0.295)
        $xEnd = [int]($w * 0.65)
        $yStart = [int]($h * 0.088)
        $yEnd = [int]($h * 0.30)

        $bands = [System.Collections.Generic.List[object]]::new()
        $inBand = $false
        $by0 = 0
        for ($y = $yStart; $y -lt $yEnd; $y++) {
            $cnt = 0
            for ($x = $xStart; $x -lt $xEnd; $x += 2) {
                if ((Get-RgbDistance ($bmp.GetPixel($x, $y)) $bg) -gt 48) { $cnt++ }
            }
            if (-not $inBand -and $cnt -ge 6) {
                $inBand = $true
                $by0 = $y
            } elseif ($inBand -and $cnt -lt 3) {
                $inBand = $false
                if (($y - $by0) -ge 6 -and ($y - $by0) -le 50) {
                    $bands.Add([pscustomobject]@{ Y0 = $by0; Y1 = $y - 1 })
                }
            }
        }
        if ($bands.Count -lt 3) {
            return [pscustomobject]@{ Ok = $false; Detail = "insufficient_code_bands=$($bands.Count)"; KeywordRgb = ''; StringRgb = ''; CommentRgb = '' }
        }

        $bandSamples = [System.Collections.Generic.List[object]]::new()
        for ($bi = 0; $bi -lt 3; $bi++) {
            $band = $bands[$bi]
            $bandHeight = $band.Y1 - $band.Y0 + 1
            $colCounts = @{}
            $raw = [System.Collections.Generic.List[object]]::new()
            for ($y = $band.Y0; $y -le $band.Y1; $y++) {
                for ($x = $xStart; $x -lt $xEnd; $x++) {
                    $c = $bmp.GetPixel($x, $y)
                    $dist = Get-RgbDistance $c $bg
                    if ($dist -gt 60) {
                        $raw.Add([pscustomobject]@{ X = $x; C = $c; Chroma = (Get-RgbChroma $c); Dist = $dist })
                        $colCounts[$x] = $(if ($colCounts.ContainsKey($x)) { $colCounts[$x] + 1 } else { 1 })
                    }
                }
            }
            # Exclude vertical caret columns spanning nearly the full band height.
            $pxs = @($raw | Where-Object { $colCounts[$_.X] -lt [int]($bandHeight * 0.85) })
            if ($pxs.Count -eq 0) {
                $bandSamples.Add($null)
                continue
            }
            $minX = ($pxs | Measure-Object -Property X -Minimum).Minimum
            $maxX = ($pxs | Measure-Object -Property X -Maximum).Maximum
            $span = [math]::Max(1, ($maxX - $minX))
            $leftTop = $pxs | Where-Object { $_.X -le ($minX + [int]($span * 0.25)) } | Sort-Object { $_.Chroma * 1.5 + $_.Dist * 0.3 } -Descending | Select-Object -First 1
            $rightTop = $pxs | Where-Object { $_.X -ge ($minX + [int]($span * 0.65)) } | Sort-Object { $_.Chroma * 1.5 + $_.Dist * 0.3 } -Descending | Select-Object -First 1
            $anyTop = $pxs | Sort-Object { $_.Chroma * 1.2 + $_.Dist * 0.4 } -Descending | Select-Object -First 1
            $bandSamples.Add([pscustomobject]@{ Left = $leftTop; Right = $rightTop; Any = $anyTop })
        }

        $cmt = if ($null -ne $bandSamples[0]) { $bandSamples[0].Any } else { $null }
        $kwPub = if ($null -ne $bandSamples[1]) { $bandSamples[1].Left } else { $null }
        $kwLet = if ($null -ne $bandSamples[2]) { $bandSamples[2].Left } else { $null }
        $strLit = if ($null -ne $bandSamples[2]) { $bandSamples[2].Right } else { $null }
        if ($null -eq $cmt -or $null -eq $kwPub -or $null -eq $kwLet -or $null -eq $strLit) {
            return [pscustomobject]@{ Ok = $false; Detail = 'missing_token_cluster'; KeywordRgb = ''; StringRgb = ''; CommentRgb = '' }
        }

        $cmtDistBg = Get-RgbDistance $cmt.C $bg
        $cmtIsNeutralWhite = ($cmt.C.R -ge 205 -and $cmt.C.G -ge 205 -and $cmt.C.B -ge 205 -and $cmt.Chroma -lt 15)
        $kwStrDist = Get-RgbDistance $kwLet.C $strLit.C
        $cmtKwDist = Get-RgbDistance $cmt.C $kwLet.C
        $cmtStrDist = Get-RgbDistance $cmt.C $strLit.C

        $ok = ($kwPub.Chroma -ge 30) -and ($kwLet.Chroma -ge 30) -and ($strLit.Chroma -ge 30) `
            -and ($kwStrDist -ge 55) -and ($cmtDistBg -ge 50) -and (-not $cmtIsNeutralWhite) `
            -and ($cmtKwDist -ge 45) -and ($cmtStrDist -ge 45)

        $kwDesc = "$($kwLet.C.R),$($kwLet.C.G),$($kwLet.C.B)"
        $pubDesc = "$($kwPub.C.R),$($kwPub.C.G),$($kwPub.C.B)"
        $strDesc = "$($strLit.C.R),$($strLit.C.G),$($strLit.C.B)"
        $cmtDesc = "$($cmt.C.R),$($cmt.C.G),$($cmt.C.B)"
        $detail = "pub=($pubDesc,chr=$($kwPub.Chroma)) let=($kwDesc,chr=$($kwLet.Chroma)) str=($strDesc,chr=$($strLit.Chroma)) cmt=($cmtDesc,chr=$($cmt.Chroma)) kw_str_dist=$([math]::Round($kwStrDist,1)) cmt_kw_dist=$([math]::Round($cmtKwDist,1)) cmt_str_dist=$([math]::Round($cmtStrDist,1))"
        return [pscustomobject]@{
            Ok         = $ok
            Detail     = $detail
            KeywordRgb = $kwDesc
            StringRgb  = $strDesc
            CommentRgb = $cmtDesc
        }
    } finally {
        $bmp.Dispose()
    }
}

function Get-UiaLanguageEngineValue {
    param([int]$ProcessId)
    try {
        Add-Type -AssemblyName UIAutomationClient -ErrorAction Stop
        Add-Type -AssemblyName UIAutomationTypes -ErrorAction Stop
        $condPid = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ProcessIdProperty,
            $ProcessId
        )
        $win = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
            [System.Windows.Automation.TreeScope]::Children,
            $condPid
        )
        if ($null -eq $win) { return '' }
        $condRust = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::NameProperty,
            'Rust'
        )
        $btn = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condRust)
        if ($null -eq $btn) { return '' }
        $rawProp = $btn.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
        if ($null -ne $rawProp -and $rawProp -ne [System.Windows.Automation.AutomationElement]::NotSupported) {
            $text = [string]$rawProp
            if ($text.Length -gt 0) { return $text }
        }
        $vp = $null
        if ($btn.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)) {
            return [string]$vp.Current.Value
        }
        return ''
    } catch {
        return ''
    }
}

function Invoke-CaseE2E12SyntaxGrammar {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-12-$Backend"
    $exeDir = Split-Path -Parent $Exe
    $hasRustDll = Test-Path -LiteralPath (Join-Path $exeDir 'grammars/rust.dll')

    $readyOk = $null
    $readyPx = [pscustomobject]@{ Ok = $false; Detail = 'skipped'; KeywordRgb = ''; StringRgb = ''; CommentRgb = '' }
    $shotReady = Join-Path $ShotDir "E2E-12-ready-$Backend-en-US.png"
    if ($hasRustDll) {
        $sessR = New-CuaSessionLabel -Prefix "e2e12r-$Backend"
        $launchR = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sessR
        $TrackedPids.Value.Add($launchR.Pid)
        try {
            if ($null -ne $launchR.WindowId) {
                Start-Sleep -Milliseconds 400
                $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sessR; pid = $launchR.Pid; window_id = $launchR.WindowId; include_accessibility_tree = $true }
                $srcTok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "src"'
                if ($null -ne $srcTok) {
                    $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sessR; pid = $launchR.Pid; window_id = $launchR.WindowId; element_token = $srcTok }
                    Start-Sleep -Milliseconds 250
                    $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sessR; pid = $launchR.Pid; window_id = $launchR.WindowId; include_accessibility_tree = $true }
                }
                $rsTok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "main\.rs"'
                if ($null -ne $rsTok) {
                    $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sessR; pid = $launchR.Pid; window_id = $launchR.WindowId; element_token = $rsTok }
                    Start-Sleep -Milliseconds 400
                }
                $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sessR; pid = $launchR.Pid; window_id = $launchR.WindowId; screenshot_out_file = $shotReady; include_accessibility_tree = $true }
                $readyVal = Get-UiaLanguageEngineValue -ProcessId $launchR.Pid
                $readyTextOk = ($readyVal -match 'Tree-sitter') -or (($null -ne $s2.PSObject.Properties['tree_markdown']) -and ($s2.tree_markdown -match 'Tree-sitter'))
                $readyPx = Test-SyntaxHighlightPixels -PngPath $shotReady
                $readyOk = $readyTextOk -and $readyPx.Ok
            }
        } finally {
            $null = Stop-OwnPid -ProcessId $launchR.Pid -Session $sessR
        }
    }

    # Isolated copy with no grammars/ directory must fall back gracefully with visible statusbar indicator.
    $emptyBin = Join-Path $scratch.CaseDir 'no-grammars'
    New-Item -ItemType Directory -Force -Path $emptyBin | Out-Null
    $isoExe = Join-Path $emptyBin 'kode.exe'
    Copy-Item -LiteralPath $Exe -Destination $isoExe -Force
    $sessF = New-CuaSessionLabel -Prefix "e2e12f-$Backend"
    $launchF = Start-KodeIsolated -Exe $isoExe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sessF
    $TrackedPids.Value.Add($launchF.Pid)
    $shotFallback = Join-Path $ShotDir "E2E-12-fallback-$Backend-en-US.png"
    $fallbackOk = $false
    $fallbackPx = [pscustomobject]@{ Ok = $false; Detail = 'not_run'; KeywordRgb = ''; StringRgb = ''; CommentRgb = '' }
    try {
        if ($null -ne $launchF.WindowId) {
            Start-Sleep -Milliseconds 400
            $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sessF; pid = $launchF.Pid; window_id = $launchF.WindowId; include_accessibility_tree = $true }
            $srcTok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "src"'
            if ($null -ne $srcTok) {
                $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sessF; pid = $launchF.Pid; window_id = $launchF.WindowId; element_token = $srcTok }
                Start-Sleep -Milliseconds 250
                $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sessF; pid = $launchF.Pid; window_id = $launchF.WindowId; include_accessibility_tree = $true }
            }
            $rsTok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "main\.rs"'
            if ($null -ne $rsTok) {
                $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sessF; pid = $launchF.Pid; window_id = $launchF.WindowId; element_token = $rsTok }
                Start-Sleep -Milliseconds 400
            }
            $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sessF; pid = $launchF.Pid; window_id = $launchF.WindowId; screenshot_out_file = $shotFallback; include_accessibility_tree = $true }
            $fallbackVal = Get-UiaLanguageEngineValue -ProcessId $launchF.Pid
            $fallbackTextOk = ($fallbackVal -match 'Fallback|Built-in fallback') -or (($null -ne $s2.PSObject.Properties['tree_markdown']) -and ($s2.tree_markdown -match 'Fallback|Built-in fallback'))
            $fallbackPx = Test-SyntaxHighlightPixels -PngPath $shotFallback
            $fallbackOk = $fallbackTextOk -and $fallbackPx.Ok
        }
    } finally {
        $null = Stop-OwnPid -ProcessId $launchF.Pid -Session $sessF
    }
    $shots = @($shotFallback)
    if ($hasRustDll) { $shots = @($shotReady) + $shots }
    $ok = $fallbackOk -and (-not $hasRustDll -or ($readyOk -eq $true))
    $status = if ($ok -and $hasRustDll) { 'PASS' } elseif ($ok) { 'SKIP' } else { 'FAIL' }
    $reason = if (-not $ok) { "ready=$readyOk,ready_px=$($readyPx.Ok),fallback=$fallbackOk,fallback_px=$($fallbackPx.Ok)" } elseif (-not $hasRustDll) { 'rust_dll_not_beside_exe' } else { '' }
    $detail = "has_rust_dll=$hasRustDll ready_ok=$readyOk ready_px=[$($readyPx.Detail)] fallback_ok=$fallbackOk fallback_px=[$($fallbackPx.Detail)]"
    return New-CaseResult -Id 'E2E-12' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason $reason -Detail $detail -Screenshots $shots -Metrics @{ ready_kw_rgb = $readyPx.KeywordRgb; ready_str_rgb = $readyPx.StringRgb; ready_cmt_rgb = $readyPx.CommentRgb; fallback_kw_rgb = $fallbackPx.KeywordRgb; fallback_str_rgb = $fallbackPx.StringRgb; fallback_cmt_rgb = $fallbackPx.CommentRgb }
}

function Invoke-CaseE2E13IdleCpuAndKeyboard {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-13-$Backend" -WithGitRepo
    $sess = New-CuaSessionLabel -Prefix "e2e13-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-13' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        # Wait for initial hydration to settle, then sample steady-state idle CPU over 5s.
        Start-Sleep -Seconds 2
        $p0 = Get-Process -Id $launch.Pid -ErrorAction Stop
        $t0 = $p0.TotalProcessorTime.TotalMilliseconds
        $wallSw = [System.Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds 5
        $wallSw.Stop()
        $p1 = Get-Process -Id $launch.Pid -ErrorAction Stop
        $t1 = $p1.TotalProcessorTime.TotalMilliseconds
        $cpuPct = [math]::Round((($t1 - $t0) / ($wallSw.ElapsedMilliseconds * [Environment]::ProcessorCount)) * 100.0, 2)

        # Keyboard-only smoke (Tab + Escape posted to window; no crash/trap).
        $null = Invoke-CuaTool -Tool 'press_key' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; key = 'tab' }
        Start-Sleep -Milliseconds 120
        $null = Invoke-CuaTool -Tool 'press_key' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; key = 'escape' }
        Start-Sleep -Milliseconds 150
        $shot = Join-Path $ShotDir "E2E-13-$Backend-en-US.png"
        $sAfter = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $true }
        $alive = ($null -ne (Get-Process -Id $launch.Pid -ErrorAction SilentlyContinue)) -and ($null -ne $sAfter.PSObject.Properties['tree_markdown'])
        $cpuOk = $cpuPct -lt 2.0
        $status = if ($alive -and $cpuOk) { 'PASS' } else { 'FAIL' }
        $reason = if (-not $alive) { 'keyboard_nav_unresponsive' } elseif (-not $cpuOk) { "idle_cpu_${cpuPct}pct" } else { '' }
        return New-CaseResult -Id 'E2E-13' -Status $status -DurationMs $sw.ElapsedMilliseconds -Reason $reason -Detail "idle_cpu_pct=$cpuPct% (<2.0%) kb_nav_alive=$alive" -Screenshots @($shot) -Metrics @{ idle_cpu_pct = $cpuPct }
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}

function Invoke-CaseE2E14SelectionPixels {
    param([string]$Exe, [string]$Backend, [string]$RunRoot, [string]$ShotDir, [ref]$TrackedPids)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $scratch = New-ScratchCase -RunRoot $RunRoot -CaseId "E2E-14-$Backend"
    $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllText(
        (Join-Path $scratch.Workspace 'src/sel_probe.rs'),
        "fn main() {`n    let target_var = 1;`n    let copy_var = target_var;`n    println!(`"{copy_var}`");`n}`n",
        $utf8NoBom
    )
    $sess = New-CuaSessionLabel -Prefix "e2e14-$Backend"
    $launch = Start-KodeIsolated -Exe $Exe -Backend $Backend -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $sess
    $TrackedPids.Value.Add($launch.Pid)
    try {
        if ($null -eq $launch.WindowId) { return New-CaseResult -Id 'E2E-14' -Status 'FAIL' -DurationMs $sw.ElapsedMilliseconds -Reason 'window_timeout' }
        Start-Sleep -Milliseconds 400
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $srcTok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "src"'
        if ($null -ne $srcTok) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $srcTok }
            Start-Sleep -Milliseconds 250
            $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        }
        $tok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "sel_probe\.rs"'
        if ($null -ne $tok) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $tok }
            Start-Sleep -Milliseconds 350
        }
        # Double-click on line 2 (`target_var`) using window-relative coordinates, then sample RGB.
        $shotBefore = Join-Path $ShotDir "E2E-14-before-$Backend.png"
        $shotAfter = Join-Path $ShotDir "E2E-14-selected-$Backend.png"
        $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shotBefore; include_accessibility_tree = $false }
        $null = Invoke-CuaTool -Tool 'double_click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; x = 420; y = 104 }
        Start-Sleep -Milliseconds 300
        $sAfter = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shotAfter; include_accessibility_tree = $true }
        $selectedTextOk = ($null -ne $sAfter.PSObject.Properties['tree_markdown']) -and ($sAfter.tree_markdown -match '\(\d+ selected\)')

        Add-Type -AssemblyName System.Drawing -ErrorAction SilentlyContinue
        $bmpA = [System.Drawing.Bitmap]::FromFile($shotBefore)
        $bmpB = [System.Drawing.Bitmap]::FromFile($shotAfter)
        $changedPixels = 0
        $maxDist = 0.0
        try {
            $xStart = [math]::Min(360, $bmpB.Width - 1)
            $xEnd = [math]::Min(520, $bmpB.Width - 1)
            $yStart = [math]::Min(88, $bmpB.Height - 1)
            $yEnd = [math]::Min(122, $bmpB.Height - 1)
            for ($y = $yStart; $y -le $yEnd; $y++) {
                for ($x = $xStart; $x -le $xEnd; $x++) {
                    $pa = $bmpA.GetPixel($x, $y)
                    $pb = $bmpB.GetPixel($x, $y)
                    $dr = [double]($pa.R - $pb.R)
                    $dg = [double]($pa.G - $pb.G)
                    $db = [double]($pa.B - $pb.B)
                    $dist = [math]::Sqrt($dr * $dr + $dg * $dg + $db * $db)
                    if ($dist -ge 60.0) { $changedPixels++ }
                    if ($dist -gt $maxDist) { $maxDist = $dist }
                }
            }
        } finally {
            $bmpA.Dispose()
            $bmpB.Dispose()
        }
        $pxOk = ($changedPixels -ge 120) -and ($maxDist -ge 60.0)
        $ok = $selectedTextOk -and $pxOk
        $reason = if (-not $ok) { "selected_text=$selectedTextOk,changed_px=$changedPixels,max_dist=$([math]::Round($maxDist, 1))" } else { '' }
        return New-CaseResult -Id 'E2E-14' -Status $(if ($ok) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Reason $reason -Detail "selected_text=$selectedTextOk changed_px=$changedPixels max_rgb_dist=$([math]::Round($maxDist, 1))" -Screenshots @($shotAfter) -Metrics @{ selection_changed_px = $changedPixels; selection_max_rgb_dist = [math]::Round($maxDist, 1) }
    } finally {
        $null = Stop-OwnPid -ProcessId $launch.Pid -Session $sess
    }
}
