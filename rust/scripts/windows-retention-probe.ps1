param([Parameter(Mandatory)][string]$PackageDir, [string]$CandidateExe)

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

$OutDir = (New-Item -ItemType Directory -Force 'retention-evidence').FullName
$expectedExeHash = $id.ExeSha256
if ($CandidateExe) {
    $CandidateExe = (Resolve-Path -LiteralPath $CandidateExe).Path
    $expectedExeHash = (Get-FileHash -LiteralPath $CandidateExe).Hash
}
[ordered]@{ SourceCommit = $env:GITHUB_SHA; ExeSha256 = $expectedExeHash } | ConvertTo-Json |
    Set-Content -LiteralPath (Join-Path $OutDir 'identity.json')
foreach ($scenario in 'CaptureWithoutCopy', 'EditorPaintOnly', 'EditorCopyOnly', 'EditorEditOnly') {
    $WorkRoot = Join-Path $env:RUNNER_TEMP $scenario
    Expand-Archive -LiteralPath $package -DestinationPath $WorkRoot
    $stagedExe = Join-Path $WorkRoot 'Stohs.exe'
    if ($CandidateExe) { Copy-Item -LiteralPath $CandidateExe -Destination $stagedExe }
    if ((Get-FileHash -LiteralPath $stagedExe).Hash -ne $expectedExeHash) { throw 'Wrong executable.' }
    $mainTitle = 'Stohs ' + $id.Version
    $profile = (New-Item -ItemType Directory (Join-Path $WorkRoot 'Stohs-Rust')).FullName
    '{"Language":"English","DefaultTaskSettings":{"AfterCaptureJob":"None","GeneralSettings":{"ShowToastNotificationAfterTaskCompleted":false,"PlaySoundAfterAction":false}}}' |
        Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding Ascii
    $fixture = Join-Path $WorkRoot 'synthetic.png'
    $bitmap = [Drawing.Bitmap]::new(64,48)
    try { $bitmap.Save($fixture,[Drawing.Imaging.ImageFormat]::Png) } finally { $bitmap.Dispose() }
    $data = Join-Path $OutDir "$scenario.csv"
    $instance = Launch-StohsAndWaitReady @('-NoHotkeys')
    $process = $instance.Process
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        Write-SoakSample $process 'IdleBefore' 0 0 $data
        for ($i = 1; $i -le 60; $i++) {
            if ($scenario -eq 'CaptureWithoutCopy') {
                $capture = Invoke-RegionCaptureCycle $process.Id 'ProbeCapture' $false $false
                if (-not $capture.Closed -or $capture.ClipboardChanged) { throw 'The probe capture did not finish without copying.' }
                $cancel = Invoke-RegionCaptureCycle $process.Id 'ProbeCancel' $false $true
                if (-not $cancel.Closed -or $cancel.ClipboardChanged) { throw 'The probe cancellation did not finish.' }
            } else {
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
                if ($scenario -eq 'EditorEditOnly') {
                    if (-not (Click-OwnedUiaControl $editor 'Beautify')) { throw 'Beautify is unavailable.' }
                    Start-Sleep -Milliseconds 120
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
        }
        if ($scenario -eq 'CaptureWithoutCopy' -and -not (Click-OwnedUiaControl $instance.Window 'Clear session')) { throw 'Could not clear recent previews.' }
        for ($i = 0; $i -le 6; $i++) {
            Write-SoakSample $process 'IdleAfter' ([int]$clock.Elapsed.TotalSeconds) 60 $data
            if ($i -lt 6) { Start-Sleep -Seconds 10 }
        }
        $points = Import-Csv -LiteralPath $data | Where-Object { $_.Phase -ne 'Active' -or [int]$_.Cycle -in 1, 20, 40, 60 }
        Write-Output $scenario
        $points | Select-Object Phase,Cycle,PrivateMB,WorkingSetMB,GdiObjects,UserObjects | Format-Table -AutoSize
    } finally {
        if (-not $process.HasExited -and -not (Stop-StohsInstance $process)) { $process.Kill() }
    }
}
