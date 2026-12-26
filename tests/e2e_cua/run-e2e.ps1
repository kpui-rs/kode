# @author kongweiguang
# Repeatable dual-backend cua-driver E2E test runner for Kode (Windows 11).

[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Exe,
    [ValidateSet('both', 'gpu', 'cpu')][string]$Backend = 'both',
    [string[]]$Cases = @(),
    [switch]$RequireForeground,
    [string]$OutDir = '',
    [switch]$KeepTemp
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'lib/safety.ps1')
. (Join-Path $PSScriptRoot 'lib/cases.ps1')

if (-not (Test-Path -LiteralPath $Exe)) {
    throw "kode.exe not found: $Exe"
}
$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path
$exeBytes = (Get-Item -LiteralPath $resolvedExe).Length

$runId = [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss') + '-' + ([guid]::NewGuid().ToString('N').Substring(0, 6))
$runRoot = Join-Path ([System.IO.Path]::GetTempPath()) "kode-e2e-$runId"
$reportDir = if ([string]::IsNullOrWhiteSpace($OutDir)) { Join-Path $runRoot 'report' } else { $OutDir }
$shotDir = Join-Path $reportDir 'screenshots'
New-Item -ItemType Directory -Force -Path $runRoot, $reportDir, $shotDir | Out-Null

$realConfigDir = Get-RealKodeConfigDir
$configBefore = Get-ConfigSnapshot -ConfigDir $realConfigDir
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$kpuiRoot = (Resolve-Path (Join-Path $repoRoot '../kpui') -ErrorAction SilentlyContinue)
$kpuiGitBefore = if ($null -ne $kpuiRoot) { (git -C $kpuiRoot.Path status --porcelain 2>$null | Out-String).Trim() } else { '' }
$kodeGitBefore = (git -C $repoRoot status --porcelain 2>$null | Out-String).Trim()
$trackedPids = New-Object System.Collections.Generic.List[int]

$backends = if ($Backend -eq 'both') { @('gpu', 'cpu') } else { @($Backend) }
$defaultCases = @('E2E-00', 'E2E-01', 'E2E-02', 'E2E-04', 'E2E-05', 'E2E-07', 'E2E-08', 'E2E-09', 'E2E-10', 'E2E-11', 'E2E-12', 'E2E-13', 'E2E-14')
$selected = if ($Cases.Count -gt 0) {
    @($Cases | ForEach-Object { $_.Split(',') } | ForEach-Object { $_.Trim().ToUpperInvariant() } | Where-Object { $_ -ne '' })
} else {
    $defaultCases
}

$results = New-Object System.Collections.Generic.List[object]
$startupCold = @()
$startupWarm = @()
$uiaColdMs = $null
$uiaWarmMs = $null
$enUsCjkLeaks = @()

$aliveAfter = New-Object System.Collections.Generic.List[int]
try {
    foreach ($be in $backends) {
        foreach ($cid in $selected) {
            # Spec runs full matrix on gpu; cpu runs dual-backend core subset.
            if ($be -eq 'cpu' -and $cid -notin @('E2E-00', 'E2E-01', 'E2E-02', 'E2E-05', 'E2E-11', 'E2E-13', 'E2E-14')) {
                continue
            }
            $res = switch ($cid) {
                'E2E-00' { Invoke-CaseE2E00MissingAssets -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-01' { Invoke-CaseE2E01Startup -Exe $resolvedExe -Backend $be -RunRoot $runRoot -TrackedPids ([ref]$trackedPids) }
                'E2E-02' { Invoke-CaseE2E02Uia -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-04' { Invoke-CaseE2E04ExplorerWatcher -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-05' { Invoke-CaseE2E05EditorLarge -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-07' { Invoke-CaseE2E07ForegroundCtrlZ -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-08' { Invoke-CaseE2E08Git -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-09' { Invoke-CaseE2E09Terminal -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-10' { Invoke-CaseE2E10Search -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-11' { Invoke-CaseE2E11SettingsLocale -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-12' { Invoke-CaseE2E12SyntaxGrammar -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-13' { Invoke-CaseE2E13IdleCpuAndKeyboard -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                'E2E-14' { Invoke-CaseE2E14SelectionPixels -Exe $resolvedExe -Backend $be -RunRoot $runRoot -ShotDir $shotDir -TrackedPids ([ref]$trackedPids) }
                default  { New-CaseResult -Id $cid -Status 'SKIP' -DurationMs 0 -Reason 'not_implemented' -Detail "case $cid is not registered" }
            }
            $res | Add-Member -NotePropertyName backend -NotePropertyValue $be -Force
            if ($res.id -eq 'E2E-01' -and $res.metrics.ContainsKey('startup_cold_ms')) {
                $startupCold = @($res.metrics['startup_cold_ms'])
                $startupWarm = @($res.metrics['startup_warm_ms'])
            }
            if ($res.id -eq 'E2E-02' -and $res.metrics.ContainsKey('uia_cold_ms')) {
                $uiaColdMs = $res.metrics['uia_cold_ms']
                $uiaWarmMs = $res.metrics['uia_warm_ms']
                $enUsCjkLeaks = @($res.metrics['en_us_uia_cjk_leaks'])
            }
            $results.Add($res)
            Write-Host "[$($res.status)] $($res.id) ($be) $($res.duration_ms)ms $($res.detail) $($res.reason)"
        }
    }
} finally {
    foreach ($pidVal in ($trackedPids | Select-Object -Unique)) {
        $stopped = Stop-OwnPid -ProcessId ([int]$pidVal)
        if (-not $stopped) { $aliveAfter.Add([int]$pidVal) }
    }
}

$configAfter = Get-ConfigSnapshot -ConfigDir $realConfigDir
$realConfigUnchanged = Test-ConfigUnchanged -Before $configBefore -After $configAfter
$kpuiGitAfter = if ($null -ne $kpuiRoot) { (git -C $kpuiRoot.Path status --porcelain 2>$null | Out-String).Trim() } else { '' }
$kodeGitAfter = (git -C $repoRoot status --porcelain 2>$null | Out-String).Trim()
$kpuiGitUnchanged = ($kpuiGitBefore -eq $kpuiGitAfter)
$kodeGitUnchanged = ($kodeGitBefore -eq $kodeGitAfter)

$passedCount = @($results | Where-Object { $_.status -eq 'PASS' }).Count
$failedCount = @($results | Where-Object { $_.status -eq 'FAIL' }).Count
$skippedCount = @($results | Where-Object { $_.status -eq 'SKIP' }).Count

$kodeRev = (git -C $repoRoot rev-parse HEAD 2>$null | Out-String).Trim()
$kpuiRev = ''
$compatPath = Join-Path $repoRoot 'KPUI_COMPAT_REF'
if (Test-Path -LiteralPath $compatPath) {
    $kpuiRev = (Get-Content -Raw -LiteralPath $compatPath).Trim()
}

$perfBudget = [ordered]@{}
foreach ($be in $backends) {
    $beStartup = $results | Where-Object { $_.backend -eq $be -and $_.id -eq 'E2E-01' } | Select-Object -First 1
    $beUia = $results | Where-Object { $_.backend -eq $be -and $_.id -eq 'E2E-02' } | Select-Object -First 1
    $beLarge = $results | Where-Object { $_.backend -eq $be -and $_.id -eq 'E2E-05' } | Select-Object -First 1
    $beIdle = $results | Where-Object { $_.backend -eq $be -and $_.id -eq 'E2E-13' } | Select-Object -First 1
    $perfBudget[$be] = [ordered]@{
        startup_cold_ms_budget = '< 300'
        startup_cold_ms        = if ($null -ne $beStartup -and $beStartup.metrics.ContainsKey('startup_cold_ms')) { @($beStartup.metrics['startup_cold_ms']) } else { @() }
        startup_warm_ms        = if ($null -ne $beStartup -and $beStartup.metrics.ContainsKey('startup_warm_ms')) { @($beStartup.metrics['startup_warm_ms']) } else { @() }
        uia_budget_ms          = '< 500'
        uia_cold_ms            = if ($null -ne $beUia -and $beUia.metrics.ContainsKey('uia_cold_ms')) { $beUia.metrics['uia_cold_ms'] } else { $null }
        uia_warm_ms            = if ($null -ne $beUia -and $beUia.metrics.ContainsKey('uia_warm_ms')) { $beUia.metrics['uia_warm_ms'] } else { $null }
        large_100k_budget_ms   = '< 500'
        large_100k_open_ms     = if ($null -ne $beLarge -and $beLarge.metrics.ContainsKey('large_100k_open_ms')) { $beLarge.metrics['large_100k_open_ms'] } else { $null }
        idle_cpu_budget_pct    = '< 2.0'
        idle_cpu_pct           = if ($null -ne $beIdle -and $beIdle.metrics.ContainsKey('idle_cpu_pct')) { $beIdle.metrics['idle_cpu_pct'] } else { $null }
    }
}

$report = [ordered]@{
    run_id                      = $runId
    kpui_rev                    = $kpuiRev
    kode_rev                    = $kodeRev
    kode_exe_bytes              = $exeBytes
    renderer                    = $Backend
    user_data_dir               = $runRoot
    real_config_mtime_unchanged = $realConfigUnchanged
    kpui_git_unchanged          = $kpuiGitUnchanged
    kode_git_unchanged          = $kodeGitUnchanged
    startup_cold_ms             = @($startupCold)
    startup_warm_ms             = @($startupWarm)
    uia_cold_ms                 = $uiaColdMs
    uia_warm_ms                 = $uiaWarmMs
    en_us_uia_cjk_leaks         = @($enUsCjkLeaks)
    perf_budget_table           = $perfBudget
    summary                     = [ordered]@{
        passed  = $passedCount
        failed  = $failedCount
        skipped = $skippedCount
    }
    cases                       = $results.ToArray()
    own_pids_alive_after        = $aliveAfter.ToArray()
    uncovered_scope             = @(
        'Screen reader speech output (NVDA / Narrator)',
        'Cross-monitor mixed-DPI live window dragging',
        'OS native file-picker dialogs'
    )
}

$reportPath = Join-Path $reportDir 'report.json'
$reportJson = $report | ConvertTo-Json -Depth 10
[System.IO.File]::WriteAllText($reportPath, $reportJson, [System.Text.UTF8Encoding]::new($false))
Write-Host "REPORT=$reportPath | passed=$passedCount failed=$failedCount skipped=$skippedCount real_config_mtime_unchanged=$realConfigUnchanged kpui_git_unchanged=$kpuiGitUnchanged kode_git_unchanged=$kodeGitUnchanged own_pids_alive_after=$($aliveAfter.Count)"

if (-not $KeepTemp -and ($failedCount -eq 0) -and $realConfigUnchanged -and $kpuiGitUnchanged -and $kodeGitUnchanged -and ($aliveAfter.Count -eq 0)) {
    Get-ChildItem -LiteralPath $runRoot -Directory | Where-Object { $_.FullName -ne $reportDir } | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
}

$fgSkipFailed = $RequireForeground -and (@($results | Where-Object { $_.id -eq 'E2E-07' -and $_.status -eq 'SKIP' }).Count -gt 0)
if ($failedCount -gt 0 -or -not $realConfigUnchanged -or -not $kpuiGitUnchanged -or -not $kodeGitUnchanged -or $aliveAfter.Count -gt 0 -or $fgSkipFailed) {
    exit 1
}
exit 0
