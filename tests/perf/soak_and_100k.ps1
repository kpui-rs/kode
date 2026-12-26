# @author kongweiguang
# Repeatable Domain J (EX-J01..J03) performance, 100k-file indexing, and RSS/handle soak harness.
# Strictly isolated: always launches Kode with KODE_E2E=1 and --user-data-dir <temp>.
param(
    [string]$Exe = "c:\kong\personal-projects\kpui\code\.target-p7w1-r2\release\kode.exe",
    [int]$FileCount = 1000,
    [int]$DurationSeconds = 10,
    [int]$SampleIntervalMs = 1000,
    [double]$MaxRssGrowthPct = 10.0,
    [int]$MaxHandleGrowth = 32
)

$ErrorActionPreference = "Stop"
if (-not (Test-Path $Exe)) {
    throw "Kode binary not found: $Exe"
}

$stamp = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$ws = Join-Path $env:TEMP "kode-soak-ws-$stamp"
$ud = Join-Path $env:TEMP "kode-soak-ud-$stamp"
$stderrLog = Join-Path $env:TEMP "kode-soak-stderr-$stamp.log"
New-Item -ItemType Directory -Path $ws, $ud -Force | Out-Null

# Generate synthetic directory tree matching FileCount (100 files per dir).
$genSw = [System.Diagnostics.Stopwatch]::StartNew()
$dirs = [Math]::Ceiling($FileCount / 100.0)
$created = 0
for ($d = 0; $d -lt $dirs -and $created -lt $FileCount; $d++) {
    $sub = Join-Path $ws ("pkg_{0:D4}" -f $d)
    New-Item -ItemType Directory -Path $sub -Force | Out-Null
    for ($f = 0; $f -lt 100 -and $created -lt $FileCount; $f++) {
        $body = "// soak file $created`npub fn item_$created(x: i32) -> i32 { x + $f }`n"
        [System.IO.File]::WriteAllText((Join-Path $sub ("mod_{0:D3}.rs" -f $f)), $body, [System.Text.UTF8Encoding]::new($false))
        $created++
    }
}
$genSw.Stop()
Write-Host ("GENERATED files={0} dirs={1} elapsed_ms={2}" -f $created, $dirs, $genSw.ElapsedMilliseconds)

$proc = $null
$ownPid = $null
try {
    $env:KODE_E2E = "1"
    $startSw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $Exe -ArgumentList @($ws, "--user-data-dir", $ud) -RedirectStandardError $stderrLog -PassThru
    $ownPid = $proc.Id
    Start-Sleep -Milliseconds 1500
    $startSw.Stop()

    if ($proc.HasExited) {
        throw "Kode exited prematurely with code $($proc.ExitCode)"
    }

    $samples = @()
    $endAt = (Get-Date).AddSeconds($DurationSeconds)
    do {
        $proc.Refresh()
        if ($proc.HasExited) {
            throw "Kode exited during soak with code $($proc.ExitCode)"
        }
        $samples += [pscustomobject]@{
            ts_ms   = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            rss_mb  = [Math]::Round($proc.WorkingSet64 / 1MB, 2)
            handles = $proc.HandleCount
        }
        Start-Sleep -Milliseconds $SampleIntervalMs
    } while ((Get-Date) -lt $endAt)

    $first = $samples[0]
    $last  = $samples[$samples.Count - 1]
    $rssGrowthPct = if ($first.rss_mb -gt 0) { (($last.rss_mb - $first.rss_mb) / $first.rss_mb) * 100.0 } else { 0.0 }
    $handleGrowth = $last.handles - $first.handles
    $report = [ordered]@{
        exe             = $Exe
        files           = $created
        duration_s      = $DurationSeconds
        sample_count    = $samples.Count
        rss_start_mb    = $first.rss_mb
        rss_end_mb      = $last.rss_mb
        rss_growth_pct  = [Math]::Round($rssGrowthPct, 2)
        handles_start   = $first.handles
        handles_end     = $last.handles
        handle_growth   = $handleGrowth
        pass_rss        = ($rssGrowthPct -le $MaxRssGrowthPct)
        pass_handles    = ($handleGrowth -le $MaxHandleGrowth)
    }
    $report | ConvertTo-Json -Depth 4
    if (-not $report.pass_rss -or -not $report.pass_handles) {
        exit 1
    }
} finally {
    if ($proc -and -not $proc.HasExited) {
        Stop-Process -Id $ownPid -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
    }
    if (Test-Path $ws) { Remove-Item $ws -Recurse -Force -ErrorAction SilentlyContinue }
    if (Test-Path $ud) { Remove-Item $ud -Recurse -Force -ErrorAction SilentlyContinue }
    if (Test-Path $stderrLog) { Remove-Item $stderrLog -Force -ErrorAction SilentlyContinue }
    if ($ownPid) {
        $alive = [bool](Get-Process -Id $ownPid -ErrorAction SilentlyContinue)
        Write-Host "OWN_PID_ALIVE_AFTER=$alive"
    }
}
