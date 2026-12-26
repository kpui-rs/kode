# @author kongweiguang
# Repeatable Domain J (EX-J01..J03) performance, indexing, and RSS/GDI/USER/handle soak harness.
# Strictly isolated: always launches Kode with KODE_E2E=1 and --user-data-dir <temp>.
param(
    [string]$Exe = "c:\kong\personal-projects\kpui\code\.target-p7-3c-r2\release\kode.exe",
    [int]$FileCount = 1000,
    [int]$DurationSeconds = 15,
    [int]$SampleIntervalMs = 1000,
    [int]$WindowTimeoutMs = 10000,
    [double]$MaxRssGrowthPct = 10.0,
    [int]$MaxHandleGrowth = 32,
    [int]$MaxGdiGrowth = 16,
    [int]$MaxUserGrowth = 16,
    [string]$JsonOut = ""
)

$ErrorActionPreference = "Stop"
if (-not (Test-Path $Exe)) {
    throw "Kode binary not found: $Exe"
}
if ($FileCount -lt 0 -or $DurationSeconds -lt 1 -or $SampleIntervalMs -lt 100) {
    throw "Invalid parameters: FileCount=$FileCount DurationSeconds=$DurationSeconds SampleIntervalMs=$SampleIntervalMs"
}

if (-not ("KpuiSoakNative.GuiResources" -as [type])) {
    Add-Type -Namespace KpuiSoakNative -Name GuiResources -MemberDefinition @"
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
public static extern uint GetGuiResources(System.IntPtr hProcess, uint uiFlags);
"@
}

function Get-GuiCounts {
    param([System.Diagnostics.Process]$Process)
    $h = $Process.Handle
    $gdi = [int][KpuiSoakNative.GuiResources]::GetGuiResources($h, 0)
    $usr = [int][KpuiSoakNative.GuiResources]::GetGuiResources($h, 1)
    return @{ gdi = $gdi; user = $usr }
}

$stamp = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$ws = Join-Path $env:TEMP "kode-soak-ws-$stamp"
$ud = Join-Path $env:TEMP "kode-soak-ud-$stamp"
$stderrLog = Join-Path $env:TEMP "kode-soak-stderr-$stamp.log"
New-Item -ItemType Directory -Path $ws, $ud -Force | Out-Null

# Generate synthetic directory tree matching FileCount (100 files per dir).
$genSw = [System.Diagnostics.Stopwatch]::StartNew()
$dirs = if ($FileCount -gt 0) { [int][Math]::Ceiling($FileCount / 100.0) } else { 0 }
$created = 0
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)
for ($d = 0; $d -lt $dirs -and $created -lt $FileCount; $d++) {
    $sub = Join-Path $ws ("pkg_{0:D4}" -f $d)
    New-Item -ItemType Directory -Path $sub -Force | Out-Null
    for ($f = 0; $f -lt 100 -and $created -lt $FileCount; $f++) {
        $body = "// soak file $created`npub fn item_$created(x: i32) -> i32 { x + $f }`n"
        [System.IO.File]::WriteAllText((Join-Path $sub ("mod_{0:D3}.rs" -f $f)), $body, $utf8NoBom)
        $created++
    }
    if ($FileCount -ge 10000 -and ($created % 10000) -eq 0) {
        Write-Host ("GENERATED progress={0}/{1} elapsed_ms={2}" -f $created, $FileCount, $genSw.ElapsedMilliseconds)
    }
}
$genSw.Stop()
Write-Host ("GENERATED files={0} dirs={1} elapsed_ms={2}" -f $created, $dirs, $genSw.ElapsedMilliseconds)

$proc = $null
$ownPid = $null
$prevE2E = $env:KODE_E2E
$failed = $false
try {
    $env:KODE_E2E = "1"
    $startSw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $Exe -ArgumentList @($ws, "--user-data-dir", $ud) -RedirectStandardError $stderrLog -PassThru
    $ownPid = $proc.Id

    # Wait until the main window handle appears or timeout expires.
    $windowReadyMs = -1
    while ($startSw.ElapsedMilliseconds -lt $WindowTimeoutMs) {
        $proc.Refresh()
        if ($proc.HasExited) {
            throw "Kode exited prematurely with code $($proc.ExitCode)"
        }
        if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
            $windowReadyMs = [int]$startSw.ElapsedMilliseconds
            break
        }
        Start-Sleep -Milliseconds 50
    }
    if ($windowReadyMs -lt 0) {
        throw "Kode main window did not appear within ${WindowTimeoutMs}ms"
    }
    # Settle initial startup and background indexing before baseline sample.
    Start-Sleep -Milliseconds 1500
    $startSw.Stop()

    $samples = @()
    $endAt = (Get-Date).AddSeconds($DurationSeconds)
    do {
        $proc.Refresh()
        if ($proc.HasExited) {
            throw "Kode exited during soak with code $($proc.ExitCode)"
        }
        $gui = Get-GuiCounts -Process $proc
        $samples += [pscustomobject]@{
            ts_ms   = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            rss_mb  = [Math]::Round($proc.WorkingSet64 / 1MB, 2)
            handles = [int]$proc.HandleCount
            gdi     = $gui.gdi
            user    = $gui.user
        }
        Start-Sleep -Milliseconds $SampleIntervalMs
    } while ((Get-Date) -lt $endAt)

    if ($samples.Count -lt 2) {
        throw "Insufficient soak samples collected: $($samples.Count)"
    }
    $first = $samples[0]
    $last  = $samples[$samples.Count - 1]
    $peakRss = ($samples | Measure-Object -Property rss_mb -Maximum).Maximum
    $rssGrowthPct = if ($first.rss_mb -gt 0) { (($last.rss_mb - $first.rss_mb) / $first.rss_mb) * 100.0 } else { 0.0 }
    $handleGrowth = $last.handles - $first.handles
    $gdiGrowth    = $last.gdi - $first.gdi
    $userGrowth   = $last.user - $first.user
    $stderrBytes  = if (Test-Path $stderrLog) { (Get-Item $stderrLog).Length } else { 0 }
    $stderrText   = if ($stderrBytes -gt 0) { (Get-Content $stderrLog -Raw).Trim() } else { "" }
    $hasPanic     = ($stderrText -match "panicked at")

    $report = [ordered]@{
        exe             = $Exe
        files           = $created
        duration_s      = $DurationSeconds
        window_ready_ms = $windowReadyMs
        sample_count    = $samples.Count
        rss_start_mb    = $first.rss_mb
        rss_end_mb      = $last.rss_mb
        rss_peak_mb     = [Math]::Round($peakRss, 2)
        rss_growth_pct  = [Math]::Round($rssGrowthPct, 2)
        handles_start   = $first.handles
        handles_end     = $last.handles
        handle_growth   = $handleGrowth
        gdi_start       = $first.gdi
        gdi_end         = $last.gdi
        gdi_growth      = $gdiGrowth
        user_start      = $first.user
        user_end        = $last.user
        user_growth     = $userGrowth
        stderr_bytes    = $stderrBytes
        has_panic       = $hasPanic
        pass_rss        = ($rssGrowthPct -le $MaxRssGrowthPct)
        pass_handles    = ($handleGrowth -le $MaxHandleGrowth)
        pass_gdi        = ($gdiGrowth -le $MaxGdiGrowth)
        pass_user       = ($userGrowth -le $MaxUserGrowth)
        pass_no_panic   = (-not $hasPanic)
    }
    $json = $report | ConvertTo-Json -Depth 4
    if ($JsonOut -ne "") {
        $parent = Split-Path -Parent $JsonOut
        if ($parent -and -not (Test-Path $parent)) {
            New-Item -ItemType Directory -Path $parent -Force | Out-Null
        }
        [System.IO.File]::WriteAllText($JsonOut, $json, $utf8NoBom)
    }
    Write-Output $json
    if ($hasPanic -or -not $report.pass_rss -or -not $report.pass_handles -or -not $report.pass_gdi -or -not $report.pass_user) {
        if ($hasPanic) {
            Write-Host "STDERR_PANIC=$stderrText"
        }
        $failed = $true
    }
} finally {
    if ($null -eq $prevE2E) {
        Remove-Item Env:KODE_E2E -ErrorAction SilentlyContinue
    } else {
        $env:KODE_E2E = $prevE2E
    }
    if ($proc -and -not $proc.HasExited) {
        Stop-Process -Id $ownPid -Force -ErrorAction SilentlyContinue
        try { [void]$proc.WaitForExit(2000) } catch { }
    }
    Start-Sleep -Milliseconds 150
    if (Test-Path $ws) { Remove-Item $ws -Recurse -Force -ErrorAction SilentlyContinue }
    if (Test-Path $ud) { Remove-Item $ud -Recurse -Force -ErrorAction SilentlyContinue }
    if (Test-Path $stderrLog) { Remove-Item $stderrLog -Force -ErrorAction SilentlyContinue }
    if ($ownPid) {
        $alive = [bool](Get-Process -Id $ownPid -ErrorAction SilentlyContinue)
        Write-Host "OWN_PID_ALIVE_AFTER=$alive"
    }
}
if ($failed) {
    exit 1
}
