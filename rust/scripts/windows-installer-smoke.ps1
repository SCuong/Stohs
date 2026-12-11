param(
    [Parameter(Mandatory)][string]$Evidence,
    [Parameter(Mandatory)][string]$Extracted
)

$ErrorActionPreference = 'Stop'
$Evidence = (Resolve-Path -LiteralPath $Evidence).Path
$identity = Get-Content -LiteralPath (Join-Path $Evidence 'build-identity.json') -Raw | ConvertFrom-Json
$setup = Join-Path $Evidence $identity.Installer
$installDir = Join-Path $env:LOCALAPPDATA 'Programs/Stohs'
$exe = Join-Path $installDir 'Stohs.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Stohs.lnk'
$profile = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Stohs-Rust'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SCuong.Stohs_is1'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

if (-not $env:GITHUB_ACTIONS -or (Test-Path -LiteralPath $installDir, $shortcut, $profile, $uninstallKey) -contains $true -or
    (Get-ItemProperty -LiteralPath $runKey -Name Stohs -ErrorAction SilentlyContinue)) {
    throw 'Use a disposable Windows CI profile without an existing Stohs installation or sign-in entry.'
}

function Invoke-Setup([string]$Path, [string]$Log) {
    $arguments = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', ('/LOG="{0}"' -f (Join-Path $Evidence "$Log.log")))
    $proc = Start-Process -FilePath $Path -ArgumentList $arguments -PassThru
    if (-not $proc.WaitForExit(60000)) {
        $proc.Kill()
        throw "$Log did not exit within 60 seconds"
    }
    return $proc.ExitCode
}

function Assert-InstalledPackage {
    if ((Get-ItemProperty -LiteralPath $uninstallKey).DisplayVersion -ne $identity.Version) {
        throw 'Installer registration and executable version differ.'
    }
    $registeredLink = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    if ($registeredLink.TargetPath -ne $exe -or $registeredLink.WorkingDirectory -ne $installDir) {
        throw 'The Start menu shortcut does not open the installed executable.'
    }
    $files = Get-Content -LiteralPath (Join-Path $Evidence 'package-files.json') -Raw | ConvertFrom-Json
    foreach ($file in $files | Where-Object Path -ne 'Portable') {
        if ((Get-FileHash -LiteralPath (Join-Path $installDir $file.Path)).Hash -ne $file.SHA256) {
            throw "Installed file differs from the verified portable payload: $($file.Path)"
        }
    }
    if ((Test-Path -LiteralPath (Join-Path $installDir 'Portable')) -or
        -not (Test-Path -LiteralPath (Join-Path $installDir 'Notices/Inno-Setup-license.txt') -PathType Leaf)) {
        throw 'The installed package has the wrong profile mode or is missing the installer notice.'
    }
}

if ((Get-FileHash -LiteralPath $setup).Hash -ne $identity.InstallerSha256 -or
    (Get-FileHash -LiteralPath (Join-Path $Extracted 'Stohs.exe')).Hash -ne $identity.ExeSha256) {
    throw 'The installer or portable executable does not match the build identity.'
}
if ((Invoke-Setup $setup 'install-clean') -ne 0) { throw 'Clean install failed.' }
Assert-InstalledPackage
$uninstall = (Get-ItemProperty -LiteralPath $uninstallKey).QuietUninstallString.Split('"')[1]

$app = Start-Process -FilePath $exe -WorkingDirectory $installDir -ArgumentList '-NoHotkeys' -PassThru
try {
    for ($attempt = 0; $attempt -lt 120; $attempt++) {
        $app.Refresh()
        if ($app.HasExited -or $app.MainWindowTitle -eq "Stohs $($identity.Version)") { break }
        Start-Sleep -Milliseconds 100
    }
    if ($app.HasExited -or $app.MainWindowTitle -ne "Stohs $($identity.Version)" -or
        -not (Test-Path -LiteralPath (Join-Path $profile 'History.db') -PathType Leaf)) {
        throw 'The installed app did not open its window and normal user profile.'
    }
    if ((Invoke-Setup $setup 'upgrade-running') -eq 0 -or
        (Invoke-Setup $uninstall 'uninstall-running') -eq 0 -or $app.HasExited) {
        throw 'Setup or uninstall changed a running installation.'
    }
} finally {
    if (-not $app.HasExited) {
        $close = Start-Process -FilePath $exe -WorkingDirectory $installDir -ArgumentList '-ExitStohs' -PassThru
        $closed = $close.WaitForExit(4000) -and $app.WaitForExit(6000) -and $app.ExitCode -eq 0
        if (-not $app.HasExited) { $app.Kill() }
        if (-not $closed) { throw 'The installed app did not exit cleanly.' }
    }
}

$fixture = Join-Path $profile 'existing-capture.txt'
Set-Content -LiteralPath $fixture -Value 'Stohs installer smoke fixture'
$profileHash = (Get-FileHash -LiteralPath $fixture).Hash
if ((Invoke-Setup $setup 'install-in-place') -ne 0) { throw 'In-place install failed.' }
Assert-InstalledPackage
if (-not (Test-Path -LiteralPath $runKey)) { $null = New-Item -Path $runKey }
Set-ItemProperty -LiteralPath $runKey -Name Stohs -Value ('"' + $exe + '" -silent')
$uninstallCode = Invoke-Setup $uninstall 'uninstall'
# Inno's temporary uninstaller can finish cleanup after the original process exits.
for ($attempt = 0; $attempt -lt 40; $attempt++) {
    $exeExists = Test-Path -LiteralPath $exe
    $shortcutExists = Test-Path -LiteralPath $shortcut
    $registrationExists = Test-Path -LiteralPath $uninstallKey
    $signInEntryExists = $null -ne (Get-ItemProperty -LiteralPath $runKey -Name Stohs -ErrorAction SilentlyContinue)
    if ($uninstallCode -ne 0 -or -not ($exeExists -or $shortcutExists -or $registrationExists -or $signInEntryExists)) { break }
    Start-Sleep -Milliseconds 200
}
$profileRetained = (Test-Path -LiteralPath $fixture) -and (Get-FileHash -LiteralPath $fixture).Hash -eq $profileHash
if ($uninstallCode -ne 0 -or $exeExists -or $shortcutExists -or $registrationExists -or $signInEntryExists -or -not $profileRetained) {
    $uninstallLog = Join-Path $Evidence 'uninstall.log'
    if (Test-Path -LiteralPath $uninstallLog) { Get-Content -LiteralPath $uninstallLog -Tail 18 | Write-Host }
    throw "Uninstall failed (exit=$uninstallCode, executable=$exeExists, shortcut=$shortcutExists, registration=$registrationExists, sign-in=$signInEntryExists, data retained=$profileRetained)."
}

Write-Output 'Installer verified: per-user install, package bytes, shortcut, first launch, running-app guard, in-place install, clean exit, and data-preserving uninstall.'
