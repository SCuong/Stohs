#requires -Version 5.1
<#
.SYNOPSIS
    Verifies that the fullscreen and active-window capture jobs are removed from
    Stohs UI, hotkeys and saved configuration.

.DESCRIPTION
    Launches the portable Stohs build and checks:
    - the hotkey tips panel does not show Print Screen / Alt + Print Screen;
    - the Capture menu does not show the fullscreen item;
    - the hotkey settings task menu does not offer the two removed jobs;
    - HotkeysConfig.json and ApplicationConfig.json contain no removed jobs,
      actions-toolbar entries or tray actions;
    - the current log does not register the two removed hotkeys;
    - Ctrl + Print Screen (region capture) is still registered.

    The script does not modify the configuration. It only reads it. It moves the
    real mouse to open the Capture menu and the hotkey task menu.

.PARAMETER Exe
    Path to Stohs.exe. Defaults to ..\Stohs\bin\Release\win-x64\Stohs.exe.

.PARAMETER OutDir
    Artifact directory. Defaults to ..\artifacts\removed-capture-features.
#>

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
$exeDir = Split-Path -Parent $Exe
$dataDir = Join-Path $exeDir 'Stohs'
$logDir = Join-Path $dataDir 'Logs'
$hotkeysConfigPath = Join-Path $dataDir 'HotkeysConfig.json'
$applicationConfigPath = Join-Path $dataDir 'ApplicationConfig.json'

if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\removed-capture-features'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class RemovedFeaturesNative {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
}
'@

[RemovedFeaturesNative]::SetProcessDPIAware() | Out-Null

$results = New-Object System.Collections.ArrayList
$startTime = Get-Date
$process = $null
$mainWindow = $null
$mainHandle = [IntPtr]::Zero
$hotkeyWindow = $null

function Add-Result([string]$Name, [string]$Status, [string]$Detail) {
    [void]$results.Add([pscustomobject]@{
        Name = $Name
        Status = $Status
        Detail = $Detail
    })
    $color = switch ($Status) {
        'PASS' { 'Green' }
        'WARN' { 'Yellow' }
        default { 'Red' }
    }
    Write-Host ("[{0}] {1}: {2}" -f $Status, $Name, $Detail) -ForegroundColor $color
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
            $_.Current.ClassName -eq 'MainWindow' -or $_.Current.Name -like 'Stohs 22.*'
        } | Select-Object -First 1
        if ($main) { return $main }
        Start-Sleep -Milliseconds 250
    }
    throw 'Stohs main window did not appear.'
}

function Get-Descendants($Root, $ControlType) {
    $condition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, $ControlType)
    return $Root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
}

function Get-Texts($Root) {
    return Get-Descendants $Root ([Windows.Automation.ControlType]::Text)
}

function Find-TextByName($Root, [string[]]$Names) {
    foreach ($name in $Names) {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::NameProperty, $name)
        $found = $Root.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
        if ($found) { return $found }
    }
    return $null
}

function Get-ParentButton($Element) {
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $current = $Element
    while ($current -and $current.Current.ControlType.ProgrammaticName -notin @(
        'ControlType.Button', 'ControlType.MenuItem')) {
        $current = $walker.GetParent($current)
    }
    return $current
}

function Invoke-Element($Element) {
    $Element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Click-Point([int]$X, [int]$Y) {
    [RemovedFeaturesNative]::SetCursorPos($X, $Y) | Out-Null
    Start-Sleep -Milliseconds 200
    [RemovedFeaturesNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [RemovedFeaturesNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
}

function Press-Escape {
    [RemovedFeaturesNative]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [RemovedFeaturesNative]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
}

function Save-Screen([string]$Path) {
    $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = New-Object Drawing.Bitmap $bounds.Width, $bounds.Height
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
    $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
}

function Get-GlobalMenuItems {
    $condition = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::ControlTypeProperty,
        [Windows.Automation.ControlType]::MenuItem)
    return [Windows.Automation.AutomationElement]::RootElement.FindAll(
        [Windows.Automation.TreeScope]::Descendants, $condition)
}

function Test-AnyName($Names, [string[]]$Patterns) {
    foreach ($name in $Names) {
        foreach ($pattern in $Patterns) {
            if ($name -match $pattern) { return $true }
        }
    }
    return $false
}

try {
    Write-Host "Launching $Exe -portable -NoHotkeys"
    $process = Start-Process -FilePath $Exe -ArgumentList '-portable', '-NoHotkeys' -PassThru
    $mainWindow = Wait-MainWindow $process.Id
    $mainProcess = Get-Process -Id $process.Id
    $mainHandle = [IntPtr]$mainProcess.MainWindowHandle
    if ($mainHandle -eq [IntPtr]::Zero) {
        $mainHandle = [IntPtr]$mainWindow.Current.NativeWindowHandle
    }
    if ($mainHandle -ne [IntPtr]::Zero) {
        [RemovedFeaturesNative]::ShowWindow($mainHandle, 9) | Out-Null
        [RemovedFeaturesNative]::SetForegroundWindow($mainHandle) | Out-Null
    }
    Start-Sleep -Seconds 2

    Save-Screen (Join-Path $OutDir '01-main-window.png')

    # 1. Hotkey tips: only the region/recording hotkeys remain.
    $texts = Get-Texts $mainWindow
    $textNames = @()
    foreach ($text in $texts) {
        if ($text.Current.Name) { $textNames += $text.Current.Name }
    }

    # The hotkey panel is populated asynchronously during startup. Wait for the
    # expected region hotkey instead of failing on a single early snapshot.
    if ($textNames -notcontains 'Ctrl + Print Screen') {
        $deadline = (Get-Date).AddSeconds(10)
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 500
            $texts = Get-Texts $mainWindow
            $textNames = @()
            foreach ($text in $texts) {
                if ($text.Current.Name) { $textNames += $text.Current.Name }
            }
            if ($textNames -contains 'Ctrl + Print Screen') {
                break
            }
        }
    }

    $removedGesturePatterns = @(
        '^Print Screen$',
        '^Alt \+ Print Screen$'
    )
    $removedDescriptionPatterns = @(
        '^(Chụp theo vùng \(Trong suốt\)|Capture region \(Transparent\))$',
        '^(Chụp vùng lần trước|Capture last region)$'
    )
    $removedGesture = @($textNames | Where-Object { Test-AnyName @($_) $removedGesturePatterns })
    $removedDescriptions = @($textNames | Where-Object { Test-AnyName @($_) $removedDescriptionPatterns })
    if ($removedGesture.Count -gt 0 -or $removedDescriptions.Count -gt 0) {
        Add-Result '1. Hotkey tips hide removed hotkeys' 'FAIL' ("Found: " + (($removedGesture + $removedDescriptions) -join ', '))
    } else {
        Add-Result '1. Hotkey tips hide removed hotkeys' 'PASS' 'No removed gesture or description in the hotkey tips.'
    }

    $regionHotkey = $textNames | Where-Object { $_ -eq 'Ctrl + Print Screen' } | Select-Object -First 1
    if ($regionHotkey) {
        Add-Result '2. Region hotkey still shown' 'PASS' 'Ctrl + Print Screen is present.'
    } else {
        Add-Result '2. Region hotkey still shown' 'FAIL' 'Ctrl + Print Screen is missing from the hotkey tips.'
    }

    # 2. Capture menu: no fullscreen, transparent-region or last-region item.
    $firstNavText = $texts.Item(1)
    $firstNavButton = Get-ParentButton $firstNavText
    if (-not $firstNavButton) {
        Add-Result '3. Capture menu hides removed items' 'FAIL' 'Could not find the first navigation button.'
    } else {
        $rect = $firstNavButton.Current.BoundingRectangle
        Click-Point ([int]($rect.Left + $rect.Width / 2)) ([int]($rect.Top + $rect.Height / 2))
        Start-Sleep -Seconds 1
        Save-Screen (Join-Path $OutDir '02-capture-menu.png')

        $menuItems = Get-GlobalMenuItems
        $menuNames = @()
        foreach ($item in $menuItems) {
            if ($item.Current.Name) { $menuNames += $item.Current.Name }
        }
        $removedMenuPatterns = @(
            '^Fullscreen$',
            '^Toàn màn hình$',
            '^Toan man hinh$',
            '^(Vùng \(trong suốt\)|Region \(Transparent\))\.*$',
            '^(Vùng cuối cùng|Last region)$'
        )
        $removedMenuItems = @($menuNames | Where-Object { Test-AnyName @($_) $removedMenuPatterns })

        if ($removedMenuItems.Count -gt 0) {
            Add-Result '3. Capture menu hides removed items' 'FAIL' ("Found: " + ($removedMenuItems -join ', '))
        } else {
            Add-Result '3. Capture menu hides removed items' 'PASS' 'No fullscreen/transparent-region/last-region item in the Capture menu.'
        }

        Press-Escape
        Start-Sleep -Milliseconds 500
    }

    # 3. Hotkey settings task menu: no removed jobs.
    $hotkeyNavText = $texts | Where-Object { $_.Current.Name -match 'phím tắt|Hotkey' } | Select-Object -First 1
    if (-not $hotkeyNavText) {
        $hotkeyNavText = $texts.Item(10)
    }
    $hotkeyNavButton = Get-ParentButton $hotkeyNavText
    if (-not $hotkeyNavButton) {
        Add-Result '4. Hotkey task menu hides removed jobs' 'FAIL' 'Could not find the Hotkey settings navigation button.'
    } else {
        Invoke-Element $hotkeyNavButton
        Start-Sleep -Seconds 2

        $windows = Get-ProcessWindows $process.Id
        $hotkeyWindow = $windows | Where-Object {
            $_.Current.ClassName -eq 'HotkeySettingsWindow' -or
            $_.Current.Name -match 'phím tắt|Hotkey settings'
        } | Select-Object -First 1

        if (-not $hotkeyWindow) {
            Add-Result '4. Hotkey task menu hides removed jobs' 'FAIL' 'Hotkey settings window did not open.'
        } else {
            Save-Screen (Join-Path $OutDir '03-hotkey-settings.png')

            $buttons = Get-Descendants $hotkeyWindow ([Windows.Automation.ControlType]::Button)
            $taskCombo = $null
            foreach ($button in $buttons) {
                $buttonRect = $button.Current.BoundingRectangle
                if ($buttonRect.Width -gt 100 -and $buttonRect.Width -lt 500 -and
                    $buttonRect.Height -ge 30 -and $buttonRect.Height -lt 60) {
                    $taskCombo = $button
                    break
                }
            }

            if (-not $taskCombo) {
                Add-Result '4. Hotkey task menu hides removed jobs' 'FAIL' 'Could not find the task dropdown.'
            } else {
                Invoke-Element $taskCombo
                Start-Sleep -Milliseconds 700

                $menuItems = Get-GlobalMenuItems
                $screenCaptureMenu = $null
                foreach ($item in $menuItems) {
                    if ($item.Current.Name -match '^(Chụp màn hình|Screen capture)$') {
                        $screenCaptureMenu = $item
                        break
                    }
                }

                if ($screenCaptureMenu) {
                    try {
                        $screenCaptureMenu.GetCurrentPattern(
                            [Windows.Automation.ExpandCollapsePattern]::Pattern).Expand()
                        Start-Sleep -Milliseconds 500
                    } catch {
                    }
                }

                $menuItems = Get-GlobalMenuItems
                $menuNames = @()
                foreach ($item in $menuItems) {
                    if ($item.Current.Name) { $menuNames += $item.Current.Name }
                }
                $removedJobPatterns = @(
                    '^(Chụp toàn màn hình|Capture entire screen)$',
                    '^(Chụp cửa sổ đang hoạt động|Capture active window)$',
                    '^(Chụp theo vùng \(Trong suốt\)|Capture region \(Transparent\))$',
                    '^(Chụp vùng lần trước|Capture last region)$'
                )
                $removedJobs = @($menuNames | Where-Object { Test-AnyName @($_) $removedJobPatterns })

                if ($removedJobs.Count -gt 0) {
                    Add-Result '4. Hotkey task menu hides removed jobs' 'FAIL' ("Found: " + ($removedJobs -join ', '))
                } else {
                    Add-Result '4. Hotkey task menu hides removed jobs' 'PASS' 'No removed capture job in the task menu.'
                }

                Press-Escape
                Start-Sleep -Milliseconds 300
            }

            try {
                $hotkeyWindow.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
            } catch {
            }
            Start-Sleep -Milliseconds 500
        }
    }

    # 4. Saved configuration.
    if (Test-Path $hotkeysConfigPath) {
        $hotkeys = Get-Content $hotkeysConfigPath -Raw | ConvertFrom-Json
        $jobs = @($hotkeys.Hotkeys | ForEach-Object { $_.TaskSettings.Job })
        $removed = @($jobs | Where-Object { $_ -in @('PrintScreen', 'ActiveWindow', 'RectangleTransparent', 'LastRegion') })
        if ($removed.Count -gt 0) {
            Add-Result '5. HotkeysConfig cleaned' 'FAIL' ("Found jobs: " + ($removed -join ', '))
        } else {
            Add-Result '5. HotkeysConfig cleaned' 'PASS' 'No removed capture jobs in HotkeysConfig.json.'
        }
    } else {
        Add-Result '5. HotkeysConfig cleaned' 'WARN' 'HotkeysConfig.json not found.'
    }

    if (Test-Path $applicationConfigPath) {
        $app = Get-Content $applicationConfigPath -Raw | ConvertFrom-Json
        $actions = @($app.ActionsToolbarList)
        $removedActions = @($actions | Where-Object { $_ -in @('PrintScreen', 'ActiveWindow', 'RectangleTransparent', 'LastRegion') })
        $trayRemoved = @(
            $app.TrayLeftClickAction,
            $app.TrayLeftDoubleClickAction,
            $app.TrayMiddleClickAction
        ) | Where-Object { $_ -in @('PrintScreen', 'ActiveWindow', 'RectangleTransparent', 'LastRegion') }

        if ($removedActions.Count -gt 0 -or $trayRemoved.Count -gt 0) {
            Add-Result '6. ApplicationConfig cleaned' 'FAIL' ("Actions: " + ($removedActions -join ', ') + "; tray: " + ($trayRemoved -join ', '))
        } else {
            Add-Result '6. ApplicationConfig cleaned' 'PASS' 'Actions toolbar and tray actions contain no removed jobs.'
        }
    } else {
        Add-Result '6. ApplicationConfig cleaned' 'WARN' 'ApplicationConfig.json not found.'
    }

    # 5. Log: removed hotkeys were not registered.
    $logPath = Get-ChildItem $logDir -Filter 'Stohs-Log-*.txt' -File -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($logPath) {
        $tail = Get-Content $logPath.FullName -Tail 200
        $tail = @($tail | Where-Object {
            if ($_ -match '^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2})') {
                try {
                    $stamp = [datetime]::ParseExact(
                        $matches[1], 'yyyy-MM-dd HH:mm:ss',
                        [Globalization.CultureInfo]::InvariantCulture)
                    return $stamp -ge $startTime.AddSeconds(-5)
                } catch {
                    return $true
                }
            }
            return $true
        })
        $removedRegistration = @($tail | Where-Object {
            $_ -match 'Job: (PrintScreen|ActiveWindow|RectangleTransparent|LastRegion)\b' -or
            $_ -match 'Hotkey: (Print Screen|Alt \+ Print Screen)'
        })
        if ($removedRegistration.Count -gt 0) {
            Add-Result '7. Removed hotkeys not registered' 'FAIL' ("Found log lines: " + (($removedRegistration | Select-Object -First 3) -join ' | '))
        } else {
            Add-Result '7. Removed hotkeys not registered' 'PASS' 'No removed capture job registration in the log.'
        }

        $regionRegistered = @($tail | Where-Object { $_ -match 'Job: RectangleRegion' })
        if ($regionRegistered.Count -gt 0) {
            Add-Result '8. Region hotkey still registered' 'PASS' 'Ctrl + Print Screen / RectangleRegion was registered.'
        } else {
            Add-Result '8. Region hotkey still registered' 'WARN' 'No RectangleRegion registration line in the log tail (the hotkey may be owned by another app).'
        }
    } else {
        Add-Result '7. Removed hotkeys not registered' 'WARN' 'Log file not found.'
    }
}
catch {
    Add-Result 'Test execution' 'FAIL' $_.Exception.Message
}
finally {
    if ($process -and -not $KeepRunning) {
        try {
            & $Exe -portable -ExitStohs
            Start-Sleep -Seconds 3
        } catch {
        }
    }
}

$overall = if (@($results | Where-Object { $_.Status -eq 'FAIL' }).Count -eq 0) { 'PASS' } else { 'FAIL' }
$summaryPath = Join-Path $OutDir 'summary.txt'
$lines = @(
    'Stohs removed capture features test',
    '===================================',
    "Started:  $($startTime.ToString('yyyy-MM-dd HH:mm:ss'))",
    "Finished: $((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))",
    "Overall:  $overall",
    '',
    'Steps',
    '-----'
)
foreach ($result in $results) {
    $lines += ("[{0}] {1}: {2}" -f $result.Status, $result.Name, $result.Detail)
}
$lines | Set-Content $summaryPath -Encoding UTF8

Write-Host ''
Write-Host "Overall: $overall"
Write-Host "Summary: $summaryPath"
if ($overall -ne 'PASS') {
    exit 1
}
