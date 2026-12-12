# Run only inside the disposable hosted Windows job, never on a personal desktop.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use the Compare portable releases workflow on a GitHub-hosted runner.'
}
$root = Join-Path $env:RUNNER_TEMP 'portable-comparison'
New-Item -ItemType Directory -Path $root | Out-Null
$apps = @{
    Stohs = @{
        Url = 'https://github.com/SCuong/Stohs/releases/download/v0.1.0/Stohs-0.1.0-portable-x64.zip'
        Hash = 'cc8a8d01046fd3d134279d44fb14b6f1c1e943944efc7c7366fdd89509887c55'
    }
    ShareX = @{
        Url = 'https://github.com/ShareX/ShareX/releases/download/v22.5.0/ShareX-22.5.0-portable-x64.zip'
        Hash = '52c398b3fc544c5ee37530f6272f52913aec0ea1dc7666ee50de2ab78bf0df4e'
    }
}
foreach ($name in $apps.Keys) {
    $zip = Join-Path $root "$name.zip"
    curl.exe --fail --silent --show-error --location --retry 2 --output $zip $apps[$name].Url
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $zip).Hash -ne $apps[$name].Hash) {
        throw "$name archive download or SHA-256 verification failed"
    }
    $dest = New-Item -ItemType Directory -Path (Join-Path $root $name)
    tar.exe -xf $zip -C $dest.FullName
    if ($LASTEXITCODE -ne 0) { throw "Could not extract $name" }
    $exe = @(Get-ChildItem -LiteralPath $dest.FullName -Recurse -File -Filter "$name.exe")
    if ($exe.Count -ne 1) { throw "Expected one $name executable" }
    $apps[$name].Exe = $exe[0].FullName
    $bytes = (Get-ChildItem $dest.FullName -File -Recurse | Measure-Object Length -Sum).Sum
    Write-Host "$name ZIP bytes=$((Get-Item $zip).Length) unpacked bytes=$bytes"
}

# Match the two flags ShareX saves when its welcome screen closes.
# Both applications must reach their main window before measured runs.
$shareDir = Split-Path $apps.ShareX.Exe
if (!(Test-Path (Join-Path $shareDir 'Portable'))) { throw 'Expected portable ShareX' }
$profileDir = New-Item -ItemType Directory -Path (Join-Path $shareDir 'ShareX') -Force
'{"ShowStartScreen":false,"ShowIconPackPrompt":false}' |
    Set-Content -LiteralPath (Join-Path $profileDir.FullName 'ApplicationConfig.json') -Encoding Ascii

function Measure-Launch([string]$Name, [int]$Round) {
    $exe = $apps[$Name].Exe
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -PassThru
    try {
        do {
            $process.Refresh()
            if ($process.HasExited) { throw "$Name exited before its window appeared" }
            if ($timer.Elapsed.TotalSeconds -gt 20) {
                throw "No $Name main window. Last title: $($process.MainWindowTitle)"
            }
            if ($process.MainWindowHandle -ne 0 -and $process.MainWindowTitle -like "$Name*") { break }
            Start-Sleep -Milliseconds 10
        } while ($true)
        $elapsed = $timer.ElapsedMilliseconds
        $handle = $process.MainWindowHandle
        Start-Sleep -Seconds 5
        $process.Refresh()
        if ($process.HasExited -or $process.MainWindowHandle -ne $handle -or !$process.Responding) {
            throw "$Name window did not remain responsive"
        }
        $row = [pscustomobject]@{
            App = $Name
            Round = $Round
            WindowMs = $elapsed
            PrivateMiB = [math]::Round($process.PrivateMemorySize64 / 1MB, 2)
            WorkingSetMiB = [math]::Round($process.WorkingSet64 / 1MB, 2)
        }
        # Use each application's own exit command so it can flush the profile.
        if (!$process.HasExited) {
            $exitApp = Start-Process -FilePath $exe -ArgumentList "-Exit$Name" -WorkingDirectory (Split-Path $exe) -PassThru
            if (!$exitApp.WaitForExit(10000) -or !$process.WaitForExit(10000)) {
                throw "$Name did not exit cleanly"
            }
            $exitApp.Dispose()
        }
        $row
    } finally {
        $process.Dispose()
    }
}

Write-Host "Image=$env:ImageVersion logical processors=$env:NUMBER_OF_PROCESSORS"
$results = foreach ($round in 0..6) {
    $order = if ($round % 2) { 'ShareX', 'Stohs' } else { 'Stohs', 'ShareX' }
    foreach ($name in $order) {
        $row = Measure-Launch $name $round
        Write-Host ($row | ConvertTo-Json -Compress)
        if ($round -gt 0) { $row }
    }
}
foreach ($name in $apps.Keys) {
    foreach ($metric in 'WindowMs', 'PrivateMiB', 'WorkingSetMiB') {
        $values = @($results | Where-Object App -eq $name | ForEach-Object { $_.$metric } | Sort-Object)
        $median = ($values[2] + $values[3]) / 2
        Write-Host "$name $metric median=$median range=$($values[0])..$($values[5])"
    }
}
