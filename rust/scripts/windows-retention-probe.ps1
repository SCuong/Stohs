param(
    [Parameter(Mandatory)][string]$PackageDir, [string]$CandidateExe, [switch]$Combined, [string]$Umdh,
    [string]$KeepRunningForClientProbe, [switch]$CollectAutomationReferences, [switch]$FullSoak,
    [string]$ObserveAfterFullSoak
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Run on the disposable Windows Actions desktop in STA mode.'
}
$id = Get-Content -LiteralPath (Join-Path $PackageDir 'build-identity.json') -Raw | ConvertFrom-Json
$package = Join-Path $PackageDir $id.Package
if ($id.Commit -ne 'c8212a089cb278bfd5b4db97d17ee2952d235b54' -or
    (Get-FileHash -LiteralPath $package).Hash -ne $id.PackageSha256) { throw 'Wrong baseline package.' }
$harness = Join-Path $PSScriptRoot 'windows-bench-and-smoke.ps1'
$tokens = $null
$errorsFound = $null
$syntax = [Management.Automation.Language.Parser]::ParseFile($harness, [ref]$tokens, [ref]$errorsFound)
if ($errorsFound) { throw 'The source harness could not be parsed.' }
$source = Get-Content -LiteralPath $harness -Raw
$start = $source.IndexOf('Add-Type -AssemblyName UIAutomationClient')
$end = $source.IndexOf('$checks = New-Object')
if ($start -lt 0 -or $end -le $start) { throw 'Could not load the verified Win32 test fixtures.' }
. ([scriptblock]::Create($source.Substring($start, $end - $start)))
$names = 'Find-WindowByPidAndTitle', 'Invoke-UiaByName', 'Show-UiaScrollItem', 'Click-OwnedUiaControl', 'Set-SentinelClipboard',
    'Get-MetricsSnapshot', 'Launch-StohsAndWaitReady', 'Stop-StohsInstance', 'Invoke-RegionCaptureCycle',
    'Read-EditorClipboardImage', 'Undo-EditorEditAndClose', 'Write-SoakSample'
foreach ($name in $names) {
    $definition = $syntax.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -ceq $name }, $false)
    if (-not $definition) { throw "Fixture unavailable: $name" }
    . ([scriptblock]::Create($definition.Extent.Text))
}

if ($ObserveAfterFullSoak) {
    $target = Get-Content -LiteralPath $ObserveAfterFullSoak -Raw | ConvertFrom-Json
    $process = Get-Process -Id $target.Id
    if ($process.Path -ne $target.Exe -or (Get-FileHash -LiteralPath $target.Exe).Hash -ne $id.ExeSha256) {
        throw 'The live process and executable must match the verified candidate.'
    }
    $stagedExe = $target.Exe
    $WorkRoot = $target.Root
    $path = Join-Path $target.Evidence 'Combined.csv'
    try {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        for ($i = 0; $i -le 30; $i++) {
            if ($i -gt 0) { Start-Sleep -Seconds 60 }
            Write-SoakSample $process 'IdleAfterClientExit' ($target.ElapsedSeconds + [int]$clock.Elapsed.TotalSeconds) 200 $path
        }
        $rows = Import-Csv -LiteralPath $path
        $initial = @($rows | Where-Object Phase -eq 'IdleBefore')
        $after = @($rows | Where-Object Phase -eq 'IdleAfterClientExit')
        $median = {
            param($samples, $field)
            $numbers = @($samples | ForEach-Object { [double]$_.$field } | Sort-Object)
            $numbers[[int][Math]::Floor($numbers.Count / 2)]
        }
        $privateBefore = & $median $initial 'PrivateMB'
        $privateGrowth = (& $median $after 'PrivateMB') - $privateBefore
        $gdiGrowth = (& $median $after 'GdiObjects') - (& $median $initial 'GdiObjects')
        $userGrowth = (& $median $after 'UserObjects') - (& $median $initial 'UserObjects')
        $cycleCount = @($rows | Where-Object Phase -eq 'Active').Count
        $clean = Stop-StohsInstance $process
        $pass = $initial.Count -eq 31 -and $after.Count -eq 31 -and $cycleCount -eq 200 -and
            $target.LoadSeconds -ge 7200 -and $privateGrowth -le [Math]::Max(32, $privateBefore * 0.15) -and
            $gdiGrowth -le 5 -and $userGrowth -le 5 -and $clean
        [ordered]@{ Pass=$pass; BuildCommit=$id.Commit; ExeSha256=$id.ExeSha256; Cycles=$cycleCount;
            LoadSeconds=$target.LoadSeconds; PrivateBaselineMiB=$privateBefore; PrivateGrowthMiB=$privateGrowth;
            GdiGrowth=$gdiGrowth; UserGrowth=$userGrowth; CleanExit=$clean } | ConvertTo-Json |
            Set-Content -LiteralPath (Join-Path $target.Evidence 'full-soak-result.json')
        if (-not $pass) { throw 'The full Windows soak did not meet the resource and stability criteria.' }
    } finally {
        if (-not $process.HasExited -and -not (Stop-StohsInstance $process)) { $process.Kill() }
    }
    exit 0
}
if ($FullSoak -and (-not $KeepRunningForClientProbe -or -not $Combined -or $CandidateExe)) {
    throw 'The full soak requires the exact packaged executable and a separate observer.'
}

$variant = if ($Umdh) { 'allocation-stacks' } else { 'allocation-counters' }
$OutDir = (New-Item -ItemType Directory -Force "retention-evidence/$variant").FullName
$expectedExeHash = $id.ExeSha256
if ($CandidateExe) {
    $CandidateExe = (Resolve-Path -LiteralPath $CandidateExe).Path
    $expectedExeHash = (Get-FileHash -LiteralPath $CandidateExe).Hash
}
[ordered]@{ SourceCommit = $(if ($CandidateExe) { $env:GITHUB_SHA } else { $id.Commit }); ProbeCommit = $env:GITHUB_SHA; ExeSha256 = $expectedExeHash } | ConvertTo-Json |
    Set-Content -LiteralPath (Join-Path $OutDir 'identity.json')
$scenarios = if ($Combined) { 'Combined' } else { 'CaptureWithoutCopy', 'EditorPaintOnly', 'EditorCopyOnly', 'EditorEditOnly' }
$cycles = if ($KeepRunningForClientProbe -or $CollectAutomationReferences) { 200 } else { 60 }
foreach ($scenario in $scenarios) {
    $WorkRoot = Join-Path $env:RUNNER_TEMP "$variant-$scenario"
    Expand-Archive -LiteralPath $package -DestinationPath $WorkRoot
    $stagedExe = Join-Path $WorkRoot 'Stohs.exe'
    if ($CandidateExe) { Copy-Item -LiteralPath $CandidateExe -Destination $stagedExe }
    if ((Get-FileHash -LiteralPath $stagedExe).Hash -ne $expectedExeHash) { throw 'Wrong executable.' }
    $mainTitle = 'Stohs ' + $id.Version
    $profile = (New-Item -ItemType Directory (Join-Path $WorkRoot 'Stohs-Rust')).FullName
    $settings = @{ Language = 'English'; DefaultTaskSettings = @{ AfterCaptureJob = 'None'; GeneralSettings = @{
        ShowToastNotificationAfterTaskCompleted = $false; PlaySoundAfterAction = $false
    } } }
    if ($Combined) {
        $settings.DefaultTaskSettings.AfterCaptureJob = 'CopyImageToClipboard'
        $settings.DefaultTaskSettings.GeneralSettings.ShowToastNotificationAfterTaskCompleted = $true
    }
    $settings | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding Ascii
    $fixture = Join-Path $WorkRoot 'synthetic.png'
    $bitmap = [Drawing.Bitmap]::new(64,48)
    try { $bitmap.Save($fixture,[Drawing.Imaging.ImageFormat]::Png) } finally { $bitmap.Dispose() }
    $data = Join-Path $OutDir "$scenario.csv"
    if ($CandidateExe -and $Combined) {
        $env:STOHS_RETENTION_HEAP_LOG = Join-Path $OutDir 'process-heap.csv'
    }
    $instance = Launch-StohsAndWaitReady @('-NoHotkeys')
    $process = $instance.Process
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $observeClientExit = $false
    try {
        if ($Umdh) {
            $heapBefore = Join-Path $WorkRoot 'heap-before.txt'
            $umdhError = Join-Path $WorkRoot 'umdh-error.txt'
            $umdhOutput = Join-Path $WorkRoot 'umdh-output.txt'
            $start = Start-Process -FilePath $Umdh -ArgumentList "-p:$($process.Id)",('"-f:' + $heapBefore + '"') `
                -RedirectStandardError $umdhError -RedirectStandardOutput $umdhOutput -WindowStyle Hidden -PassThru -Wait
            if ($start.ExitCode -or -not (Test-Path -LiteralPath $heapBefore) -or
                -not (Select-String -LiteralPath $heapBefore -Pattern 'BackTrace[0-9a-fA-F]+' -Quiet)) {
                throw 'UMDH did not capture allocation stacks on this Windows image.'
            }
        }
        if ($env:STOHS_RETENTION_HEAP_LOG) {
            $request = Start-Process -FilePath $stagedExe -WorkingDirectory $WorkRoot -ArgumentList '-OpenMainWindow' -PassThru
            $null = $request.WaitForExit(4000)
        }
        if ($FullSoak) {
            for ($i = 0; $i -le 30; $i++) {
                if ($i -gt 0) { Start-Sleep -Seconds 60 }
                Write-SoakSample $process 'IdleBefore' ([int]$clock.Elapsed.TotalSeconds) 0 $data
            }
        } else {
            Write-SoakSample $process 'IdleBefore' 0 0 $data
        }
        $load = [Diagnostics.Stopwatch]::StartNew()
        for ($i = 1; $i -le $cycles; $i++) {
            if ($FullSoak) {
                $due = 36 * ($i - 1)
                while ($load.Elapsed.TotalSeconds -lt $due) {
                    Start-Sleep -Milliseconds ([int][Math]::Max(0, [Math]::Ceiling(1000 * ($due - $load.Elapsed.TotalSeconds))))
                }
            }
            if ($scenario -eq 'CaptureWithoutCopy' -or $Combined) {
                $capture = Invoke-RegionCaptureCycle $process.Id 'ProbeCapture' $false $false
                if (-not $capture.Closed -or $capture.ClipboardChanged -ne [bool]$Combined -or
                    ($Combined -and $capture.ImgSize -ne '301x201')) { throw 'The probe capture did not finish as configured.' }
                $cancel = Invoke-RegionCaptureCycle $process.Id 'ProbeCancel' $false $true
                if (-not $cancel.Closed -or $cancel.ClipboardChanged) { throw 'The probe cancellation did not finish.' }
            }
            if ($scenario -ne 'CaptureWithoutCopy') {
                $request = Start-Process -FilePath $stagedExe -WorkingDirectory $WorkRoot -ArgumentList '-ImageEditor',('"' + $fixture + '"') -PassThru
                $null = $request.WaitForExit(4000)
                $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 8000
                if (-not $editor) { throw 'The probe editor did not open.' }
                $tree = [System.Windows.Automation.TreeScope]::Descendants
                $copyName = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::NameProperty, 'Copy image')
                $copy = $null
                for ($attempt = 0; $attempt -lt 40 -and -not $copy; $attempt++) {
                    $copy = $editor.FindFirst($tree, $copyName)
                    if (-not $copy) { Start-Sleep -Milliseconds 50 }
                }
                if (-not $copy) { throw 'The editor did not render the toolbar.' }
                if ($scenario -eq 'EditorEditOnly' -or $Combined) {
                    if (-not (Click-OwnedUiaControl $editor 'Beautify')) { throw 'Beautify is unavailable.' }
                    if ($Combined) {
                        $edited = Read-EditorClipboardImage $editor
                        try {
                            if ($edited.Width -ne 144 -or $edited.Height -ne 128) { throw 'The edited image had the wrong size.' }
                        } finally { $edited.Dispose() }
                    } else { Start-Sleep -Milliseconds 120 }
                    Undo-EditorEditAndClose $editor
                } else {
                    if ($scenario -eq 'EditorCopyOnly') {
                        $copied = Read-EditorClipboardImage $editor
                        try {
                            if ($copied.Width -ne 64 -or $copied.Height -ne 48) { throw 'The copied image had the wrong size.' }
                        } finally { $copied.Dispose() }
                    }
                    $handle = [IntPtr]$editor.Current.NativeWindowHandle
                    if (-not [StohsVerifyNative]::PostMessage($handle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'Close is unavailable.' }
                    for ($attempt = 0; $attempt -lt 50 -and [StohsVerifyNative]::IsWindowVisible($handle); $attempt++) {
                        Start-Sleep -Milliseconds 100
                    }
                    if ([StohsVerifyNative]::IsWindowVisible($handle)) { throw 'The probe editor did not close.' }
                }
            }
            Write-SoakSample $process 'Active' ([int]$clock.Elapsed.TotalSeconds) $i $data
            if ($FullSoak -and $i % 20 -eq 0) { Write-Host "Soak completed $i/$cycles cycles" }
        }
        if ($FullSoak) {
            while ($load.Elapsed.TotalSeconds -lt 7200) {
                Start-Sleep -Milliseconds ([int][Math]::Max(0, [Math]::Ceiling([Math]::Min(60000, 1000 * (7200 - $load.Elapsed.TotalSeconds)))))
            }
        }
        $load.Stop()
        if ($scenario -eq 'CaptureWithoutCopy' -or $Combined) {
            $cleared = $false
            for ($attempt = 0; $attempt -lt 25 -and -not $cleared; $attempt++) {
                $cleared = Click-OwnedUiaControl $instance.Window 'Clear session'
                if (-not $cleared) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $cleared) { throw 'Could not clear recent previews.' }
        }
        if ($FullSoak) {
            Write-SoakSample $process 'BeforeClientExit' ([int]$clock.Elapsed.TotalSeconds) $cycles $data
            @{ Id=$process.Id; Exe=$stagedExe; Root=$WorkRoot; Evidence=$OutDir;
                ElapsedSeconds=[int]$clock.Elapsed.TotalSeconds; LoadSeconds=[int]$load.Elapsed.TotalSeconds } |
                ConvertTo-Json | Set-Content -LiteralPath $KeepRunningForClientProbe
            $observeClientExit = $true
            return
        }
        for ($i = 0; $i -le 6; $i++) {
            Write-SoakSample $process 'IdleAfter' ([int]$clock.Elapsed.TotalSeconds) $cycles $data
            if ($i -lt 6) { Start-Sleep -Seconds 10 }
        }
        if ($CollectAutomationReferences) {
            $editor = $null
            $copy = $null
            [GC]::Collect()
            [GC]::WaitForPendingFinalizers()
            [GC]::Collect()
            for ($i = 0; $i -le 6; $i++) {
                Write-SoakSample $process 'AfterClientCollection' ([int]$clock.Elapsed.TotalSeconds) $cycles $data
                if ($i -lt 6) { Start-Sleep -Seconds 10 }
            }
        }
        if ($Umdh) {
            $heapAfter = Join-Path $WorkRoot 'heap-after.txt'
            $finish = Start-Process -FilePath $Umdh -ArgumentList "-p:$($process.Id)",('"-f:' + $heapAfter + '"') `
                -RedirectStandardError $umdhError -RedirectStandardOutput $umdhOutput -WindowStyle Hidden -PassThru -Wait
            if ($finish.ExitCode -or -not (Test-Path -LiteralPath $heapAfter)) { throw 'UMDH did not capture the final snapshot.' }
            $comparison = Join-Path $WorkRoot 'heap-comparison.txt'
            $diff = Start-Process -FilePath $Umdh -ArgumentList '-d','-v',('"' + $heapBefore + '"'),('"' + $heapAfter + '"') `
                -RedirectStandardError $umdhError -RedirectStandardOutput $comparison -WindowStyle Hidden -PassThru -Wait
            if ($diff.ExitCode) { throw 'UMDH could not compare the snapshots.' }
            $groups = (Get-Content -LiteralPath $comparison -Raw) -split '(?m)(?=^\s*\+\s*\d+\s+\()'
            $summary = foreach ($group in $groups) {
                if ($group -notmatch '^\s*\+\s*(\d+)\s+\(') { continue }
                $bytes = [long]$Matches[1]
                $frames = @($group -split '\r?\n' | Where-Object { $_ -match '^\s*[\w.\-]+![^\\/]+$' } | ForEach-Object { $_.Trim() })
                if ($frames.Count) { [pscustomobject]@{ Bytes = $bytes; Frames = $frames } }
            }
            if (-not $summary) { throw 'UMDH produced no named growth stacks.' }
            @($summary | Sort-Object Bytes -Descending | Select-Object -First 30) | ConvertTo-Json -Depth 4 |
                Set-Content -LiteralPath (Join-Path $OutDir 'growing-stacks.json')
        }
        if ($env:STOHS_RETENTION_HEAP_LOG) {
            $request = Start-Process -FilePath $stagedExe -WorkingDirectory $WorkRoot -ArgumentList '-OpenMainWindow' -PassThru
            $null = $request.WaitForExit(4000)
            $complete = $false
            for ($attempt = 0; $attempt -lt 30 -and -not $complete; $attempt++) {
                $phases = @(Get-Content -LiteralPath $env:STOHS_RETENTION_HEAP_LOG)
                $complete = @($phases -match '^activate,').Count -ge 2 -and @($phases -match '^(before|after)-clear,').Count -eq 2
                if (-not $complete) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $complete) { throw 'The required heap samples are missing.' }
            $heap = ConvertFrom-Csv -InputObject $phases -Header Phase,Busy,Committed,Entries,Complete,RustBytes
            $before = $heap | Where-Object Phase -eq 'before-clear'
            $after = $heap | Where-Object Phase -eq 'after-clear'
            if (@($heap | Where-Object Complete -ne 'true').Count -or
                [long]$before.RustBytes - [long]$after.RustBytes -lt 4MB) {
                throw 'The instrumentation did not observe release of the captured thumbnails.'
            }
        }
        $points = Import-Csv -LiteralPath $data | Where-Object { $_.Phase -ne 'Active' -or [int]$_.Cycle -in 1, 20, 40, 60, 100, 150, 200 }
        Write-Output $scenario
        $points | Select-Object Phase,Cycle,PrivateMB,WorkingSetMB,GdiObjects,UserObjects | Format-Table -AutoSize
        if ($KeepRunningForClientProbe) {
            @{ Id = $process.Id; Exe = $stagedExe; Root = $WorkRoot } | ConvertTo-Json |
                Set-Content -LiteralPath $KeepRunningForClientProbe
            $observeClientExit = $true
        }
    } finally {
        if (-not $observeClientExit -and -not $process.HasExited -and -not (Stop-StohsInstance $process)) { $process.Kill() }
    }
}
