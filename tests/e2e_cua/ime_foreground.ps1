# @author kongweiguang
# One-click repeatable foreground Microsoft Pinyin IME (IM-01..08, GT-05),
# E2E-07 (KB-01), and MS-01 (IDC_IBEAM) verification script for Kode (Windows 11).
#
# Safety:
# - Read-only lock-screen detection runs FIRST; if locked (LockApp / non-Default desktop),
#   prints `SKIP(locked)` and exits 0 without touching focus, IME, cursor, or launching Kode.
# - Always launches Kode with an isolated --user-data-dir under %TEMP% and KODE_IME_TRACE=1.
# - Always restores original keyboard layout, cursor position, env var, and kills ONLY own PIDs.
# - Never uses taskkill /im kode.exe or Stop-Process -Name kode.

[CmdletBinding()]
param(
    [string]$Exe = '',
    [ValidateSet('gpu', 'cpu')][string]$Backend = 'gpu',
    [string]$OutDir = '',
    [switch]$DryRun,
    [switch]$KeepTemp
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'lib/safety.ps1')

if (-not ('KodeImeWin32' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class KodeImeWin32 {
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X; public int Y; }

    [StructLayout(LayoutKind.Sequential)]
    public struct CURSORINFO {
        public int cbSize;
        public int flags;
        public IntPtr hCursor;
        public POINT ptScreenPos;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT pt);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorInfo(ref CURSORINFO pci);
    [DllImport("user32.dll")] public static extern IntPtr LoadCursorW(IntPtr hInst, IntPtr lpCursorName);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint idThread);
    [DllImport("user32.dll")] public static extern IntPtr LoadKeyboardLayoutW([MarshalAs(UnmanagedType.LPWStr)] string pwszKLID, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr ActivateKeyboardLayout(IntPtr hkl, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr OpenInputDesktop(uint dwFlags, bool fInherit, uint dwDesiredAccess);
    [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr hDesktop);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool GetUserObjectInformationW(IntPtr hObj, int nIndex, StringBuilder pvInfo, int nLength, out int lpnLengthNeeded);

    public static string GetInputDesktopName() {
        const uint DESKTOP_READOBJECTS = 0x0001;
        IntPtr desk = OpenInputDesktop(0, false, DESKTOP_READOBJECTS);
        if (desk == IntPtr.Zero) { return ""; }
        try {
            var sb = new StringBuilder(128);
            int needed = 0;
            if (!GetUserObjectInformationW(desk, 2, sb, sb.Capacity * 2, out needed)) { return ""; }
            return sb.ToString();
        } finally {
            CloseDesktop(desk);
        }
    }
}
"@
}

function Test-DesktopLocked {
    $deskName = [KodeImeWin32]::GetInputDesktopName()
    if ([string]::IsNullOrWhiteSpace($deskName) -or $deskName -ne 'Default') {
        return [pscustomobject]@{ Locked = $true; Reason = "input_desktop=$deskName" }
    }
    $fg = [KodeImeWin32]::GetForegroundWindow()
    if ($fg -eq [System.IntPtr]::Zero) {
        return [pscustomobject]@{ Locked = $true; Reason = 'no_foreground_window' }
    }
    [uint32]$fgPid = 0
    $null = [KodeImeWin32]::GetWindowThreadProcessId($fg, [ref]$fgPid)
    if ($fgPid -gt 0) {
        $proc = Get-Process -Id ([int]$fgPid) -ErrorAction SilentlyContinue
        if ($null -ne $proc -and $proc.ProcessName -in @('LockApp', 'LogonUI')) {
            return [pscustomobject]@{ Locked = $true; Reason = "foreground_process=$($proc.ProcessName)" }
        }
    }
    return [pscustomobject]@{ Locked = $false; Reason = 'unlocked' }
}

function Write-ImeReport {
    param(
        [Parameter(Mandatory)][string]$ReportDir,
        [Parameter(Mandatory)][System.Collections.IDictionary]$Payload
    )
    New-Item -ItemType Directory -Force -Path $ReportDir | Out-Null
    $path = Join-Path $ReportDir 'ime-report.json'
    ($Payload | ConvertTo-Json -Depth 6) | Out-File -LiteralPath $path -Encoding utf8
}

function Capture-Step {
    param(
        [Parameter(Mandatory)][string]$Session,
        [Parameter(Mandatory)][int]$WindowId,
        [Parameter(Mandatory)][string]$Path
    )
    $null = Invoke-CuaTool -Tool 'get_window_state' -ArgsMap @{
        session             = $Session
        window_id           = $WindowId
        include_screenshot  = $true
        screenshot_out_file = $Path
    }
}

function Send-ImeStep {
    param(
        [Parameter(Mandatory)][string]$Session,
        [Parameter(Mandatory)][string]$Text
    )
    $null = Invoke-CuaTool -Tool 'type_text' -ArgsMap @{
        session       = $Session
        text          = $Text
        delivery_mode = 'foreground'
    }
    Start-Sleep -Milliseconds 250
}

function Send-KeyStep {
    param(
        [Parameter(Mandatory)][string]$Session,
        [Parameter(Mandatory)][string]$Key
    )
    $null = Invoke-CuaTool -Tool 'press_key' -ArgsMap @{
        session       = $Session
        key           = $Key
        delivery_mode = 'foreground'
    }
    Start-Sleep -Milliseconds 200
}

# --- Phase 0: Check lock screen / dry-run BEFORE touching anything ---
$lockState = Test-DesktopLocked
if ($lockState.Locked) {
    Write-Host "SKIP(locked) $($lockState.Reason)"
    if (-not [string]::IsNullOrWhiteSpace($OutDir)) {
        Write-ImeReport -ReportDir $OutDir -Payload ([ordered]@{
            status = 'SKIP(locked)'
            reason = $lockState.Reason
            checks = @()
        })
    }
    exit 0
}
if ($DryRun) {
    Write-Host "SKIP(dry_run) desktop=unlocked"
    if (-not [string]::IsNullOrWhiteSpace($OutDir)) {
        Write-ImeReport -ReportDir $OutDir -Payload ([ordered]@{
            status = 'SKIP(dry_run)'
            reason = 'dry_run_requested'
            checks = @()
        })
    }
    exit 0
}
if ([string]::IsNullOrWhiteSpace($Exe) -or -not (Test-Path -LiteralPath $Exe)) {
    throw "kode.exe not found: $Exe"
}

$resolvedExe = (Resolve-Path -LiteralPath $Exe).Path
$runId = [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss') + '-' + ([guid]::NewGuid().ToString('N').Substring(0, 6))
$runRoot = Join-Path ([System.IO.Path]::GetTempPath()) "kode-ime-fg-$runId"
$reportDir = if ([string]::IsNullOrWhiteSpace($OutDir)) { Join-Path $runRoot 'report' } else { $OutDir }
$shotDir = Join-Path $reportDir 'screenshots'
New-Item -ItemType Directory -Force -Path $runRoot, $reportDir, $shotDir | Out-Null

$tracePath = Join-Path ([System.IO.Path]::GetTempPath()) 'kpui_ime_trace.log'
$traceStartLen = if (Test-Path -LiteralPath $tracePath) { (Get-Item -LiteralPath $tracePath).Length } else { 0L }
$realConfigDir = Get-RealKodeConfigDir
$configBefore = Get-ConfigSnapshot -ConfigDir $realConfigDir
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$kpuiRoot = (Resolve-Path (Join-Path $repoRoot '../kpui') -ErrorAction SilentlyContinue)
$kpuiGitBefore = if ($null -ne $kpuiRoot) { (git -C $kpuiRoot.Path status --porcelain 2>$null | Out-String).Trim() } else { '' }
$kodeGitBefore = (git -C $repoRoot status --porcelain 2>$null | Out-String).Trim()

$origHkl = [KodeImeWin32]::GetKeyboardLayout(0)
$origCursor = New-Object KodeImeWin32+POINT
$null = [KodeImeWin32]::GetCursorPos([ref]$origCursor)
$origTraceEnv = $env:KODE_IME_TRACE
$trackedPids = New-Object System.Collections.Generic.List[int]
$aliveAfter = New-Object System.Collections.Generic.List[int]
$checks = New-Object System.Collections.Generic.List[object]
$session = New-CuaSessionLabel -Prefix 'kode-ime'

try {
    $env:KODE_IME_TRACE = '1'
    $scratch = New-ScratchCase -RunRoot $runRoot -CaseId 'ime-fg' -WithGitRepo
    $launch = Start-KodeIsolated -Exe $resolvedExe -Backend $Backend `
        -UserDataDir $scratch.UserDataDir -Workspace $scratch.Workspace -Session $session
    $trackedPids.Add($launch.Pid)
    if ($null -eq $launch.WindowId) {
        throw "Kode failed to show a visible window within timeout (pid=$($launch.Pid))"
    }
    $wid = [int]$launch.WindowId
    $null = Invoke-CuaTool -Tool 'bring_to_front' -ArgsMap @{ session = $session; window_id = $wid }
    Start-Sleep -Milliseconds 600

    # MS-01: Verify IDC_IBEAM over the foreground editor surface.
    $rect = New-Object KodeImeWin32+RECT
    $null = [KodeImeWin32]::GetWindowRect([System.IntPtr]::new([long]$wid), [ref]$rect)
    $edX = [int]($rect.Left + (($rect.Right - $rect.Left) * 0.55))
    $edY = [int]($rect.Top + (($rect.Bottom - $rect.Top) * 0.45))
    $null = [KodeImeWin32]::SetCursorPos($edX, $edY)
    Start-Sleep -Milliseconds 150
    $ci = New-Object KodeImeWin32+CURSORINFO
    $ci.cbSize = [System.Runtime.InteropServices.Marshal]::SizeOf([type][KodeImeWin32+CURSORINFO])
    $null = [KodeImeWin32]::GetCursorInfo([ref]$ci)
    $ibeam = [KodeImeWin32]::LoadCursorW([System.IntPtr]::Zero, [System.IntPtr]::new(32513))
    $ms01Ok = ($ci.hCursor -eq $ibeam)
    $checks.Add([ordered]@{ id = 'MS-01'; status = if ($ms01Ok) { 'PASS' } else { 'FAIL' }; detail = "hCursor=$($ci.hCursor) ibeam=$ibeam" })

    # Focus editor text area and switch to Microsoft Pinyin (00000804).
    $null = Invoke-CuaTool -Tool 'click' -ArgsMap @{ session = $session; window_id = $wid; x = $edX; y = $edY; delivery_mode = 'foreground' }
    Start-Sleep -Milliseconds 250
    $pinyinHkl = [KodeImeWin32]::LoadKeyboardLayoutW('00000804', 1)
    if ($pinyinHkl -ne [System.IntPtr]::Zero) {
        $null = [KodeImeWin32]::ActivateKeyboardLayout($pinyinHkl, 0)
    }
    Start-Sleep -Milliseconds 300

    # IM-01 / IM-02: Inline underlined preedit + candidate tracking at line start & end.
    Send-ImeStep -Session $session -Text 'nihao'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-01-02-preedit-start.png')
    $checks.Add([ordered]@{ id = 'IM-01..02'; status = 'CAPTURED'; detail = 'im-01-02-preedit-start.png' })

    # IM-03: Backspace / Left / Escape inside active composition.
    Send-KeyStep -Session $session -Key 'BackSpace'
    Send-KeyStep -Session $session -Key 'Left'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-03-edit-preedit.png')
    Send-KeyStep -Session $session -Key 'Escape'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-03-after-esc.png')
    $checks.Add([ordered]@{ id = 'IM-03'; status = 'CAPTURED'; detail = 'im-03-edit-preedit.png + im-03-after-esc.png' })

    # IM-04: Commit phrase via Space + 1x Ctrl+Z atomic undo.
    Send-ImeStep -Session $session -Text 'nihaoshijie'
    Send-KeyStep -Session $session -Key 'space'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-04-committed.png')
    Send-KeyStep -Session $session -Key 'Ctrl+z'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-04-after-undo.png')
    $checks.Add([ordered]@{ id = 'IM-04'; status = 'CAPTURED'; detail = 'im-04-committed.png + im-04-after-undo.png' })

    # IM-05: Mixed CN/EN entry.
    Send-KeyStep -Session $session -Key 'Return'
    Send-ImeStep -Session $session -Text 'hello'
    Send-KeyStep -Session $session -Key 'Shift'
    Send-ImeStep -Session $session -Text 'shijie'
    Send-KeyStep -Session $session -Key 'space'
    Send-KeyStep -Session $session -Key 'Shift'
    Send-ImeStep -Session $session -Text 'test'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-05-mixed-cn-en.png')
    $checks.Add([ordered]@{ id = 'IM-05'; status = 'CAPTURED'; detail = 'im-05-mixed-cn-en.png' })

    # IM-06: Multi-cursor IME commit screenshot slot.
    $checks.Add([ordered]@{ id = 'IM-06'; status = 'MANUAL_CHECK'; detail = 'Use Ctrl+Click across 2-3 carets and commit nihao+Space' })

    # IM-07: Find box IME composition.
    Send-KeyStep -Session $session -Key 'Ctrl+f'
    Send-ImeStep -Session $session -Text 'nihao'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-07-find-box.png')
    Send-KeyStep -Session $session -Key 'Escape'
    $checks.Add([ordered]@{ id = 'IM-07'; status = 'CAPTURED'; detail = 'im-07-find-box.png' })

    # GT-05: Git Commit box IME composition.
    Send-KeyStep -Session $session -Key 'Alt+0'
    Start-Sleep -Milliseconds 250
    Send-ImeStep -Session $session -Text 'tijiao'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'gt-05-commit-box.png')
    Send-KeyStep -Session $session -Key 'Escape'
    $checks.Add([ordered]@{ id = 'GT-05'; status = 'CAPTURED'; detail = 'gt-05-commit-box.png' })

    # IM-08: ConPTY Terminal IME composition.
    Send-KeyStep -Session $session -Key 'Alt+F12'
    Start-Sleep -Milliseconds 400
    Send-ImeStep -Session $session -Text 'nihao'
    Capture-Step -Session $session -WindowId $wid -Path (Join-Path $shotDir 'im-08-terminal.png')
    $checks.Add([ordered]@{ id = 'IM-08'; status = 'CAPTURED'; detail = 'im-08-terminal.png' })

    # E2E-07 (KB-01): Run the official foreground Ctrl+Z case cleanly.
    $e2eOut = Join-Path $reportDir 'e2e07'
    & (Join-Path $PSScriptRoot 'run-e2e.ps1') -Exe $resolvedExe -Backend $Backend -Cases 'E2E-07' -RequireForeground -OutDir $e2eOut
    $e2eExit = $LASTEXITCODE
    $checks.Add([ordered]@{ id = 'E2E-07'; status = if ($e2eExit -eq 0) { 'PASS' } else { 'FAIL' }; detail = "exit=$e2eExit out=$e2eOut" })
} finally {
    if ($origHkl -ne [System.IntPtr]::Zero) {
        $null = [KodeImeWin32]::ActivateKeyboardLayout($origHkl, 0)
    }
    $null = [KodeImeWin32]::SetCursorPos($origCursor.X, $origCursor.Y)
    if ($null -eq $origTraceEnv) {
        Remove-Item Env:KODE_IME_TRACE -ErrorAction SilentlyContinue
    } else {
        $env:KODE_IME_TRACE = $origTraceEnv
    }
    foreach ($pidVal in ($trackedPids | Select-Object -Unique)) {
        $stopped = Stop-OwnPid -ProcessId ([int]$pidVal) -Session $session
        if (-not $stopped) { $aliveAfter.Add([int]$pidVal) }
    }
}

$traceExcerpt = ''
if (Test-Path -LiteralPath $tracePath) {
    [byte[]]$allBytes = [System.IO.File]::ReadAllBytes($tracePath)
    if ([long]$allBytes.LongLength -gt $traceStartLen) {
        [int]$sliceOffset = [int]$traceStartLen
        [int]$sliceLen = [int]([long]$allBytes.LongLength - $traceStartLen)
        $traceExcerpt = [System.Text.Encoding]::UTF8.GetString($allBytes, $sliceOffset, $sliceLen)
        $traceExcerpt | Out-File -LiteralPath (Join-Path $reportDir 'ime-trace-excerpt.log') -Encoding utf8
    }
}

$configAfter = Get-ConfigSnapshot -ConfigDir $realConfigDir
$realConfigUnchanged = Test-ConfigUnchanged -Before $configBefore -After $configAfter
$kpuiGitAfter = if ($null -ne $kpuiRoot) { (git -C $kpuiRoot.Path status --porcelain 2>$null | Out-String).Trim() } else { '' }
$kodeGitAfter = (git -C $repoRoot status --porcelain 2>$null | Out-String).Trim()
$kpuiGitUnchanged = ($kpuiGitBefore -eq $kpuiGitAfter)
$kodeGitUnchanged = ($kodeGitBefore -eq $kodeGitAfter)

Write-ImeReport -ReportDir $reportDir -Payload ([ordered]@{
    status                      = 'COMPLETED'
    backend                     = $Backend
    exe                         = $resolvedExe
    trace_bytes_captured        = $traceExcerpt.Length
    real_config_mtime_unchanged = $realConfigUnchanged
    kpui_git_unchanged          = $kpuiGitUnchanged
    kode_git_unchanged          = $kodeGitUnchanged
    own_pids_alive_after        = @($aliveAfter)
    checks                      = @($checks)
})

if (-not $KeepTemp -and (Test-Path -LiteralPath $runRoot) -and [string]::IsNullOrWhiteSpace($OutDir) -eq $false) {
    Remove-Item -LiteralPath $runRoot -Recurse -Force -ErrorAction SilentlyContinue
}
if (-not $realConfigUnchanged -or -not $kpuiGitUnchanged -or -not $kodeGitUnchanged -or $aliveAfter.Count -gt 0) {
    Write-Error "Safety guard failed (config=$realConfigUnchanged kpui=$kpuiGitUnchanged kode=$kodeGitUnchanged alive=$($aliveAfter.Count))"
    exit 1
}
Write-Host "DONE ime_foreground.ps1 report=$reportDir trace_bytes=$($traceExcerpt.Length)"
exit 0
