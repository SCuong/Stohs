param([Parameter(Mandatory=$true)][string]$Exe,[Parameter(Mandatory=$true)][string]$EvidenceRoot)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows') { throw 'Disposable GitHub Windows runner required' }
$testRoot = Split-Path -Parent $Exe
$records = New-Object 'System.Collections.Generic.List[object]'
$config = [ordered]@{
    ApplicationVersion='22.2.0.0'; Language='English'; ShowTray=$false; SilentRun=$false
    DisableHotkeys=$true; ShowStartScreen=$false; TaskbarProgressEnabled=$false
    AutoCheckUpdate=$false; DefaultTaskSettings=@{AfterCaptureJob='CopyImageToClipboard, SaveImageToFile'}
}
function Invoke-ProfileCase([string]$caseName,[string]$folder,[string]$argument) {
    if (Test-Path -LiteralPath $folder) { throw "Expected a fresh test profile at $folder" }
    $null = New-Item -ItemType Directory -Path $folder
    $cfgPath = Join-Path $folder 'ApplicationConfig.json'
    $inputPath = Join-Path $EvidenceRoot "$caseName-input.json"
    [IO.File]::WriteAllText($cfgPath, ($config | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
    Copy-Item -LiteralPath $cfgPath -Destination $inputPath
    $before = (Get-FileHash -LiteralPath $cfgPath).Hash
    $proc=$null
    $outcome = [ordered]@{ Case=$caseName; Argument=$argument; Profile=$folder; Close=''; InitialHwnd=0; Started=$false }
    try {
        $proc=Start-Process -FilePath $Exe -ArgumentList @($argument,'-NoHotkeys') -WorkingDirectory $testRoot -PassThru
        for ($i=0; $i -lt 200; $i++) {
            $proc.Refresh()
            if ($proc.HasExited) { throw "Exit before HWND (code $($proc.ExitCode))" }
            if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
                $outcome.InitialHwnd=$proc.MainWindowHandle.ToInt64()
                $outcome.Started=$true
                break
            }
            Start-Sleep -Milliseconds 50
        }
        if (-not $outcome.Started) { throw 'Main HWND did not appear' }
        if ($caseName -eq 'portable') {
            $null = $proc.CloseMainWindow()
            if ($proc.WaitForExit(4000)) { $outcome.Close='WM_CLOSE'; return }
        }
        $forwarder=Start-Process -FilePath $Exe -ArgumentList '-ExitStohs' -WorkingDirectory $testRoot -PassThru
        $outcome.ForwarderExited=$forwarder.WaitForExit(4000)
        if ($proc.WaitForExit(6000)) { $outcome.Close='ExitStohs' }
    } catch {
        $outcome.Error=$_.Exception.Message
    } finally {
        if ($proc -and -not $proc.HasExited) {
            $outcome.Close='forced'
            Stop-Process -Id $proc.Id -Force
            $null = $proc.WaitForExit(4000)
        }
        if ($proc -and $proc.HasExited) { $outcome.ExitCode=$proc.ExitCode }
        $outcome.Files=@(Get-ChildItem -LiteralPath $folder -Recurse -File | ForEach-Object { $_.FullName.Substring($folder.Length+1) } | Sort-Object)
        $outcome.ApplicationConfigChanged=($before -ne (Get-FileHash -LiteralPath $cfgPath).Hash)
        $actual=Get-Content -LiteralPath $cfgPath -Raw | ConvertFrom-Json
        $outcome.TaskbarProgressEnabledPresent=($null -ne $actual.PSObject.Properties['TaskbarProgressEnabled'])
        Copy-Item -LiteralPath $cfgPath -Destination (Join-Path $EvidenceRoot "$caseName-output.json")
        $records.Add([pscustomobject]$outcome)
        $records | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $EvidenceRoot 'profile-probe.json') -Encoding UTF8
    }
}
Invoke-ProfileCase 'portable' (Join-Path $testRoot 'Stohs') '-portable'
Invoke-ProfileCase 'sandbox' (Join-Path $env:USERPROFILE 'Documents/Stohs') '-sandbox'
