param(
    [int]$ProcessId = 0,
    [string]$WindowTitleLike = 'Stohs - Screen recording*',
    [string]$AutomationId = 'StartButton'
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

if ($ProcessId -eq 0) {
    $ProcessId = (Get-Process Stohs | Select-Object -First 1).Id
}

$root = [Windows.Automation.AutomationElement]::RootElement
$pidCondition = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
$windows = $root.FindAll([Windows.Automation.TreeScope]::Children, $pidCondition)
$window = $windows | Where-Object { $_.Current.Name -like $WindowTitleLike } | Select-Object -First 1
if (-not $window) { throw "Window not found: $WindowTitleLike" }

$idCondition = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::AutomationIdProperty, $AutomationId)
$typeCondition = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
$andCondition = New-Object Windows.Automation.AndCondition($idCondition, $typeCondition)
$button = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $andCondition)
if (-not $button) { throw "Button not found: $AutomationId" }

$button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
Write-Host "Invoked $AutomationId on '$($window.Current.Name)'"
