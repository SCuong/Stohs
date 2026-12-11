param([Parameter(Mandatory)][string]$PackageDir, [ValidateRange(1,12)][int]$RecordingAttempts = 1)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Run on the disposable Windows Actions desktop in STA mode.'
}
$manifest = Get-Content -LiteralPath (Join-Path $PackageDir 'build-identity.json') -Raw | ConvertFrom-Json
$package = Join-Path $PackageDir $manifest.Package
if ($manifest.Commit -ne 'c8212a089cb278bfd5b4db97d17ee2952d235b54' -or
    (Get-FileHash -LiteralPath $package).Hash -ne $manifest.PackageSha256) { throw 'Wrong baseline package.' }
$packageRoot = Join-Path $env:RUNNER_TEMP 'mp4-baseline'
Expand-Archive -LiteralPath $package -DestinationPath $packageRoot
$stagedExe = Join-Path $packageRoot 'Stohs.exe'
if ((Get-FileHash -LiteralPath $stagedExe).Hash -ne $manifest.ExeSha256) { throw 'Wrong executable.' }

$harness = Join-Path $PSScriptRoot 'windows-bench-and-smoke.ps1'
$source = Get-Content -LiteralPath $harness -Raw
$start = $source.IndexOf('Add-Type -AssemblyName UIAutomationClient')
$end = $source.IndexOf('$checks = New-Object')
if ($start -lt 0 -or $end -le $start) { throw 'Could not load the Win32 test fixtures.' }
. ([scriptblock]::Create($source.Substring($start, $end - $start)))
$tokens = $null
$errorsFound = $null
$syntax = [Management.Automation.Language.Parser]::ParseInput($source, [ref]$tokens, [ref]$errorsFound)
if ($errorsFound) { throw 'The source harness could not be parsed.' }
$names = 'Add-Check', 'Find-WindowByPidAndTitle', 'Invoke-UiaByName', 'Dump-UiaDescendants',
    'Show-UiaScrollItem', 'Click-OwnedUiaControl', 'Set-SentinelClipboard', 'Test-CaptureViewport'
foreach ($name in $names) {
    $definition = $syntax.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -ceq $name }, $false)
    if (-not $definition) { throw "Fixture unavailable: $name" }
    . ([scriptblock]::Create($definition.Extent.Text))
}

$checks = New-Object Collections.ArrayList
$normalOut = @(for ($round = 1; $round -le $RecordingAttempts; $round++) {
    $OutDir = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP "mp4-normal-$round-evidence")).FullName
    $WorkRoot = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP "mp4-normal-$round-work")).FullName
    $OutDir
    Test-CaptureViewport GifCountdownAbort
    Test-CaptureViewport Mp4Recording
    if ($checks[-1].Status -ne 'PASS' -or $checks[-2].Status -ne 'PASS') { break }
})
$normalChecks = @($checks)

# The second fixture proves whether video commits with no reliance on the UIA readiness check.
$body = $definition.Extent.Text
$fixedBody = $body.Replace('ScreenRecordShowBar=$true', 'ScreenRecordShowBar=$true; ScreenRecordFixedDuration=$true; ScreenRecordDuration=2.0')
$fixedBody = $fixedBody.Replace('if ($Name -ne ''GifCountdownAbort'') {', 'if ($false) {')
$fixedBody = $fixedBody -replace '(?m)^ +\$stop = Start-Process [^\r\n]+\r?\n +\$null = \$stop\.WaitForExit\(3500\)', ''
if ($fixedBody -notmatch 'ScreenRecordFixedDuration=\$true' -or $fixedBody -notmatch 'if \(\$false\) \{' -or
    $fixedBody -match '\$stop\.WaitForExit\(3500\)') { throw 'Could not prepare the fixed-duration fixture.' }
. ([scriptblock]::Create($fixedBody))
$OutDir = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP 'mp4-fixed-evidence')).FullName
$WorkRoot = (New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP 'mp4-fixed-work')).FullName
Test-CaptureViewport Mp4Recording

$evidence = (New-Item -ItemType Directory 'mp4-evidence').FullName
[ordered]@{
    BuildCommit = $manifest.Commit
    ExeSha256 = $manifest.ExeSha256
    NormalChecks = $normalChecks
    FixedDuration = $checks[-1]
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $evidence 'result.json')
foreach ($dir in @($normalOut) + $OutDir) {
    $bucket = Split-Path $dir -Leaf
    Get-ChildItem -LiteralPath $dir -Filter 'Mp4Recording-start-*.txt' -File | ForEach-Object {
        (Get-Content -LiteralPath $_.FullName -Raw).Replace($env:RUNNER_TEMP,'<runner-temp>') |
            Set-Content -LiteralPath (Join-Path $evidence "$bucket-$($_.Name)")
    }
}
if ($normalChecks.Count -ne 2 * $RecordingAttempts -or @($checks | Where-Object Status -ne 'PASS').Count) { exit 1 }
