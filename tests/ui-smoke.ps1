param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [switch]$KeepRunning
)

$ErrorActionPreference = 'Stop'

if (-not $Exe) {
    $Exe = Join-Path $PSScriptRoot '..\Stohs\bin\Release\win-x64\Stohs.exe'
}
$Exe = (Resolve-Path $Exe).Path
if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\ui-smoke'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$captureScript = Join-Path $PSScriptRoot 'capture-window.ps1'
$process = $null
$logPath = $null
$startTime = Get-Date

function Get-ProcessWindows([int]$ProcessId) {
    $condition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
    return [Windows.Automation.AutomationElement]::RootElement.FindAll(
        [Windows.Automation.TreeScope]::Children, $condition)
}

function Wait-MainWindow([int]$ProcessId, [int]$TimeoutSeconds = 30) {
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $windows = Get-ProcessWindows $ProcessId
        $main = $windows | Where-Object { $_.Current.Name -like 'Stohs 22.*' } | Select-Object -First 1
        if ($main) { return $main }
        Start-Sleep -Milliseconds 250
    }
    throw 'Stohs main window did not appear.'
}

function Wait-AnyStohsWindow([int]$ProcessId, [int]$TimeoutSeconds = 30) {
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $windows = Get-ProcessWindows $ProcessId
        $window = $windows | Where-Object {
            $_.Current.Name -like 'Stohs 22.*' -or $_.Current.ClassName -eq 'StartScreenWindow'
        } | Select-Object -First 1
        if ($window) { return $window }
        Start-Sleep -Milliseconds 250
    }
    throw 'No Stohs window appeared.'
}

function Close-Window($Window) {
    try {
        $Window.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
    } catch {
        Write-Warning "Could not close window '$($Window.Current.Name)': $_"
    }
}

function Invoke-Text($Root, [string]$Name) {
    $condition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::NameProperty, $Name)
    $text = $Root.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
    if (-not $text) { throw "Text not found: $Name" }
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $element = $text
    while ($element -and $element.Current.ControlType.ProgrammaticName -notin @(
        'ControlType.Button', 'ControlType.MenuItem')) {
        $element = $walker.GetParent($element)
    }
    if (-not $element) { throw "No clickable ancestor for: $Name" }
    $element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Capture-StohsWindow([int]$ProcessId, [string]$TitleLike, [string]$Name) {
    $output = Join-Path $OutDir $Name
    & powershell -NoProfile -ExecutionPolicy Bypass -File $captureScript `
        -ProcessId $ProcessId -TitleLike $TitleLike -OutputPath $output | Out-Null
    if (-not (Test-Path $output)) { throw "Capture failed: $Name" }
    return $output
}

try {
    Write-Host "Launching $Exe -portable"
    $process = Start-Process -FilePath $Exe -ArgumentList '-portable' -PassThru
    $firstWindow = Wait-AnyStohsWindow $process.Id

    # Dismiss the first-run start screen if present.
    if ($firstWindow.Current.ClassName -eq 'StartScreenWindow') {
        Close-Window $firstWindow
        Start-Sleep -Seconds 2
    }

    $main = Wait-MainWindow $process.Id

    # Dismiss a hotkey registration warning if another app owns the hotkeys.
    $windows = Get-ProcessWindows $process.Id
    $message = $windows | Where-Object { $_.Current.ClassName -eq 'MessageBoxWindow' } | Select-Object -First 1
    if ($message) {
        $buttonCondition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::Button)
        $ok = $message.FindFirst([Windows.Automation.TreeScope]::Descendants, $buttonCondition)
        if ($ok) { $ok.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
        Start-Sleep -Seconds 2
        $main = Wait-MainWindow $process.Id
    }

    $mainCapture = Capture-StohsWindow $process.Id 'Stohs 22.*' '01-main.png'
    Write-Host "Captured $mainCapture"

    Invoke-Text $main 'Application settings...'
    Start-Sleep -Seconds 2
    Capture-StohsWindow $process.Id 'Stohs - Application settings' '02-application-settings.png' | Out-Null
    $settings = (Get-ProcessWindows $process.Id) | Where-Object { $_.Current.Name -eq 'Stohs - Application settings' } | Select-Object -First 1
    if ($settings) { Close-Window $settings }

    $main = Wait-MainWindow $process.Id
    Invoke-Text $main 'Task settings...'
    Start-Sleep -Seconds 2
    Capture-StohsWindow $process.Id 'Stohs - Task settings' '03-task-settings.png' | Out-Null
    $taskSettings = (Get-ProcessWindows $process.Id) | Where-Object { $_.Current.Name -eq 'Stohs - Task settings' } | Select-Object -First 1
    if ($taskSettings) { Close-Window $taskSettings }

    $main = Wait-MainWindow $process.Id
    Invoke-Text $main 'About...'
    Start-Sleep -Seconds 2
    Capture-StohsWindow $process.Id 'Stohs - About' '04-about.png' | Out-Null
    $about = (Get-ProcessWindows $process.Id) | Where-Object { $_.Current.Name -eq 'Stohs - About' } | Select-Object -First 1
    if ($about) { Close-Window $about }

    # Exercise the CLI capture path in the running single instance.
    $before = @(Get-ChildItem (Join-Path (Split-Path $Exe) 'Stohs\Screenshots') -Recurse -File -ErrorAction SilentlyContinue)
    & $Exe -portable -PrintScreen
    Start-Sleep -Seconds 5
    $after = @(Get-ChildItem (Join-Path (Split-Path $Exe) 'Stohs\Screenshots') -Recurse -File -ErrorAction SilentlyContinue)
    if ($after.Count -le $before.Count) { throw 'Fullscreen capture did not produce a new file.' }
    $newCapture = $after | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    Write-Host "New capture: $($newCapture.FullName) ($($newCapture.Length) bytes)"

    $logPath = Join-Path (Split-Path $Exe) 'Stohs\Logs'
    $log = Get-ChildItem $logPath -Filter 'Stohs-Log-*.txt' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($log) {
        $errors = Select-String -Path $log.FullName -Pattern 'Exception|Unhandled|Application Error' -CaseSensitive:$false
        $recentErrors = @()
        foreach ($errorMatch in $errors) {
            if ($errorMatch.Line -match '^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2})') {
                $timestamp = [datetime]::MinValue
                $parsed = [datetime]::TryParseExact(
                    $matches[1],
                    'yyyy-MM-dd HH:mm:ss',
                    [System.Globalization.CultureInfo]::InvariantCulture,
                    [System.Globalization.DateTimeStyles]::None,
                    [ref]$timestamp)
                if ($parsed -and $timestamp -ge $startTime) {
                    $recentErrors += $errorMatch
                }
            }
        }
        if ($recentErrors) {
            $recentErrors | Set-Content (Join-Path $OutDir '05-log-errors.txt')
            throw "New errors found in the log: $(Join-Path $OutDir '05-log-errors.txt')"
        }
        Get-Content $log.FullName -Tail 100 | Set-Content (Join-Path $OutDir '05-log-tail.txt')
    }

    Write-Host 'UI smoke test passed.'
}
finally {
    if (-not $KeepRunning -and $process -and -not $process.HasExited) {
        & $Exe -portable -ExitStohs
        Start-Sleep -Seconds 3
        if (-not $process.HasExited) {
            Stop-Process -Id $process.Id -Force
        }
    }
}
