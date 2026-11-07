param(
    [int]$ProcessId = 0,
    [Parameter(Mandatory = $true)][string]$InvokeText,
    [Parameter(Mandatory = $true)][string]$WindowTitleLike,
    [Parameter(Mandatory = $true)][string]$OutputPath,
    [switch]$CloseWindow
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

if ($ProcessId -eq 0) {
    $ProcessId = (Get-Process Stohs | Select-Object -First 1).Id
}

$process = Get-Process -Id $ProcessId
$processWindows = [Windows.Automation.AutomationElement]::RootElement.FindAll(
    [Windows.Automation.TreeScope]::Children,
    (New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)))
$main = $processWindows | Where-Object { $_.Current.Name -like 'Stohs 22.2*' } | Select-Object -First 1
if (-not $main) { throw "No main window for process $ProcessId" }

$condition = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NameProperty, $InvokeText)
$text = $main.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
if (-not $text) { throw "Text not found: $InvokeText" }

$walker = [Windows.Automation.TreeWalker]::ControlViewWalker
$element = $text
while ($element -and $element.Current.ControlType.ProgrammaticName -notin @('ControlType.Button', 'ControlType.MenuItem')) {
    $element = $walker.GetParent($element)
}
if (-not $element) { throw "No Button/MenuItem ancestor for: $InvokeText" }

$pattern = $element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
$pattern.Invoke()

$deadline = (Get-Date).AddSeconds(20)
$window = $null
while ((Get-Date) -lt $deadline -and -not $window) {
    Start-Sleep -Milliseconds 250
    $windows = [Windows.Automation.AutomationElement]::RootElement.FindAll(
        [Windows.Automation.TreeScope]::Children,
        (New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)))
    $window = $windows | Where-Object { $_.Current.Name -like $WindowTitleLike } | Select-Object -First 1
}

if (-not $window) { throw "Window not found: $WindowTitleLike" }

$dir = Split-Path -Parent $OutputPath
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }

$captureScript = Join-Path $PSScriptRoot 'capture-window.ps1'
& powershell -NoProfile -ExecutionPolicy Bypass -File $captureScript -ProcessId $ProcessId -TitleLike $WindowTitleLike -OutputPath $OutputPath

if ($CloseWindow) {
    $windowPattern = $window.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern)
    $windowPattern.Close()
    Start-Sleep -Milliseconds 500
}
