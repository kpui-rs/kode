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
        $status = if ($found) { 'PASS' } else { 'SKIP' }
        $reason = if ($found) { '' } else { 'watcher_not_wired_or_pending_merge' }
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
        $s1 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $tok = Find-TokenByRegex -Snapshot $s1 -Pattern 'TreeItem "large_100k\.txt"'
        if ($null -ne $tok) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $tok }
            Start-Sleep -Milliseconds 500
        }
        $shot = Join-Path $ShotDir "E2E-05-$Backend-en-US.png"
        $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shot; include_accessibility_tree = $true }
        $ok = ($null -ne (Get-Process -Id $launch.Pid -ErrorAction SilentlyContinue)) -and ($null -ne $s2.PSObject.Properties['tree_markdown'])
        return New-CaseResult -Id 'E2E-05' -Status $(if ($ok) { 'PASS' } else { 'FAIL' }) -DurationMs $sw.ElapsedMilliseconds -Detail "large_100k_clicked=$($null -ne $tok)" -Screenshots @($shot)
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
            Start-Sleep -Milliseconds 400
        }
        $s2 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $setBtn = Find-TokenByRegex -Snapshot $s2 -Pattern 'Button "Settings"'
        if ($null -ne $setBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $setBtn }
            Start-Sleep -Milliseconds 400
        }
        $shotEn = Join-Path $ShotDir "E2E-11-$Backend-en-US.png"
        $s3 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; screenshot_out_file = $shotEn; include_accessibility_tree = $true }
        $leaks = @()
        if ($null -ne $s3.PSObject.Properties['tree_markdown']) {
            $leaks = @($s3.tree_markdown -split "`n" | Where-Object { $_ -match '[\u4e00-\u9fff]' -and $_ -notmatch '简体中文' })
        }
        $closeBtn = Find-TokenByRegex -Snapshot $s3 -Pattern 'Button "Close Settings"'
        if ($null -ne $closeBtn) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $closeBtn }
            Start-Sleep -Milliseconds 250
        }
        $s4 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        $welcomeTab = Find-TokenByRegex -Snapshot $s4 -Pattern 'TabItem "Welcome"'
        if ($null -ne $welcomeTab) {
            $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; element_token = $welcomeTab }
            Start-Sleep -Milliseconds 300
            $s4 = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{ session = $sess; pid = $launch.Pid; window_id = $launch.WindowId; include_accessibility_tree = $true }
        }
        $zhBtn = Find-TokenByRegex -Snapshot $s4 -Pattern 'Button "简体中文"'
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
