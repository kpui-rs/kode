# @author kongweiguang
# Strict isolation, own-PID teardown, cua-driver RPC, and native UIA helpers.

Set-StrictMode -Version Latest

function Get-RealKodeConfigDir {
    if ($IsWindows -or $env:OS -eq 'Windows_NT') {
        return (Join-Path $env:APPDATA 'kode')
    }
    if (-not [string]::IsNullOrWhiteSpace($env:XDG_CONFIG_HOME)) {
        return (Join-Path $env:XDG_CONFIG_HOME 'kode')
    }
    return (Join-Path $HOME '.config/kode')
}

function Get-ConfigSnapshot {
    param([Parameter(Mandatory)][string]$ConfigDir)
    if (-not (Test-Path -LiteralPath $ConfigDir)) {
        return [pscustomobject]@{ Exists = $false; DirTicks = 0L; Files = '' }
    }
    $dirInfo = Get-Item -LiteralPath $ConfigDir
    $entries = Get-ChildItem -LiteralPath $ConfigDir -Force | Sort-Object Name | ForEach-Object {
        "$($_.Name)=$($_.LastWriteTimeUtc.Ticks):$($_.Length)"
    }
    return [pscustomobject]@{
        Exists   = $true
        DirTicks = $dirInfo.LastWriteTimeUtc.Ticks
        Files    = ($entries -join '|')
    }
}

function Test-ConfigUnchanged {
    param(
        [Parameter(Mandatory)]$Before,
        [Parameter(Mandatory)]$After
    )
    return ($Before.Exists -eq $After.Exists) -and ($Before.DirTicks -eq $After.DirTicks) -and ($Before.Files -eq $After.Files)
}

function New-CuaSessionLabel {
    param([Parameter(Mandatory)][string]$Prefix)
    $nonce = ([guid]::NewGuid().ToString('N').Substring(0, 6))
    return "$Prefix-$nonce"
}

function Stop-OwnPid {
    param(
        [Parameter(Mandatory)][int]$ProcessId,
        [string]$Session = ''
    )
    if (-not [string]::IsNullOrWhiteSpace($Session)) {
        try {
            $null = (@{ session = $Session } | ConvertTo-Json -Compress | cua-driver call end_session 2>$null)
        } catch {
            # Best-effort session cleanup.
        }
    }
    $proc = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    if ($null -ne $proc) {
        Stop-Process -Id $ProcessId -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
    }
    return ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue))
}

function Invoke-CuaTool {
    param(
        [Parameter(Mandatory)][string]$Tool,
        [Parameter(Mandatory)][hashtable]$ArgsMap
    )
    $payload = $ArgsMap | ConvertTo-Json -Depth 8 -Compress
    $raw = $payload | cua-driver call $Tool 2>&1
    $exit = $LASTEXITCODE
    $text = ($raw | Out-String).Trim()
    if ($exit -ne 0) {
        return [pscustomobject]@{ ok = $false; status = 'cli_error'; raw = $text }
    }
    try {
        return ($text | ConvertFrom-Json)
    } catch {
        return [pscustomobject]@{ ok = $false; status = 'json_error'; raw = $text }
    }
}

function New-ScratchCase {
    param(
        [Parameter(Mandatory)][string]$RunRoot,
        [Parameter(Mandatory)][string]$CaseId,
        [switch]$WithGitRepo,
        [switch]$WithLargeFile
    )
    $caseDir = Join-Path $RunRoot $CaseId
    $ws = Join-Path $caseDir 'workspace'
    $udd = Join-Path $caseDir 'user-data'
    $srcDir = Join-Path $ws 'src'
    New-Item -ItemType Directory -Force -Path $ws, $udd, $srcDir | Out-Null

    $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllText((Join-Path $ws 'hello.txt'), "hello kode e2e`nsecond line`nthird line`n", $utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $ws 'README.md'), "# Kode E2E Scratch`n`nSample markdown file.`n", $utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $srcDir 'main.rs'), "// syntax highlight comment probe`npub fn main() {`n    let greeting = `"kpui`";`n    println!(`"{greeting}`");`n}`n", $utf8NoBom)
    [System.IO.File]::WriteAllText(
        (Join-Path $udd 'settings.jsonc'),
        "// Isolated E2E scratch config`n{`n  `"editor.fontSize`": 16`n}`n",
        $utf8NoBom
    )

    if ($WithLargeFile) {
        $sb = [System.Text.StringBuilder]::new(2400000)
        for ($i = 1; $i -le 100000; $i++) {
            $null = $sb.AppendLine("line $i - kode 100k viewport virtualization sample")
        }
        [System.IO.File]::WriteAllText((Join-Path $ws 'large_100k.txt'), $sb.ToString(), $utf8NoBom)
    }

    if ($WithGitRepo) {
        $null = git -C $ws -c core.autocrlf=false init -q -b main 2>&1
        $null = git -C $ws config core.autocrlf false
        $null = git -C $ws config user.email 'e2e@example.invalid'
        $null = git -C $ws config user.name 'Kode E2E'
        $null = git -C $ws add -A 2>$null
        $null = git -C $ws commit -q -m 'init: scratch repo' 2>$null
        [System.IO.File]::AppendAllText((Join-Path $srcDir 'main.rs'), "// modified line for diff`n", $utf8NoBom)
        [System.IO.File]::WriteAllText((Join-Path $ws 'untracked.txt'), "new untracked file`n", $utf8NoBom)
    }

    return [pscustomobject]@{
        CaseDir     = $caseDir
        Workspace   = $ws
        UserDataDir = $udd
    }
}

function Start-KodeIsolated {
    param(
        [Parameter(Mandatory)][string]$Exe,
        [Parameter(Mandatory)][string]$Backend,
        [Parameter(Mandatory)][string]$UserDataDir,
        [Parameter(Mandatory)][string]$Workspace,
        [Parameter(Mandatory)][string]$Session,
        [int]$TimeoutMs = 5000
    )
    if (-not ('KodeE2eWin32' -as [type])) {
        Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class KodeE2eWin32 {
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);
}
"@
    }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $Exe -ArgumentList @('--renderer', $Backend, '--user-data-dir', $UserDataDir, $Workspace) -PassThru
    $wid = $null
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($proc.HasExited) { break }
        $proc.Refresh()
        $hwnd = $proc.MainWindowHandle
        if ($hwnd -ne [System.IntPtr]::Zero -and [KodeE2eWin32]::IsWindowVisible($hwnd)) {
            $wid = [int]$hwnd.ToInt64()
            break
        }
        Start-Sleep -Milliseconds 10
    }
    $sw.Stop()
    $startupMs = [int]$sw.ElapsedMilliseconds
    if ($null -ne $wid) {
        # Prime cua-driver session after stopping the startup timer so element tokens and screenshots work.
        $wins = Invoke-CuaTool -Tool 'list_windows' -ArgsMap @{ pid = [int]$proc.Id; session = $Session }
        if ($null -ne $wins.PSObject.Properties['windows'] -and $wins.windows.Count -gt 0) {
            $wid = $wins.windows[0].window_id
        }
    }
    return [pscustomobject]@{
        Pid        = [int]$proc.Id
        WindowId   = $wid
        StartupMs  = $startupMs
    }
}

function Measure-NativeUiaFindAll {
    param(
        [Parameter(Mandatory)][int]$WindowId
    )
    Add-Type -AssemblyName UIAutomationClient -ErrorAction Stop
    Add-Type -AssemblyName UIAutomationTypes -ErrorAction Stop
    $hwnd = [System.IntPtr]::new([long]$WindowId)
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $all = $root.FindAll(
        [System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    $sw.Stop()

    $anonButtons = 0
    $folderExpandOk = $null
    $fileExpandOk = $null
    $cjkLeaks = New-Object System.Collections.Generic.List[string]
    for ($i = 0; $i -lt $all.Count; $i++) {
        $el = $all.Item($i)
        $name = $el.Current.Name
        $ctype = $el.Current.ControlType.ProgrammaticName
        if ($ctype -eq 'ControlType.Button' -and ([string]::IsNullOrWhiteSpace($name) -or $name -eq 'Button')) {
            $anonButtons++
        }
        if ($ctype -eq 'ControlType.TreeItem') {
            $hasEc = $false
            try {
                $null = $el.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
                $hasEc = $true
            } catch {
                $hasEc = $false
            }
            if ($name -eq 'src') { $folderExpandOk = $hasEc }
            if ($name -eq 'hello.txt') { $fileExpandOk = (-not $hasEc) }
        }
        if (-not [string]::IsNullOrEmpty($name) -and $name -match '[\u4e00-\u9fff]' -and $name -ne '简体中文') {
            $cjkLeaks.Add($name)
        }
    }

    return [pscustomobject]@{
        ElapsedMs      = [int]$sw.ElapsedMilliseconds
        NodeCount      = $all.Count
        AnonButtons    = $anonButtons
        FolderExpandOk = $folderExpandOk
        FileExpandOk   = $fileExpandOk
        EnUsCjkLeaks   = @($cjkLeaks)
    }
}

function Find-TokenByRegex {
    param(
        [Parameter(Mandatory)]$Snapshot,
        [Parameter(Mandatory)][string]$Pattern
    )
    if ($null -eq $Snapshot.PSObject.Properties['tree_markdown']) { return $null }
    $line = ($Snapshot.tree_markdown -split "`n" | Where-Object { $_ -match $Pattern } | Select-Object -First 1)
    if ($null -eq $line) { return $null }
    if ($line -match '\[(\d+)\]') {
        return "$($Snapshot.snapshot_id):$($Matches[1])"
    }
    return $null
}
