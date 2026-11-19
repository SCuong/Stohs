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
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\tests\ui-smoke'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$captureScript = Join-Path $PSScriptRoot 'capture-window.ps1'
$process = $null
$logPath = $null
$startTime = Get-Date

# Avalonia navigation buttons do not expose AutomationIds. Find the left
# navigation pane structurally first and use these labels only to pick an item
# from that pane. Add more translations here if the harness runs in another UI
# language.
$navigationLabels = @{
    ApplicationSettings = @(
        'Application settings...',
        'Cài đặt ứng dụng...'
    )
    TaskSettings = @(
        'Task settings...',
        'Thiết lập tác vụ',
        'Thiết lập tác vụ...'
    )
    About = @(
        'About...',
        'Giới thiệu...'
    )
}

# Avalonia exposes language-independent UIA class names for its windows.
# Observed window titles (for reference; captures use ASCII wildcards because
# capture-window.ps1 reads Win32 titles through the ANSI API):
#   Application settings: 'Stohs - Application settings' / 'Stohs - Thiết lập ứng dụng'
#   Task settings:        'Stohs - Task settings' / 'Stohs - Cài đặt tác vụ'
#   About:                'Stohs - About' / 'Stohs - Giới thiệu'
$windowClasses = @{
    Main = 'MainWindow'
    StartScreen = 'StartScreenWindow'
    MessageBox = 'MessageBoxWindow'
    ApplicationSettings = 'ApplicationSettingsWindow'
    TaskSettings = 'TaskSettingsWindow'
    About = 'AboutWindow'
}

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
        $main = $windows | Where-Object {
            ($_.Current.ClassName -eq $windowClasses.Main -and
                -not [string]::IsNullOrEmpty($_.Current.Name)) -or
            $_.Current.Name -like 'Stohs 22.*'
        } | Select-Object -First 1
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
            $_.Current.ClassName -eq $windowClasses.Main -or
            $_.Current.ClassName -eq $windowClasses.StartScreen -or
            $_.Current.Name -like 'Stohs 22.*'
        } | Select-Object -First 1
        if ($window) { return $window }
        Start-Sleep -Milliseconds 250
    }
    throw 'No Stohs window appeared.'
}

function Wait-WindowByClass([int]$ProcessId, [string]$ClassName, [int]$TimeoutSeconds = 30) {
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $windows = Get-ProcessWindows $ProcessId
        $window = $windows | Where-Object {
            $_.Current.ClassName -eq $ClassName -and
            -not [string]::IsNullOrEmpty($_.Current.Name)
        } | Select-Object -First 1
        if ($window) { return $window }
        Start-Sleep -Milliseconds 250
    }
    throw "Stohs window '$ClassName' did not appear."
}

function Wait-WindowClosed([int]$ProcessId, [string]$ClassName, [int]$TimeoutSeconds = 30) {
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $windows = Get-ProcessWindows $ProcessId
        $window = $windows | Where-Object { $_.Current.ClassName -eq $ClassName } | Select-Object -First 1
        if (-not $window) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "Stohs window '$ClassName' did not close."
}

function Close-Window($Window) {
    try {
        $Window.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
    } catch {
        Write-Warning "Could not close window '$($Window.Current.Name)': $_"
    }
}

function Get-NavigationButtons($Root) {
    $paneCondition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::ControlTypeProperty,
        [Windows.Automation.ControlType]::Pane)
    $panes = $Root.FindAll([Windows.Automation.TreeScope]::Descendants, $paneCondition)

    $navigationPane = $null
    foreach ($pane in $panes) {
        if ($pane.Current.ClassName -ne 'ScrollViewer') { continue }
        if ($pane.Current.IsOffscreen) { continue }
        $rect = $pane.Current.BoundingRectangle
        if ($rect.IsEmpty -or $rect.Width -le 0) { continue }
        if (-not $navigationPane -or
            $rect.X -lt $navigationPane.Current.BoundingRectangle.X) {
            $navigationPane = $pane
        }
    }

    $buttonCondition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::ControlTypeProperty,
        [Windows.Automation.ControlType]::Button)

    if ($navigationPane) {
        $buttons = $navigationPane.FindAll([Windows.Automation.TreeScope]::Descendants, $buttonCondition)
        return @($buttons | Where-Object { $_.Current.ClassName -eq 'Button' })
    }

    # Fallback: navigation buttons are the only buttons whose content is the
    # Avalonia content grid (caption buttons expose their own names).
    $buttons = $Root.FindAll([Windows.Automation.TreeScope]::Descendants, $buttonCondition)
    return @($buttons | Where-Object {
        $_.Current.ClassName -eq 'Button' -and $_.Current.Name -eq 'Avalonia.Controls.Grid'
    })
}

function Get-NavigationLabel($Button) {
    $textCondition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::ControlTypeProperty,
        [Windows.Automation.ControlType]::Text)
    $text = $Button.FindFirst([Windows.Automation.TreeScope]::Descendants, $textCondition)
    if ($text) { return $text.Current.Name }
    return $Button.Current.Name
}

function Find-NavigationButton($Root, [string]$Key) {
    $buttons = @(Get-NavigationButtons $Root)
    if ($buttons.Count -eq 0) { throw 'Stohs navigation buttons were not found.' }

    $labels = $navigationLabels[$Key]
    foreach ($button in $buttons) {
        $label = Get-NavigationLabel $button
        if ($labels -contains $label) { return $button }
    }

    # The About item is always the last navigation entry, so this structural
    # fallback works even if its localized label is not in the table.
    if ($Key -eq 'About') {
        return $buttons[$buttons.Count - 1]
    }

    $available = @($buttons | ForEach-Object { Get-NavigationLabel $_ }) -join ', '
    throw "Stohs navigation item '$Key' was not found. Available labels: $available"
}

function Invoke-NavigationItem($Root, [string]$Key) {
    $button = Find-NavigationButton $Root $Key
    $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Capture-StohsWindow([int]$ProcessId, [string]$TitleLike, [string]$Name, [string]$ClassName = '') {
    $output = Join-Path $OutDir $Name
    if (Test-Path $output) { Remove-Item $output -Force }
    & powershell -NoProfile -ExecutionPolicy Bypass -File $captureScript `
        -ProcessId $ProcessId -TitleLike $TitleLike -ClassName $ClassName -OutputPath $output | Out-Null
    if (-not (Test-Path $output)) { throw "Capture failed: $Name" }
    return $output
}

try {
    Write-Host "Launching $Exe -portable -NoHotkeys"
    $process = Start-Process -FilePath $Exe -ArgumentList '-portable', '-NoHotkeys' -PassThru
    $firstWindow = Wait-AnyStohsWindow $process.Id

    # Dismiss the first-run start screen if present.
    if ($firstWindow.Current.ClassName -eq $windowClasses.StartScreen) {
        Close-Window $firstWindow
        Start-Sleep -Seconds 2
    }

    $main = Wait-MainWindow $process.Id

    # Dismiss a hotkey registration warning if another app owns the hotkeys.
    $windows = Get-ProcessWindows $process.Id
    $message = $windows | Where-Object { $_.Current.ClassName -eq $windowClasses.MessageBox } | Select-Object -First 1
    if ($message) {
        $buttonCondition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::Button)
        $ok = $message.FindFirst([Windows.Automation.TreeScope]::Descendants, $buttonCondition)
        if ($ok) { $ok.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
        Start-Sleep -Seconds 2
        $main = Wait-MainWindow $process.Id
    }

    # capture-window.ps1 matches Win32 titles with GetWindowTextA, so non-ASCII
    # localized titles cannot be passed through exactly. The ASCII wildcard plus
    # the Avalonia Win32 class filter selects the intended window without
    # depending on its localized title.
    $mainCapture = Capture-StohsWindow $process.Id 'Stohs [0-9]*' '01-main.png' 'Avalonia-*'
    Write-Host "Captured $mainCapture"

    Invoke-NavigationItem $main 'ApplicationSettings'
    $settings = Wait-WindowByClass $process.Id $windowClasses.ApplicationSettings
    Start-Sleep -Seconds 2
    Capture-StohsWindow $process.Id 'Stohs - *' '02-application-settings.png' 'Avalonia-*' | Out-Null
    Close-Window $settings
    Wait-WindowClosed $process.Id $windowClasses.ApplicationSettings

    $main = Wait-MainWindow $process.Id
    Invoke-NavigationItem $main 'TaskSettings'
    $taskSettings = Wait-WindowByClass $process.Id $windowClasses.TaskSettings
    Start-Sleep -Seconds 2
    Capture-StohsWindow $process.Id 'Stohs - *' '03-task-settings.png' 'Avalonia-*' | Out-Null
    Close-Window $taskSettings
    Wait-WindowClosed $process.Id $windowClasses.TaskSettings

    $main = Wait-MainWindow $process.Id
    Invoke-NavigationItem $main 'About'
    $about = Wait-WindowByClass $process.Id $windowClasses.About
    Start-Sleep -Seconds 2
    Capture-StohsWindow $process.Id 'Stohs - *' '04-about.png' 'Avalonia-*' | Out-Null
    Close-Window $about
    Wait-WindowClosed $process.Id $windowClasses.About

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
