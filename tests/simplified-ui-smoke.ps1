#requires -Version 5.1
<#
.SYNOPSIS
    Smoke test for the simplified Stohs screenshot UI.

.DESCRIPTION
    Launches (or reuses) the portable Stohs build, finds the main window with
    UI Automation, and verifies the simplified navigation, quick capture
    buttons, Capture menu, Task Settings navigation, Application Settings
    navigation, a 300x200 RectangleRegion save/copy flow, and graceful exit.

    English and Vietnamese labels are supported. Vietnamese literals are stored
    in this UTF-8 with BOM file. The script does not change Stohs settings.
#>

param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [switch]$ReuseExisting,
    [switch]$KeepRunning,
    [switch]$NoReuseFallback
)

$ErrorActionPreference = 'Stop'

$script:StartTime = Get-Date
$script:Results = New-Object System.Collections.ArrayList
$script:Artifacts = New-Object System.Collections.ArrayList
$script:Notes = New-Object System.Collections.ArrayList
$script:Assumptions = New-Object System.Collections.ArrayList
$script:Process = $null
$script:MainElement = $null
$script:MainHandle = [IntPtr]::Zero
$script:MainRect = $null
$script:DetectedLanguage = 'unknown'
$script:HandledAfterCapture = @{}
$script:AfterCaptureActions = New-Object System.Collections.ArrayList
$script:SavedCursor = $null

if (-not $Exe) {
    $Exe = Join-Path $PSScriptRoot '..\Stohs\bin\Release\win-x64\Stohs.exe'
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$script:Exe = $Exe
$script:ExeDir = Split-Path -Parent $Exe
$script:PortableDataDir = Join-Path $script:ExeDir 'Stohs'
$script:ScreenshotsFolder = Join-Path $script:PortableDataDir 'Screenshots'
$script:ConfigPath = Join-Path $script:PortableDataDir 'ApplicationConfig.json'

if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\tests\simplified-ui-smoke'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$script:OutDir = (Resolve-Path -LiteralPath $OutDir).Path

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

if (-not ('SimplifiedUiSmokeNative' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class SimplifiedUiSmokeNative
{
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extraInfo);
    [DllImport("user32.dll")] public static extern void keybd_event(byte virtualKey, byte scanCode, uint flags, UIntPtr extraInfo);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int command);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll")] public static extern bool IsClipboardFormatAvailable(uint format);

    public const int SW_RESTORE = 9;
    public const uint KEYUP = 2;
    public const uint LEFTDOWN = 2;
    public const uint LEFTUP = 4;
    public const byte RETURN = 0x0D;
    public const byte ESCAPE = 0x1B;

    public static void FocusWindow(IntPtr hWnd)
    {
        if (hWnd == IntPtr.Zero) return;
        if (IsIconic(hWnd)) ShowWindow(hWnd, SW_RESTORE);
        BringWindowToTop(hWnd);
        SetForegroundWindow(hWnd);
    }
}
'@
}

[SimplifiedUiSmokeNative]::SetProcessDPIAware() | Out-Null

function Add-Result {
    param([string]$Name, [string]$Status, [string]$Detail)
    [void]$script:Results.Add([pscustomobject]@{ Name = $Name; Status = $Status; Detail = $Detail })
    $color = switch ($Status) { 'PASS' { 'Green' } 'WARN' { 'Yellow' } 'SKIP' { 'DarkGray' } default { 'Red' } }
    Write-Host ("[{0}] {1}: {2}" -f $Status, $Name, $Detail) -ForegroundColor $color
}

function Add-Artifact {
    param([string]$Path)
    if ($Path -and (Test-Path -LiteralPath $Path)) {
        [void]$script:Artifacts.Add((Resolve-Path -LiteralPath $Path).Path)
    }
}

function Add-Note {
    param([string]$Text)
    if ($Text) { [void]$script:Notes.Add($Text) }
}

function Add-Assumption {
    param([string]$Text)
    if ($Text) { [void]$script:Assumptions.Add($Text) }
}

function Save-CursorPosition {
    try { $script:SavedCursor = [System.Windows.Forms.Cursor]::Position } catch { }
}

function Restore-CursorPosition {
    try {
        if ($null -ne $script:SavedCursor) {
            [System.Windows.Forms.Cursor]::Position = $script:SavedCursor
        }
    } catch { }
}

function Get-NormalizedLabel {
    param([string]$Label)
    if ($null -eq $Label) { return '' }
    $text = $Label.Trim()
    $text = $text.Replace([string][char]0x2026, '...')
    $text = [System.Text.RegularExpressions.Regex]::Replace($text, '\s+', ' ')
    while ($text -match '[\.:]$') {
        $text = $text.Substring(0, $text.Length - 1).TrimEnd()
    }
    return $text
}

function Test-LabelEquals {
    param([string]$Actual, [string[]]$Expected)
    $actualNormalized = Get-NormalizedLabel $Actual
    foreach ($candidate in $Expected) {
        if ([string]::Equals($actualNormalized, (Get-NormalizedLabel $candidate), [System.StringComparison]::OrdinalIgnoreCase)) {
            return $true
        }
    }
    return $false
}

function Test-LabelContains {
    param([string]$Actual, [string[]]$Expected)
    $actualNormalized = Get-NormalizedLabel $Actual
    foreach ($candidate in $Expected) {
        $candidateNormalized = Get-NormalizedLabel $candidate
        if ($candidateNormalized -and $actualNormalized.IndexOf($candidateNormalized, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
            return $true
        }
    }
    return $false
}

$script:UiLabels = @{
    MainCapture = @('Capture', 'Chụp')
    MainTools = @('Tools', 'Công cụ')
    MainHistory = @('History', 'Lịch sử')
    MainScreenshotsFolder = @('Screenshots folder', 'Thư mục ảnh chụp màn hình')
    MainApplicationSettings = @('Application settings', 'Cài đặt ứng dụng')
    MainTaskSettings = @('Task settings', 'Thiết lập tác vụ', 'Cài đặt tác vụ')
    MainHotkeySettings = @('Hotkey settings', 'Cài đặt phím tắt')
    MainAbout = @('About', 'Giới thiệu')

    MainRemovedUpload = @('Upload', 'Tải lên')
    MainRemovedWorkflows = @('Workflows', 'Quy trình làm việc')
    MainRemovedAfterUpload = @('After upload', 'Tác vụ sau khi tải lên')
    MainRemovedDestinations = @('Destinations', 'Đích')
    MainRemovedDestinationSettings = @('Destination settings', 'Cài đặt đích')
    MainRemovedCustomUploader = @('Custom uploader', 'Cài đặt trình tải lên tùy chỉnh')
    MainRemovedStats = @('Stats', 'Thống kê')
    MainRemovedDebug = @('Debug', 'Gỡ lỗi')
    MainRemovedDonate = @('Donate', 'Quyên góp')
    MainRemovedFollow = @('Follow', 'Theo dõi')
    MainRemovedDiscord = @('Discord')

    QuickRegion = @('Region', 'Region capture', 'Capture region', 'Vùng', 'Chụp theo vùng', 'Chụp vùng')
    QuickWindow = @('Window', 'Cửa sổ')
    QuickMonitor = @('Monitor', 'Màn hình')
    QuickRecording = @('Screen recording', 'Screen recorder', 'Ghi màn hình')
    QuickGif = @('GIF', 'Screen recording (GIF)', 'Ghi màn hình (GIF)')

    MenuRegion = @('Region', 'Vùng')
    MenuWindow = @('Window', 'Cửa sổ')
    MenuMonitor = @('Monitor', 'Màn hình')
    MenuRecording = @('Screen recording', 'Screen recorder', 'Ghi màn hình')
    MenuGif = @('GIF', 'Screen recording (GIF)', 'Ghi màn hình (GIF)')
    MenuRemovedAutoCapture = @('Auto capture', 'AutoCapture', 'Tự động chụp')
    MenuRemovedUpload = @('Upload', 'Tải lên')
    MenuRemovedTransparent = @('Region (Transparent)', 'Transparent region', 'Vùng (trong suốt)')
    MenuRemovedLastRegion = @('Last region', 'Vùng cuối cùng')

    TaskImage = @('Image', 'Ảnh')
    TaskCapture = @('Capture', 'Chụp')
    TaskRegion = @('Region capture', 'Chụp vùng')
    TaskRecorder = @('Screen recorder', 'Screen recording', 'Trình quay màn hình', 'Ghi màn hình')
    TaskEditor = @('Image editor', 'Editor', 'Trình chỉnh sửa ảnh')
    TaskRemovedUpload = @('Upload', 'Tải lên')
    TaskRemovedOcr = @('OCR')
    TaskRemovedWatchFolders = @('Watch folders', 'Thư mục theo dõi', 'Theo dõi thư mục')
    TaskRemovedActions = @('Actions', 'Hành động')
    TaskRemovedMouseHighlighter = @('Mouse highlighter', 'Bút đánh dấu chuột', 'Làm nổi bật chuột')

    AppGeneral = @('General', 'Tổng quan')
    AppTheme = @('Theme', 'Chủ đề')
    AppPaths = @('Paths', 'Đường dẫn')
    AppMainWindow = @('Main window', 'Cửa sổ chính')
    AppHistory = @('History', 'Lịch sử')
    AppAdvanced = @('Advanced', 'Nâng cao')
    AppRemovedUpload = @('Upload', 'Tải lên')
    AppRemovedProxy = @('Proxy')
    AppRemovedPrint = @('Print', 'In')

    RegionWindowTitle = @('Region capture', 'Capture region', 'Chụp theo vùng', 'Chụp vùng')
    AfterCaptureTitle = @('After capture', 'Sau khi chụp')
    EditorWindowTitle = @('Image editor', 'Editor', 'Trình chỉnh sửa ảnh')
    AfterCaptureContinue = @('Continue', 'OK', 'Tiếp tục')
}

$script:MainRequired = @(
    @{ Display = 'Capture'; Labels = $script:UiLabels.MainCapture }
    @{ Display = 'Tools'; Labels = $script:UiLabels.MainTools }
    @{ Display = 'History'; Labels = $script:UiLabels.MainHistory }
    @{ Display = 'Screenshots folder'; Labels = $script:UiLabels.MainScreenshotsFolder }
    @{ Display = 'Application settings'; Labels = $script:UiLabels.MainApplicationSettings }
    @{ Display = 'Task settings'; Labels = $script:UiLabels.MainTaskSettings }
    @{ Display = 'Hotkey settings'; Labels = $script:UiLabels.MainHotkeySettings }
    @{ Display = 'About'; Labels = $script:UiLabels.MainAbout }
)
$script:MainRemoved = @(
    @{ Display = 'Upload'; Labels = $script:UiLabels.MainRemovedUpload }
    @{ Display = 'Workflows'; Labels = $script:UiLabels.MainRemovedWorkflows }
    @{ Display = 'After upload'; Labels = $script:UiLabels.MainRemovedAfterUpload }
    @{ Display = 'Destinations'; Labels = $script:UiLabels.MainRemovedDestinations }
    @{ Display = 'Destination settings'; Labels = $script:UiLabels.MainRemovedDestinationSettings }
    @{ Display = 'Custom uploader'; Labels = $script:UiLabels.MainRemovedCustomUploader }
    @{ Display = 'Stats'; Labels = $script:UiLabels.MainRemovedStats }
    @{ Display = 'Debug'; Labels = $script:UiLabels.MainRemovedDebug }
    @{ Display = 'Donate'; Labels = $script:UiLabels.MainRemovedDonate }
    @{ Display = 'Follow'; Labels = $script:UiLabels.MainRemovedFollow }
    @{ Display = 'Discord'; Labels = $script:UiLabels.MainRemovedDiscord }
)
$script:TaskRequired = @(
    @{ Display = 'Image'; Labels = $script:UiLabels.TaskImage }
    @{ Display = 'Capture'; Labels = $script:UiLabels.TaskCapture }
    @{ Display = 'Region capture'; Labels = $script:UiLabels.TaskRegion }
    @{ Display = 'Screen recorder'; Labels = $script:UiLabels.TaskRecorder }
    @{ Display = 'Image editor'; Labels = $script:UiLabels.TaskEditor }
)
$script:TaskRemoved = @(
    @{ Display = 'Upload'; Labels = $script:UiLabels.TaskRemovedUpload }
    @{ Display = 'OCR'; Labels = $script:UiLabels.TaskRemovedOcr }
    @{ Display = 'Watch folders'; Labels = $script:UiLabels.TaskRemovedWatchFolders }
    @{ Display = 'Actions'; Labels = $script:UiLabels.TaskRemovedActions }
    @{ Display = 'Mouse highlighter'; Labels = $script:UiLabels.TaskRemovedMouseHighlighter }
)
$script:AppRequired = @(
    @{ Display = 'General'; Labels = $script:UiLabels.AppGeneral }
    @{ Display = 'Theme'; Labels = $script:UiLabels.AppTheme }
    @{ Display = 'Paths'; Labels = $script:UiLabels.AppPaths }
    @{ Display = 'Main window'; Labels = $script:UiLabels.AppMainWindow }
    @{ Display = 'History'; Labels = $script:UiLabels.AppHistory }
    @{ Display = 'Advanced'; Labels = $script:UiLabels.AppAdvanced }
)
$script:AppRemoved = @(
    @{ Display = 'Upload'; Labels = $script:UiLabels.AppRemovedUpload }
    @{ Display = 'Proxy'; Labels = $script:UiLabels.AppRemovedProxy }
    @{ Display = 'Print'; Labels = $script:UiLabels.AppRemovedPrint; Mode = 'Equals' }
)

function Get-ProcessWindows {
    param([int]$ProcessId)
    $list = @()
    try {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
        $collection = [Windows.Automation.AutomationElement]::RootElement.FindAll(
            [Windows.Automation.TreeScope]::Children, $condition)
        foreach ($item in $collection) { $list += $item }
    } catch { }
    return $list
}

function Get-AllWindows {
    $list = @()
    try {
        $collection = [Windows.Automation.AutomationElement]::RootElement.FindAll(
            [Windows.Automation.TreeScope]::Children,
            [Windows.Automation.Condition]::TrueCondition)
        foreach ($item in $collection) { $list += $item }
    } catch { }
    return $list
}

function Get-Descendants {
    param($Root, $ControlType)
    $list = @()
    try {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty, $ControlType)
        $collection = $Root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
        foreach ($item in $collection) { $list += $item }
    } catch { }
    return $list
}

function Get-UiaName {
    param($Element)
    try { return [string]$Element.Current.Name } catch { return '' }
}

function Get-UiaClass {
    param($Element)
    try { return [string]$Element.Current.ClassName } catch { return '' }
}

function Get-UiaProcessId {
    param($Element)
    try { return [int]$Element.Current.ProcessId } catch { return 0 }
}

function Get-UiaRect {
    param($Element)
    try {
        $rect = $Element.Current.BoundingRectangle
        if ($null -eq $rect -or $rect.IsEmpty -or
            [double]::IsNaN($rect.Left) -or [double]::IsNaN($rect.Top) -or
            [double]::IsNaN($rect.Width) -or [double]::IsNaN($rect.Height) -or
            [double]::IsInfinity($rect.Left) -or [double]::IsInfinity($rect.Top) -or
            [double]::IsInfinity($rect.Width) -or [double]::IsInfinity($rect.Height) -or
            $rect.Width -le 0 -or $rect.Height -le 0) { return $null }
        $left = [int][Math]::Floor($rect.Left)
        $top = [int][Math]::Floor($rect.Top)
        $right = [int][Math]::Ceiling($rect.Right)
        $bottom = [int][Math]::Ceiling($rect.Bottom)
        return [pscustomobject]@{ Left = $left; Top = $top; Right = $right; Bottom = $bottom; Width = $right - $left; Height = $bottom - $top }
    } catch { return $null }
}

function Get-ElementLabel {
    param($Element)
    foreach ($text in @(Get-Descendants $Element ([Windows.Automation.ControlType]::Text))) {
        $name = [string]$text.Current.Name
        if ($name -and $name.Trim()) { return $name.Trim() }
    }
    try {
        $name = [string]$Element.Current.Name
        if ($name -and $name.Trim() -and $name -notmatch '^Avalonia\.') { return $name.Trim() }
    } catch { }
    return ''
}

function Get-LabeledButtons {
    param($Root)
    $result = @()
    foreach ($button in @(Get-Descendants $Root ([Windows.Automation.ControlType]::Button))) {
        try { if ($button.Current.IsOffscreen) { continue } } catch { continue }
        $rect = Get-UiaRect $button
        if (-not $rect) { continue }
        $label = Get-ElementLabel $button
        if (-not $label) { continue }
        $result += [pscustomobject]@{ Element = $button; Label = $label; Rect = $rect }
    }
    return $result
}

function Find-LabeledButton {
    param($Root, [string[]]$Labels)
    foreach ($button in @(Get-LabeledButtons $Root)) {
        if (Test-LabelEquals $button.Label $Labels) { return $button }
    }
    return $null
}

function Refresh-MainElement {
    try {
        $main = Wait-MainWindow $script:Process.Id 15
        if ($main) {
            $script:MainElement = $main
            $script:MainHandle = Get-WindowHandle $main -AllowMainFallback
            $script:MainRect = Get-UiaRect $main
            Focus-MainWindow
            return $main
        }
    } catch { }
    return $null
}

function Find-FirstNavigationButton {
    param($Root)
    $capture = Find-LabeledButton $Root $script:UiLabels.MainCapture
    if ($capture) { return $capture }
    $candidates = @(Get-LabeledButtons $Root | Where-Object { $_.Rect.Width -ge 70 -and $_.Rect.Height -ge 18 -and $_.Rect.Top -gt ($script:MainRect.Top + 30) })
    if ($candidates.Count -eq 0) { return $null }
    return $candidates | Sort-Object { $_.Rect.Left }, { $_.Rect.Top } | Select-Object -First 1
}

function Get-WindowHandle {
    param($Element, [switch]$AllowMainFallback)
    try {
        $handle = [IntPtr]$Element.Current.NativeWindowHandle
        if ($handle -ne [IntPtr]::Zero) { return $handle }
    } catch { }
    if ($AllowMainFallback -and $script:MainHandle -ne [IntPtr]::Zero) { return $script:MainHandle }
    return [IntPtr]::Zero
}

function Focus-MainWindow {
    if ($script:MainHandle -ne [IntPtr]::Zero) {
        [SimplifiedUiSmokeNative]::FocusWindow($script:MainHandle)
        Start-Sleep -Milliseconds 250
    }
}

function Invoke-ElementClick {
    param($Button, [switch]$PreferMouse)
    if (-not $Button) { return $false }
    if (-not $PreferMouse) {
        try {
            $pattern = $Button.Element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
            $pattern.Invoke()
            return $true
        } catch { }
    }
    try {
        Focus-MainWindow
        $x = [int](($Button.Rect.Left + $Button.Rect.Right) / 2)
        $y = [int](($Button.Rect.Top + $Button.Rect.Bottom) / 2)
        Save-CursorPosition
        [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point $x, $y
        Start-Sleep -Milliseconds 120
        [SimplifiedUiSmokeNative]::mouse_event([SimplifiedUiSmokeNative]::LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 70
        [SimplifiedUiSmokeNative]::mouse_event([SimplifiedUiSmokeNative]::LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 250
        Restore-CursorPosition
        return $true
    } catch { return $false }
}

function Send-VirtualKey {
    param([IntPtr]$Handle, [byte]$Key)
    if ($Handle -eq [IntPtr]::Zero) {
        if ($Key -eq [SimplifiedUiSmokeNative]::ESCAPE) {
            [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        } elseif ($Key -eq [SimplifiedUiSmokeNative]::RETURN) {
            [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
        }
        Start-Sleep -Milliseconds 150
        return
    }
    [SimplifiedUiSmokeNative]::FocusWindow($Handle)
    Start-Sleep -Milliseconds 250
    [SimplifiedUiSmokeNative]::keybd_event($Key, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [SimplifiedUiSmokeNative]::keybd_event($Key, 0, [SimplifiedUiSmokeNative]::KEYUP, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150
}

function Invoke-LeftDrag {
    param([int]$StartX, [int]$StartY, [int]$EndX, [int]$EndY)
    Save-CursorPosition
    [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point $StartX, $StartY
    Start-Sleep -Milliseconds 250
    [SimplifiedUiSmokeNative]::mouse_event([SimplifiedUiSmokeNative]::LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150
    for ($i = 1; $i -le 12; $i++) {
        $x = [int][Math]::Round($StartX + (($EndX - $StartX) * $i / 12))
        $y = [int][Math]::Round($StartY + (($EndY - $StartY) * $i / 12))
        [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point $x, $y
        Start-Sleep -Milliseconds 35
    }
    Start-Sleep -Milliseconds 200
    [SimplifiedUiSmokeNative]::mouse_event([SimplifiedUiSmokeNative]::LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 300
    Restore-CursorPosition
}

function Wait-MainWindow {
    param([int]$ProcessId, [int]$TimeoutSeconds = 30)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $windows = @(Get-ProcessWindows $ProcessId)

        # Prefer the real main window. Context-menu popups and the region
        # overlay are separate top-level windows and must not replace it.
        foreach ($window in $windows) {
            if ((Get-UiaClass $window) -eq 'MainWindow' -and (Get-UiaRect $window)) {
                return $window
            }
        }

        foreach ($window in $windows) {
            $className = Get-UiaClass $window
            $name = Get-UiaName $window
            if (-not (Get-UiaRect $window)) { continue }
            if ($name -match '^Stohs( \d|$)' -and
                $className -notin @('TaskSettingsWindow','ApplicationSettingsWindow','AfterCaptureWindow','RegionCaptureWindow','MessageBoxWindow','StartScreenWindow') -and
                $className -notlike '*Popup*' -and
                @(Get-Descendants $window ([Windows.Automation.ControlType]::Button)).Count -gt 0) {
                return $window
            }
        }
        Start-Sleep -Milliseconds 250
    }
    throw 'Stohs main window did not appear.'
}

function Wait-WindowByClassOrTitle {
    param([int]$ProcessId, [string[]]$ClassNames, [string[]]$TitleLabels, [int]$TimeoutSeconds = 20)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        foreach ($window in @(Get-ProcessWindows $ProcessId)) {
            $className = Get-UiaClass $window
            $name = Get-UiaName $window
            if (-not (Get-UiaRect $window)) { continue }
            if ($ClassNames -contains $className) { return $window }
            if (Test-LabelContains $name $TitleLabels) { return $window }
        }
        Start-Sleep -Milliseconds 250
    }
    return $null
}

function Wait-WindowClosed {
    param([int]$ProcessId, [string]$ClassName, [int]$TimeoutSeconds = 10)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $found = @(Get-ProcessWindows $ProcessId | Where-Object { (Get-UiaClass $_) -eq $ClassName })
        if ($found.Count -eq 0) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

function Close-UiaWindow {
    param($Element)
    try {
        $Element.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
        return $true
    } catch { return $false }
}

function Dismiss-BlockingWindows {
    param([int]$ProcessId)
    $dismissed = @()
    foreach ($window in @(Get-ProcessWindows $ProcessId)) {
        $className = Get-UiaClass $window
        if ($className -eq 'StartScreenWindow') {
            [void](Close-UiaWindow $window)
            $dismissed += (Get-UiaName $window)
        } elseif ($className -eq 'MessageBoxWindow') {
            $button = @(Get-Descendants $window ([Windows.Automation.ControlType]::Button)) | Select-Object -First 1
            if ($button) {
                try { $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() } catch { [void](Close-UiaWindow $window) }
            } else {
                [void](Close-UiaWindow $window)
            }
            $dismissed += (Get-UiaName $window)
        }
    }
    if ($dismissed.Count -gt 0) { Start-Sleep -Milliseconds 500 }
    return $dismissed
}

function Get-VirtualScreen {
    return [System.Windows.Forms.SystemInformation]::VirtualScreen
}

function Save-ScreenRect {
    param($Rect, [string]$Path)
    $virtual = Get-VirtualScreen
    $left = [Math]::Max([int]$Rect.Left, $virtual.Left)
    $top = [Math]::Max([int]$Rect.Top, $virtual.Top)
    $right = [Math]::Min([int]$Rect.Right, $virtual.Right)
    $bottom = [Math]::Min([int]$Rect.Bottom, $virtual.Bottom)
    if ($right -le $left -or $bottom -le $top) { throw 'Screenshot rectangle is empty.' }
    $bitmap = New-Object System.Drawing.Bitmap ($right - $left), ($bottom - $top)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try { $graphics.CopyFromScreen($left, $top, 0, 0, $bitmap.Size) } finally { $graphics.Dispose() }
    try { $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png) } finally { $bitmap.Dispose() }
    return $Path
}

function Save-WindowScreenshot {
    param($Element, [string]$Path)
    $rect = Get-UiaRect $Element
    if (-not $rect) { throw 'The window has no visible rectangle.' }
    $handle = Get-WindowHandle $Element
    if ($handle -ne [IntPtr]::Zero) {
        [SimplifiedUiSmokeNative]::FocusWindow($handle)
        Start-Sleep -Milliseconds 300
    }
    return Save-ScreenRect $rect $Path
}

function Save-MenuScreenshot {
    param($MainRect, $MenuItems, [string]$Path)
    $left = $MainRect.Left; $top = $MainRect.Top; $right = $MainRect.Right; $bottom = $MainRect.Bottom
    foreach ($item in @($MenuItems)) {
        $left = [Math]::Min($left, $item.Rect.Left); $top = [Math]::Min($top, $item.Rect.Top)
        $right = [Math]::Max($right, $item.Rect.Right); $bottom = [Math]::Max($bottom, $item.Rect.Bottom)
    }
    $rect = [pscustomobject]@{ Left = $left - 12; Top = $top - 12; Right = $right + 12; Bottom = $bottom + 12; Width = $right - $left + 24; Height = $bottom - $top + 24 }
    return Save-ScreenRect $rect $Path
}

function Get-PngFiles {
    param([string]$Folder)
    $result = @()
    if (-not [System.IO.Directory]::Exists($Folder)) { return $result }
    try {
        foreach ($path in [System.IO.Directory]::GetFiles($Folder, '*.png', [System.IO.SearchOption]::AllDirectories)) {
            $info = New-Object System.IO.FileInfo $path
            if ($info.Length -gt 0) {
                $result += [pscustomobject]@{ Path = $info.FullName; Length = [long]$info.Length; LastWriteTime = $info.LastWriteTime; LastWriteTimeUtc = $info.LastWriteTimeUtc }
            }
        }
    } catch { }
    return $result
}

function Get-PngSnapshot {
    param([string]$Folder)
    $snapshot = @{}
    foreach ($file in @(Get-PngFiles $Folder)) { $snapshot[$file.Path] = $file.LastWriteTimeUtc }
    return $snapshot
}

function Get-NewPngFiles {
    param([string]$Folder, [hashtable]$Before, [datetime]$NotBefore)
    $cutoff = $NotBefore.ToUniversalTime().AddSeconds(-2)
    $result = @()
    foreach ($file in @(Get-PngFiles $Folder)) {
        if ((-not $Before.ContainsKey($file.Path)) -or ($file.LastWriteTimeUtc -gt $cutoff)) { $result += $file }
    }
    return @($result | Sort-Object LastWriteTimeUtc -Descending)
}

function Get-NewestPng {
    param([string]$Folder)
    $files = @(Get-PngFiles $Folder | Sort-Object LastWriteTimeUtc -Descending)
    if ($files.Count -eq 0) { return $null }
    return $files[0]
}

function Get-PngDimensions {
    param([string]$Path)
    $stream = $null; $image = $null
    try {
        $stream = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $image = [System.Drawing.Image]::FromStream($stream)
        return [pscustomobject]@{ Width = [int]$image.Width; Height = [int]$image.Height }
    } finally {
        if ($image) { $image.Dispose() }
        if ($stream) { $stream.Dispose() }
    }
}

function Test-RectCoversScreen {
    param($Rect)
    if (-not $Rect) { return $false }
    foreach ($screen in [System.Windows.Forms.Screen]::AllScreens) {
        $bounds = $screen.Bounds
        $left = [Math]::Max($Rect.Left, $bounds.Left); $top = [Math]::Max($Rect.Top, $bounds.Top)
        $right = [Math]::Min($Rect.Right, $bounds.Right); $bottom = [Math]::Min($Rect.Bottom, $bounds.Bottom)
        if ($right -le $left -or $bottom -le $top) { continue }
        $area = [double]($right - $left) * [double]($bottom - $top)
        $screenArea = [double]$bounds.Width * [double]$bounds.Height
        if ($screenArea -gt 0 -and ($area / $screenArea) -ge 0.80) { return $true }
    }
    return $false
}

function Get-RegionCaptureWindow {
    param([int]$ProcessId)
    foreach ($window in @(Get-ProcessWindows $ProcessId)) {
        $className = Get-UiaClass $window
        $name = Get-UiaName $window
        $rect = Get-UiaRect $window
        if (-not $rect) { continue }
        if ($className -eq 'RegionCaptureWindow' -or ($rect -and (Test-RectCoversScreen $rect) -and (Test-LabelContains $name $script:UiLabels.RegionWindowTitle))) {
            return [pscustomobject]@{ Element = $window; Handle = (Get-WindowHandle $window); Rect = $rect; Title = $name; ClassName = $className }
        }
    }
    return $null
}

function Wait-RegionCaptureWindow {
    param([int]$ProcessId, [int]$TimeoutSeconds = 25)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $region = Get-RegionCaptureWindow $ProcessId
        if ($region) { return $region }
        Start-Sleep -Milliseconds 250
    }
    return $null
}

function Wait-RegionWindowClosed {
    param([int]$ProcessId, [int]$TimeoutSeconds = 10)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if (-not (Get-RegionCaptureWindow $ProcessId)) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

function Get-ClipboardImageInfo {
    $hasImage = $false
    foreach ($format in @(2, 8, 17)) {
        try { if ([SimplifiedUiSmokeNative]::IsClipboardFormatAvailable([uint32]$format)) { $hasImage = $true; break } } catch { }
    }
    if (-not $hasImage) {
        try {
            $image = Get-Clipboard -Format Image -ErrorAction Stop
            if ($null -ne $image) {
                $hasImage = $true
                if ($image -is [System.IDisposable]) { $image.Dispose() }
            }
        } catch { }
    }
    return [pscustomobject]@{ HasImage = $hasImage }
}

function Wait-ClipboardImage {
    param([int]$TimeoutSeconds = 10)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $info = Get-ClipboardImageInfo
        if ($info.HasImage) { return $info }
        Start-Sleep -Milliseconds 300
    }
    return [pscustomobject]@{ HasImage = $false }
}

function Test-AfterCaptureWindow {
    param($Window)
    $className = Get-UiaClass $Window
    $name = Get-UiaName $Window
    $rect = Get-UiaRect $Window
    if (-not $rect) { return $false }
    if ($className -eq 'AfterCaptureWindow') { return $true }
    if ($className -in @('MainWindow','TaskSettingsWindow','ApplicationSettingsWindow','RegionCaptureWindow','MessageBoxWindow','StartScreenWindow')) { return $false }
    $nameMatches = (Test-LabelContains $name $script:UiLabels.AfterCaptureTitle) -or (Test-LabelContains $name $script:UiLabels.EditorWindowTitle) -or ($name -match '(?i)after capture|image editor|editor')
    if (-not $nameMatches) { return $false }
    $windowProcessId = Get-UiaProcessId $Window
    if ($windowProcessId -eq 0) { return $false }
    if ($script:Process -and $windowProcessId -ne $script:Process.Id) {
        try {
            $windowProcess = Get-Process -Id $windowProcessId -ErrorAction Stop
            if ($windowProcess.ProcessName -notmatch '^Stohs') { return $false }
        } catch { return $false }
    }
    return $true
}

function Test-HandleVisible {
    param([IntPtr]$Handle)
    if ($Handle -eq [IntPtr]::Zero) { return $false }
    foreach ($window in @(Get-AllWindows)) {
        try {
            if ([IntPtr]$window.Current.NativeWindowHandle -eq $Handle -and (Get-UiaRect $window)) {
                return $true
            }
        } catch { }
    }
    return $false
}

function Handle-AfterCaptureWindows {
    $actions = @()
    foreach ($window in @(Get-AllWindows)) {
        if (-not (Test-AfterCaptureWindow $window)) { continue }
        $handle = Get-WindowHandle $window
        if ($handle -eq [IntPtr]::Zero) { continue }
        $key = $handle.ToInt64()
        if ($script:HandledAfterCapture.ContainsKey($key)) { continue }
        $script:HandledAfterCapture[$key] = $true
        $title = Get-UiaName $window
        [SimplifiedUiSmokeNative]::FocusWindow($handle)
        $invoked = $false
        foreach ($button in @(Get-LabeledButtons $window)) {
            if (Test-LabelEquals $button.Label $script:UiLabels.AfterCaptureContinue) {
                try { $button.Element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); $invoked = $true; break } catch { }
            }
        }
        if (-not $invoked) { Send-VirtualKey $handle ([SimplifiedUiSmokeNative]::RETURN) }
        Start-Sleep -Milliseconds 900
        if (Test-HandleVisible $handle) {
            Send-VirtualKey $handle ([SimplifiedUiSmokeNative]::ESCAPE)
            $actions += "Escape fallback for '$title'"
            Add-Result '8. After-capture/editor handling' 'WARN' "Window '$title' did not close with Continue/Enter; sent Escape."
        } else {
            $actions += "Continue/Enter for '$title'"
        }
        [void]$script:AfterCaptureActions.Add(($actions -join '; '))
        break
    }
    return $actions
}

function Expand-AllTreeItems {
    param($Window)
    for ($pass = 0; $pass -lt 3; $pass++) {
        $changed = $false
        foreach ($item in @(Get-Descendants $Window ([Windows.Automation.ControlType]::TreeItem))) {
            try {
                $pattern = $item.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern)
                if ($pattern.Current.ExpandCollapseState -eq [Windows.Automation.ExpandCollapseState]::Collapsed) { $pattern.Expand(); $changed = $true }
            } catch { }
        }
        if (-not $changed) { break }
        Start-Sleep -Milliseconds 250
    }
}

function Get-SettingsNavigationLabels {
    param($Window)
    Expand-AllTreeItems $Window
    $labels = New-Object System.Collections.ArrayList
    foreach ($controlType in @([Windows.Automation.ControlType]::TreeItem, [Windows.Automation.ControlType]::ListItem)) {
        foreach ($item in @(Get-Descendants $Window $controlType)) {
            $label = Get-ElementLabel $item
            if ($label -and -not $labels.Contains($label)) { [void]$labels.Add($label) }
        }
    }
    return $labels.ToArray()
}

function Test-NavigationLabels {
    param(
        [string]$Step,
        [string[]]$Available,
        $Required,
        $Removed,
        [string]$RequiredStep = '',
        [string]$RemovedStep = ''
    )
    if (-not $RequiredStep) { $RequiredStep = "$Step required labels" }
    if (-not $RemovedStep) { $RemovedStep = "$Step removed labels" }
    $missing = @(); $found = @()
    foreach ($item in @($Required)) {
        $match = @($Available | Where-Object { Test-LabelEquals $_ $item.Labels }) | Select-Object -First 1
        if ($match) { $found += ("{0} -> '{1}'" -f $item.Display, $match) } else { $missing += $item.Display }
    }
    if ($missing.Count -eq 0) {
        Add-Result $RequiredStep 'PASS' ("Found: " + ($found -join '; '))
    } else {
        Add-Result $RequiredStep 'FAIL' ("Missing: " + ($missing -join ', ') + ". Available: " + ($Available -join ', '))
    }
    $removedFound = @()
    foreach ($item in @($Removed)) {
        $mode = 'Contains'
        if ($item.ContainsKey('Mode')) { $mode = [string]$item.Mode }
        $match = @($Available | Where-Object {
            if ($mode -eq 'Equals') { Test-LabelEquals $_ $item.Labels } else { Test-LabelContains $_ $item.Labels }
        }) | Select-Object -First 1
        if ($match) { $removedFound += ("{0} -> '{1}'" -f $item.Display, $match) }
    }
    if ($removedFound.Count -eq 0) {
        Add-Result $RemovedStep 'PASS' 'No removed labels found.'
    } else {
        Add-Result $RemovedStep 'FAIL' ("Found: " + ($removedFound -join '; ') + ". Available: " + ($Available -join ', '))
    }
}

function Get-VisibleMenuItems {
    $items = @()
    try {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::MenuItem)
        $collection = [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
        foreach ($item in $collection) {
            try { if ($item.Current.IsOffscreen) { continue } } catch { continue }
            $rect = Get-UiaRect $item
            if (-not $rect) { continue }
            if ($script:MainRect) {
                if ($rect.Right -lt ($script:MainRect.Left - 80) -or
                    $rect.Left -gt ($script:MainRect.Right + 800) -or
                    $rect.Bottom -lt ($script:MainRect.Top - 80) -or
                    $rect.Top -gt ($script:MainRect.Bottom + 800)) {
                    continue
                }
            }
            $label = Get-ElementLabel $item
            if (-not $label) { continue }
            $items += [pscustomobject]@{ Element = $item; Label = $label; Rect = $rect }
        }
    } catch { }
    return $items
}

function Wait-CaptureMenuItems {
    param([int]$TimeoutSeconds = 10)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $items = @(Get-VisibleMenuItems)
        foreach ($item in $items) {
            if ((Test-LabelEquals $item.Label $script:UiLabels.MenuRegion) -or (Test-LabelEquals $item.Label $script:UiLabels.MenuWindow) -or (Test-LabelEquals $item.Label $script:UiLabels.MenuMonitor)) {
                return $items
            }
        }
        Start-Sleep -Milliseconds 200
    }
    return @()
}

function Close-OpenMenu {
    # Dismiss the popup by clicking an empty part of the main window. Escape
    # would reach the main window and close it, because MainWindow closes on
    # Escape when the popup does not hold keyboard focus.
    if (@(Get-VisibleMenuItems).Count -gt 0 -and $script:MainRect) {
        $x = [int]($script:MainRect.Left + 120)
        $y = [int]($script:MainRect.Bottom - 60)
        Save-CursorPosition
        [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point $x, $y
        Start-Sleep -Milliseconds 120
        [SimplifiedUiSmokeNative]::mouse_event([SimplifiedUiSmokeNative]::LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 70
        [SimplifiedUiSmokeNative]::mouse_event([SimplifiedUiSmokeNative]::LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 300
        Restore-CursorPosition
    }
    for ($i = 0; $i -lt 10; $i++) {
        if (@(Get-VisibleMenuItems).Count -eq 0) { break }
        Start-Sleep -Milliseconds 200
    }
    [void](Refresh-MainElement)
}

function Find-ExistingStohsProcess {
    $processes = @(Get-Process -Name 'Stohs' -ErrorAction SilentlyContinue)
    if ($processes.Count -eq 0) { return $null }
    foreach ($process in $processes) {
        foreach ($window in @(Get-ProcessWindows $process.Id)) {
            $className = Get-UiaClass $window
            $name = Get-UiaName $window
            if ($className -eq 'MainWindow' -or $name -match '^Stohs( \d|$)') { return $process }
        }
    }
    return $processes | Sort-Object StartTime | Select-Object -First 1
}

function Start-StohsProcess {
    if ($ReuseExisting) {
        $existing = Find-ExistingStohsProcess
        if ($existing) {
            Add-Note "Reused existing Stohs process PID $($existing.Id). The test assumes it uses the portable data folder."
            return $existing
        }
        Add-Result '0. Launch Stohs' 'WARN' 'ReuseExisting was requested but no Stohs process was found; launching a new one.'
    }
    Write-Host "Launching $script:Exe -portable -NoHotkeys"
    $process = Start-Process -FilePath $script:Exe -ArgumentList @('-portable', '-NoHotkeys') -WorkingDirectory $script:ExeDir -PassThru
    Start-Sleep -Seconds 2
    if ($process.HasExited) {
        if (-not $NoReuseFallback) {
            $existing = Find-ExistingStohsProcess
            if ($existing) {
                Add-Result '0. Launch Stohs' 'WARN' "The new process exited; reused existing PID $($existing.Id)."
                return $existing
            }
        }
        throw 'Stohs exited immediately and no existing process was found.'
    }

    # A command-line forwarder can stay alive briefly when another instance is
    # already running. Prefer the existing instance if this PID never shows a
    # main window.
    try {
        $null = Wait-MainWindow $process.Id 5
    } catch {
        if (-not $NoReuseFallback) {
            $existing = Find-ExistingStohsProcess
            if ($existing -and $existing.Id -ne $process.Id) {
                Add-Result '0. Launch Stohs' 'WARN' "Reused existing PID $($existing.Id) because the new PID did not show a main window."
                return $existing
            }
        }
    }

    Add-Result '0. Launch Stohs' 'PASS' "Started PID $($process.Id)."
    return $process
}

function Ensure-MainWindow {
    param([int]$ProcessId)
    $main = $null
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline -and -not $main) {
        $dismissed = @(Dismiss-BlockingWindows $ProcessId)
        if ($dismissed.Count -gt 0) { Add-Note ("Dismissed: " + ($dismissed -join ', ')) }
        try { $main = Wait-MainWindow $ProcessId 2 } catch { }
        if (-not $main) { Start-Sleep -Milliseconds 250 }
    }
    if (-not $main) {
        $forwarder = Start-Process -FilePath $script:Exe -ArgumentList @('-portable') -WorkingDirectory $script:ExeDir -PassThru
        [void]$forwarder.WaitForExit(5000)
        $deadline = (Get-Date).AddSeconds(20)
        while ((Get-Date) -lt $deadline -and -not $main) {
            try { $main = Wait-MainWindow $ProcessId 2 } catch { }
            if (-not $main) { Start-Sleep -Milliseconds 250 }
        }
    }
    if (-not $main) { throw 'Stohs main window did not appear.' }
    $dismissed = @(Dismiss-BlockingWindows $ProcessId)
    if ($dismissed.Count -gt 0) { Add-Note ("Dismissed: " + ($dismissed -join ', ')) }
    $script:MainElement = $main
    $script:MainHandle = Get-WindowHandle $main -AllowMainFallback
    if ($script:MainHandle -eq [IntPtr]::Zero -and $script:Process) {
        try {
            $process = Get-Process -Id $script:Process.Id -ErrorAction Stop
            if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
                $script:MainHandle = [IntPtr]$process.MainWindowHandle
            }
        } catch { }
    }
    $script:MainRect = Get-UiaRect $main
    if ($script:MainHandle -ne [IntPtr]::Zero) {
        [SimplifiedUiSmokeNative]::FocusWindow($script:MainHandle)
        Start-Sleep -Milliseconds 300
    }
    if (-not $script:MainRect) { throw 'The main window has no visible rectangle.' }
    return $main
}

function Exit-StohsApp {
    if (-not $script:Process) { return }
    if ($KeepRunning) {
        Add-Result '9. Exit Stohs' 'SKIP' 'KeepRunning was specified; Stohs was left running.'
        return
    }
    try {
        $script:Process.Refresh()
        if ($script:Process.HasExited) {
            Add-Result '9. Exit Stohs' 'PASS' 'Stohs had already exited.'
            return
        }
    } catch {
        Add-Result '9. Exit Stohs' 'PASS' 'Stohs process is no longer running.'
        return
    }
    try {
        $forwarder = Start-Process -FilePath $script:Exe -ArgumentList @('-portable', '-ExitStohs') -WorkingDirectory $script:ExeDir -PassThru
        [void]$forwarder.WaitForExit(5000)
    } catch { Add-Note "Could not start -ExitStohs: $($_.Exception.Message)" }
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        try {
            $script:Process.Refresh()
            if ($script:Process.HasExited) { Add-Result '9. Exit Stohs' 'PASS' 'Stohs exited gracefully with -ExitStohs.'; return }
        } catch { Add-Result '9. Exit Stohs' 'PASS' 'Stohs process is no longer running.'; return }
        Start-Sleep -Milliseconds 250
    }
    Add-Result '9. Exit Stohs' 'WARN' 'Stohs did not exit within 10 seconds after -ExitStohs.'
}

function Step-MainNavigation {
    $buttons = @(Get-LabeledButtons $script:MainElement)
    if ($buttons.Count -eq 0) { throw 'No labeled buttons were found in the main window.' }
    $labels = @($buttons | ForEach-Object { $_.Label })
    Test-NavigationLabels `
        '1-2. Main navigation' `
        $labels `
        $script:MainRequired `
        $script:MainRemoved `
        '1. Main navigation contains simplified entries' `
        '2. Main navigation hides removed entries'
    if (@($labels | Where-Object { $_ -match '[^\x00-\x7F]' }).Count -gt 0) { $script:DetectedLanguage = 'Vietnamese' } else { $script:DetectedLanguage = 'English' }
}

function Step-QuickCapture {
    $buttons = @(Get-LabeledButtons $script:MainElement)
    $required = @(
        @{ Display = 'Region'; Labels = $script:UiLabels.QuickRegion }
        @{ Display = 'Window'; Labels = $script:UiLabels.QuickWindow }
        @{ Display = 'Monitor'; Labels = $script:UiLabels.QuickMonitor }
        @{ Display = 'Screen recording'; Labels = $script:UiLabels.QuickRecording }
        @{ Display = 'GIF'; Labels = $script:UiLabels.QuickGif }
    )
    $missing = @(); $found = @(); $regionButton = $null
    foreach ($item in $required) {
        $match = @($buttons | Where-Object { Test-LabelEquals $_.Label $item.Labels }) | Select-Object -First 1
        if ($match) { $found += ("{0} -> '{1}'" -f $item.Display, $match.Label); if ($item.Display -eq 'Region') { $regionButton = $match } } else { $missing += $item.Display }
    }
    if ($missing.Count -eq 0) { Add-Result '3a. Quick capture buttons' 'PASS' ("Found: " + ($found -join '; ')) } else { Add-Result '3a. Quick capture buttons' 'FAIL' ("Missing: " + ($missing -join ', ')) }
    if (-not $regionButton) { Add-Result '3b. Region quick capture opens' 'FAIL' 'The Region button was not found.'; return }
    $before = Get-PngSnapshot $script:ScreenshotsFolder
    $stepStart = Get-Date
    Focus-MainWindow
    [void](Invoke-ElementClick $regionButton)
    $region = Wait-RegionCaptureWindow $script:Process.Id 25
    if (-not $region) { [void](Invoke-ElementClick $regionButton -PreferMouse); $region = Wait-RegionCaptureWindow $script:Process.Id 25 }
    if (-not $region) { Add-Result '3b. Region quick capture opens' 'FAIL' 'The region capture window did not open.'; return }
    Add-Result '3b. Region quick capture opens' 'PASS' ("Region window: " + $region.Title)
    Send-VirtualKey $region.Handle ([SimplifiedUiSmokeNative]::ESCAPE)
    $closed = Wait-RegionWindowClosed $script:Process.Id 10
    if (-not $closed) { [void](Close-UiaWindow $region.Element); [void](Wait-RegionWindowClosed $script:Process.Id 5); Add-Result '3c. Escape closes without a new PNG' 'FAIL' 'The region window did not close after Escape.'; return }
    Start-Sleep -Milliseconds 1500
    $newFiles = @(Get-NewPngFiles $script:ScreenshotsFolder $before $stepStart)
    if ($newFiles.Count -eq 0) { Add-Result '3c. Escape closes without a new PNG' 'PASS' 'Region window closed and no new PNG was created.' } else { Add-Result '3c. Escape closes without a new PNG' 'FAIL' ("Escape created: " + (($newFiles | ForEach-Object { $_.Path }) -join ', ')) }
    try { $script:MainElement = Wait-MainWindow $script:Process.Id 20; $script:MainHandle = Get-WindowHandle $script:MainElement -AllowMainFallback; $script:MainRect = Get-UiaRect $script:MainElement; Focus-MainWindow } catch { }
}

function Step-CaptureMenu {
    $first = Find-FirstNavigationButton $script:MainElement
    if (-not $first) { Add-Result '4. Capture menu' 'FAIL' 'The first navigation item was not found.'; return }
    Focus-MainWindow
    [void](Invoke-ElementClick $first -PreferMouse)
    $items = @(Wait-CaptureMenuItems 10)
    if ($items.Count -eq 0) { Add-Result '4. Capture menu' 'FAIL' 'The Capture menu did not open.'; return }
    try { $path = Join-Path $script:OutDir '02-capture-menu.png'; [void](Save-MenuScreenshot $script:MainRect $items $path); Add-Artifact $path } catch { Add-Result '4a. Capture menu screenshot' 'FAIL' $_.Exception.Message }
    $labels = @($items | ForEach-Object { $_.Label })
    $required = @(
        @{ Display = 'Region'; Labels = $script:UiLabels.MenuRegion }
        @{ Display = 'Window'; Labels = $script:UiLabels.MenuWindow }
        @{ Display = 'Monitor'; Labels = $script:UiLabels.MenuMonitor }
        @{ Display = 'Screen recording'; Labels = $script:UiLabels.MenuRecording }
        @{ Display = 'GIF'; Labels = $script:UiLabels.MenuGif }
    )
    $removed = @(
        @{ Display = 'AutoCapture'; Labels = $script:UiLabels.MenuRemovedAutoCapture }
        @{ Display = 'Upload'; Labels = $script:UiLabels.MenuRemovedUpload }
        @{ Display = 'Transparent region'; Labels = $script:UiLabels.MenuRemovedTransparent }
        @{ Display = 'Last region'; Labels = $script:UiLabels.MenuRemovedLastRegion }
    )
    Test-NavigationLabels '4. Capture menu' $labels $required $removed
    Close-OpenMenu
}

function Open-SettingsWindow {
    param([string[]]$ButtonLabels, [string[]]$ClassNames, [string[]]$TitleLabels, [string]$Step)
    $button = Find-LabeledButton $script:MainElement $ButtonLabels
    if (-not $button) {
        [void](Refresh-MainElement)
        $button = Find-LabeledButton $script:MainElement $ButtonLabels
    }
    if (-not $button) {
        $available = @(Get-LabeledButtons $script:MainElement | ForEach-Object { $_.Label })
        Add-Note ("$Step available main labels: " + ($available -join ' | '))
        Add-Result $Step 'FAIL' 'The navigation button was not found.'
        return $null
    }
    Focus-MainWindow
    [void](Invoke-ElementClick $button)
    $window = Wait-WindowByClassOrTitle $script:Process.Id $ClassNames $TitleLabels 8
    if (-not $window) { [void](Invoke-ElementClick $button -PreferMouse); $window = Wait-WindowByClassOrTitle $script:Process.Id $ClassNames $TitleLabels 15 }
    if (-not $window) { Add-Result $Step 'FAIL' 'The settings window did not open.'; return $null }
    Start-Sleep -Milliseconds 800
    return $window
}

function Step-TaskSettings {
    $window = Open-SettingsWindow $script:UiLabels.MainTaskSettings @('TaskSettingsWindow') $script:UiLabels.MainTaskSettings '5. Task Settings navigation'
    if (-not $window) { return }
    $labels = @(Get-SettingsNavigationLabels $window)
    try { $path = Join-Path $script:OutDir '03-task-settings.png'; [void](Save-WindowScreenshot $window $path); Add-Artifact $path } catch { Add-Result '5a. Task Settings screenshot' 'FAIL' $_.Exception.Message }
    Test-NavigationLabels '5. Task Settings navigation' $labels $script:TaskRequired $script:TaskRemoved
    [void](Close-UiaWindow $window)
    [void](Wait-WindowClosed $script:Process.Id 'TaskSettingsWindow' 10)
    try { $script:MainElement = Wait-MainWindow $script:Process.Id 15; $script:MainHandle = Get-WindowHandle $script:MainElement -AllowMainFallback; $script:MainRect = Get-UiaRect $script:MainElement; Focus-MainWindow } catch { }
}

function Step-ApplicationSettings {
    $window = Open-SettingsWindow $script:UiLabels.MainApplicationSettings @('ApplicationSettingsWindow') $script:UiLabels.MainApplicationSettings '6. Application Settings navigation'
    if (-not $window) { return }
    $labels = @(Get-SettingsNavigationLabels $window)
    try { $path = Join-Path $script:OutDir '04-application-settings.png'; [void](Save-WindowScreenshot $window $path); Add-Artifact $path } catch { Add-Result '6a. Application Settings screenshot' 'FAIL' $_.Exception.Message }
    Test-NavigationLabels '6. Application Settings navigation' $labels $script:AppRequired $script:AppRemoved
    [void](Close-UiaWindow $window)
    [void](Wait-WindowClosed $script:Process.Id 'ApplicationSettingsWindow' 10)
    try { $script:MainElement = Wait-MainWindow $script:Process.Id 15; $script:MainHandle = Get-WindowHandle $script:MainElement -AllowMainFallback; $script:MainRect = Get-UiaRect $script:MainElement; Focus-MainWindow } catch { }
}

function Wait-CapturePng {
    param([hashtable]$Before, [datetime]$NotBefore, [int]$TimeoutSeconds = 30)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        [void](Handle-AfterCaptureWindows)
        $files = @(Get-NewPngFiles $script:ScreenshotsFolder $Before $NotBefore)
        if ($files.Count -gt 0) { return $files[0] }
        Start-Sleep -Milliseconds 300
    }
    return $null
}

function Step-CaptureFlow {
    $before = Get-PngSnapshot $script:ScreenshotsFolder
    $stepStart = Get-Date
    $clipboardBefore = [SimplifiedUiSmokeNative]::GetClipboardSequenceNumber()
    Add-Assumption 'The portable screenshots folder is <exe>\Stohs\Screenshots.'
    Add-Assumption 'The default after-capture job includes SaveImageToFile and CopyImageToClipboard.'
    Add-Assumption 'RegionCapture QuickCapture is expected true; if false, the test presses Enter.'
    if (Test-Path -LiteralPath $script:ConfigPath) {
        try {
            $config = [System.IO.File]::ReadAllText($script:ConfigPath, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
            if ($config.Language) { Add-Note "ApplicationConfig Language: $($config.Language)" }
            if ($config.DefaultTaskSettings.AfterCaptureJob) {
                $afterCaptureJob = [string]$config.DefaultTaskSettings.AfterCaptureJob
                Add-Note "Default AfterCaptureJob: $afterCaptureJob"
                if ($afterCaptureJob -notmatch 'SaveImageToFile' -or $afterCaptureJob -notmatch 'CopyImageToClipboard') {
                    Add-Note 'Default AfterCaptureJob does not clearly include both SaveImageToFile and CopyImageToClipboard.'
                }
            }
            if ($config.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.QuickCapture -ne $null) { Add-Note "RegionCapture QuickCapture: $($config.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.QuickCapture)" }
            if ($config.UseCustomScreenshotsPath -eq $true -and $config.CustomScreenshotsPath) { Add-Note "Custom screenshots path configured: $($config.CustomScreenshotsPath)" }
        } catch { Add-Note "Could not read ApplicationConfig.json: $($_.Exception.Message)" }
    }
    Focus-MainWindow
    $forwarder = Start-Process -FilePath $script:Exe -ArgumentList @('-portable', '-NoHotkeys', '-RectangleRegion') -WorkingDirectory $script:ExeDir -PassThru
    if (-not $forwarder.WaitForExit(15000)) { throw 'The -RectangleRegion forwarder did not exit.' }
    $region = Wait-RegionCaptureWindow $script:Process.Id 30
    if (-not $region) { Add-Result '7. RectangleRegion save/copy flow' 'FAIL' 'The region capture window did not open.'; return }
    $rect = $region.Rect
    if ($rect.Width -lt 360 -or $rect.Height -lt 260) { Add-Result '7. RectangleRegion save/copy flow' 'FAIL' 'The region window is too small for a 300x200 drag.'; Send-VirtualKey $region.Handle ([SimplifiedUiSmokeNative]::ESCAPE); return }
    $startX = [int]($rect.Left + [Math]::Max(40, $rect.Width * 0.20))
    $startY = [int]($rect.Top + [Math]::Max(40, $rect.Height * 0.20))
    if (($startX + 300) -gt ($rect.Right - 20)) { $startX = [int]($rect.Right - 320) }
    if (($startY + 200) -gt ($rect.Bottom - 20)) { $startY = [int]($rect.Bottom - 220) }
    $startX = [Math]::Max($startX, [int]$rect.Left + 20); $startY = [Math]::Max($startY, [int]$rect.Top + 20)
    Add-Note ("Region drag: {0},{1} -> {2},{3}" -f $startX, $startY, ($startX + 300), ($startY + 200))
    Invoke-LeftDrag $startX $startY ($startX + 300) ($startY + 200)
    $closed = Wait-RegionWindowClosed $script:Process.Id 8
    if (-not $closed) { Send-VirtualKey $region.Handle ([SimplifiedUiSmokeNative]::RETURN); $closed = Wait-RegionWindowClosed $script:Process.Id 10 }
    if (-not $closed) { Send-VirtualKey $region.Handle ([SimplifiedUiSmokeNative]::ESCAPE); Add-Result '7. RectangleRegion save/copy flow' 'FAIL' 'The region window did not close after the drag.'; return }
    $newPng = Wait-CapturePng $before $stepStart 30
    if (-not $newPng) { Add-Result '7. RectangleRegion save/copy flow' 'FAIL' 'No new PNG appeared in the screenshots folder.'; return }
    $newest = Get-NewestPng $script:ScreenshotsFolder
    if ($newest -and $newest.LastWriteTimeUtc -gt $newPng.LastWriteTimeUtc -and -not $before.ContainsKey($newest.Path)) { $newPng = $newest }
    $dimensions = $null
    for ($attempt = 0; $attempt -lt 10 -and -not $dimensions; $attempt++) {
        try { $dimensions = Get-PngDimensions $newPng.Path } catch { Start-Sleep -Milliseconds 250 }
    }
    if (-not $dimensions) { Add-Result '7. RectangleRegion save/copy flow' 'FAIL' "Could not read PNG dimensions: $($newPng.Path)"; return }
    if ([Math]::Abs($dimensions.Width - 300) -le 8 -and [Math]::Abs($dimensions.Height - 200) -le 8) {
        Add-Result '7a. Region capture saves a 300x200 PNG' 'PASS' ("Capture PNG: {0} ({1}x{2})" -f $newPng.Path, $dimensions.Width, $dimensions.Height)
    } else {
        Add-Result '7a. Region capture saves a 300x200 PNG' 'FAIL' ("Capture PNG is {0}x{1}: {2}" -f $dimensions.Width, $dimensions.Height, $newPng.Path)
    }
    $clipboardAfter = [SimplifiedUiSmokeNative]::GetClipboardSequenceNumber()
    $sequenceChanged = ($clipboardBefore -eq 0 -or $clipboardAfter -eq 0 -or $clipboardAfter -ne $clipboardBefore)
    $clipboardInfo = Wait-ClipboardImage 10
    if ($clipboardInfo.HasImage -and $sequenceChanged) {
        Add-Result '7b. Clipboard contains a captured image' 'PASS' 'Clipboard contains an image and the sequence number changed.'
    } elseif ($clipboardInfo.HasImage) {
        Add-Result '7b. Clipboard contains a captured image' 'FAIL' 'Clipboard contains an image but the sequence number did not change; the image may be stale.'
    } else {
        Add-Result '7b. Clipboard contains a captured image' 'FAIL' 'The clipboard does not contain an image after the capture.'
    }
    Add-Artifact $newPng.Path
    try { $script:MainElement = Wait-MainWindow $script:Process.Id 20; $script:MainHandle = Get-WindowHandle $script:MainElement -AllowMainFallback; $script:MainRect = Get-UiaRect $script:MainElement; Focus-MainWindow } catch { }
}

function Write-Summary {
    $overall = 'PASS'
    if (@($script:Results | Where-Object { $_.Status -eq 'FAIL' }).Count -gt 0) { $overall = 'FAIL' }
    $lines = @(
        'Stohs simplified UI smoke test',
        '==============================',
        "Started:  $($script:StartTime.ToString('yyyy-MM-dd HH:mm:ss'))",
        "Finished: $((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))",
        "Overall:  $overall",
        "Exe:      $($script:Exe)",
        "Language: $($script:DetectedLanguage)",
        '',
        'Checks',
        '------'
    )
    foreach ($result in $script:Results) { $lines += ("[{0}] {1}: {2}" -f $result.Status, $result.Name, $result.Detail) }
    $lines += ''; $lines += 'Artifacts'; $lines += '---------'
    if ($script:Artifacts.Count -eq 0) { $lines += '(none)' } else { foreach ($artifact in $script:Artifacts) { $lines += $artifact } }
    $lines += ''; $lines += 'Notes'; $lines += '-----'
    if ($script:Notes.Count -eq 0) { $lines += '(none)' } else { foreach ($note in $script:Notes) { $lines += $note } }
    $lines += ''; $lines += 'Assumptions'; $lines += '-----------'
    if ($script:Assumptions.Count -eq 0) { $lines += '(none)' } else { foreach ($assumption in $script:Assumptions) { $lines += $assumption } }
    $summaryPath = Join-Path $script:OutDir 'summary.txt'
    $lines | Set-Content -LiteralPath $summaryPath -Encoding UTF8
    Add-Artifact $summaryPath
    Write-Host ''
    Write-Host "Overall: $overall"
    Write-Host "Summary: $summaryPath"
    if ($overall -ne 'PASS') { exit 1 }
}

try {
    $script:Process = Start-StohsProcess
    $main = Ensure-MainWindow $script:Process.Id
    try { $path = Join-Path $script:OutDir '01-main.png'; [void](Save-WindowScreenshot $main $path); Add-Artifact $path; Add-Result '0a. Main window screenshot' 'PASS' $path } catch { Add-Result '0a. Main window screenshot' 'FAIL' $_.Exception.Message }
    try { Step-MainNavigation } catch { Add-Result '1-2. Main navigation' 'FAIL' $_.Exception.Message }
    try { Step-QuickCapture } catch { Add-Result '3. Quick capture' 'FAIL' $_.Exception.Message }
    try { Step-CaptureMenu } catch { Add-Result '4. Capture menu' 'FAIL' $_.Exception.Message }
    try { Step-TaskSettings } catch { Add-Result '5. Task Settings navigation' 'FAIL' $_.Exception.Message }
    try { Step-ApplicationSettings } catch { Add-Result '6. Application Settings navigation' 'FAIL' $_.Exception.Message }
    try { Step-CaptureFlow } catch { Add-Result '7. RectangleRegion save/copy flow' 'FAIL' $_.Exception.Message }
    if ($script:AfterCaptureActions.Count -eq 0) {
        Add-Result '8. After-capture/editor handling' 'PASS' 'No editor/after-capture window appeared.'
    } else {
        Add-Note ("After-capture actions: " + (($script:AfterCaptureActions | Select-Object -Unique) -join '; '))
        $afterWarn = @($script:Results | Where-Object { $_.Name -eq '8. After-capture/editor handling' -and $_.Status -eq 'WARN' }).Count -gt 0
        if (-not $afterWarn) {
            Add-Result '8. After-capture/editor handling' 'PASS' ("Handled: " + (($script:AfterCaptureActions | Select-Object -Unique) -join '; '))
        }
    }
} catch {
    Add-Result 'Test execution' 'FAIL' $_.Exception.Message
} finally {
    try { Exit-StohsApp } catch { Add-Result '9. Exit Stohs' 'WARN' $_.Exception.Message }
    Write-Summary
}
