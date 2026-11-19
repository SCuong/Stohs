#requires -Version 5.1
<#
.SYNOPSIS
    Smoke test for the region capture control detection change.

.DESCRIPTION
    Launches (or reuses) the portable Stohs build, opens region capture through the
    single-instance command line, clicks the Capture navigation item, verifies that
    the saved PNG is control-sized, drags a 300x200 region, verifies its dimensions,
    then verifies that Escape cancels without creating a file.

    The script uses only CLI commands, never global hotkeys, so ShareX can keep
    running and is not modified.

.PARAMETER Exe
    Path to Stohs.exe. Defaults to ..\Stohs\bin\Release\win-x64\Stohs.exe.

.PARAMETER OutDir
    Artifact directory. Defaults to ..\artifacts\tests\region-capture-smoke.

.PARAMETER ExistingProcessId
    Use this already-running Stohs process instead of searching for one. The process
    must be Stohs.exe. The script still exits it at the end unless -KeepRunning is used.

.PARAMETER KeepRunning
    Do not send -ExitStohs at the end. Useful when debugging or when the Stohs
    instance was already open before the test.

.PARAMETER FailOnStaleProcess
    Fail instead of warning when a reused Stohs process started before the current
    Stohs.exe was written (which means it may not contain the latest build).

.NOTES
    The script moves the real mouse and briefly takes over the desktop. Do not use
    the mouse or keyboard while it runs. It writes only under OutDir and does not
    upload anything.
#>
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [int]$ExistingProcessId = 0,
    [switch]$KeepRunning,
    [switch]$FailOnStaleProcess
)

$ErrorActionPreference = 'Stop'

$script:ScriptStart = Get-Date
$script:Results = New-Object System.Collections.ArrayList
$script:Artifacts = New-Object System.Collections.ArrayList
$script:RegionRuns = New-Object System.Collections.ArrayList
$script:Process = $null
$script:ReusedProcess = $false
$script:DifferentExePath = $false
$script:StaleProcess = $false
$script:ExitCompleted = $false
$script:MainWindowElement = $null
$script:MainWindowNative = $null
$script:MainWindowRect = $null
$script:MainWindowUiaRect = $null
$script:MainWindowTitle = ''
$script:MainMonitorBounds = $null
$script:CaptureTarget = $null
$script:RegionNative = $null
$script:RegionWindowTitle = ''
$script:ScreenshotsFolder = ''
$script:ControlCapture = $null
$script:DragCapture = $null
$script:CancelNewFiles = @()
$script:AnimationTarget = $null
$script:ShowMagnifier = $true
$script:MagnifierSize = 150
$script:UseSquareMagnifier = $false
$script:ShowInfo = $true
$script:RenderScaling = 1.0
$script:VisualChecks = [ordered]@{
    MarchingAnts = $null
    HoverAnimation = $null
    Magnifier = $null
}

# Vietnamese region capture title, built from code points so this script stays
# ASCII-only for Windows PowerShell 5.1. Localized titles are only a fallback;
# the full-monitor bounds check is the primary identifier.
$script:LocalizedRegionCaptureTitle = 'Ch' + [char]0x1EE5 + 'p theo v' + [char]0x00F9 + 'ng'

$script:AllSteps = @(
    '1. Launch or reuse Stohs',
    '2. Find main window and dismiss start screen',
    '3. Resolve Capture nav target',
    '4. Trigger region capture (CLI forwarding)',
    '5. Wait for Region capture window and move over Capture nav item',
    '5c. Verify marching-ants border animation',
    '5d. Verify hover-frame animation (WARN-only)',
    '5e. Verify magnifier follows cursor (WARN-only)',
    '6. Click Capture nav item and verify control-sized PNG',
    '7. Drag 300x200 region and verify dimensions',
    '8. Press Escape and verify no new PNG',
    '9. Exit Stohs gracefully'
)

if (-not $Exe) {
    $Exe = Join-Path $PSScriptRoot '..\Stohs\bin\Release\win-x64\Stohs.exe'
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "Stohs.exe was not found: $Exe"
}

if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\tests\region-capture-smoke'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

if (-not ('RegionCaptureSmokeNative' -as [type])) {
    Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class RegionCaptureSmokeNative
{
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool SetProcessDPIAware();

    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);

    [DllImport("user32.dll")]
    public static extern bool GetCursorPos(out POINT point);

    [DllImport("user32.dll")]
    public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extraInfo);

    [DllImport("user32.dll")]
    public static extern void keybd_event(byte virtualKey, byte scanCode, uint flags, UIntPtr extraInfo);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    public static extern bool BringWindowToTop(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr hWnd, int command);

    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);

    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint flags);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);

    [DllImport("kernel32.dll")]
    public static extern uint GetCurrentThreadId();

    [DllImport("user32.dll")]
    public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool attach);

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int maxCount);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassName(IntPtr hWnd, StringBuilder className, int maxCount);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint message, UIntPtr wParam, IntPtr lParam);

    public const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
    public const uint MOUSEEVENTF_LEFTUP = 0x0004;
    public const byte VK_RETURN = 0x0D;
    public const byte VK_ESCAPE = 0x1B;
    public const uint KEYEVENTF_KEYUP = 0x0002;
    public const int SW_RESTORE = 9;
    public const uint WM_CLOSE = 0x0010;

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    public sealed class WindowInfo
    {
        public IntPtr Handle;
        public uint ProcessId;
        public bool Visible;
        public string Title;
        public string ClassName;
    }

    public static List<WindowInfo> ListWindows(uint targetProcessId)
    {
        List<WindowInfo> result = new List<WindowInfo>();

        EnumWindows((hWnd, lParam) =>
        {
            uint processId;
            GetWindowThreadProcessId(hWnd, out processId);

            if (processId == targetProcessId)
            {
                StringBuilder title = new StringBuilder(1024);
                GetWindowText(hWnd, title, title.Capacity);
                StringBuilder className = new StringBuilder(512);
                GetClassName(hWnd, className, className.Capacity);

                result.Add(new WindowInfo
                {
                    Handle = hWnd,
                    ProcessId = processId,
                    Visible = IsWindowVisible(hWnd),
                    Title = title.ToString(),
                    ClassName = className.ToString()
                });
            }

            return true;
        }, IntPtr.Zero);

        return result;
    }

    public static void FocusWindow(IntPtr hWnd)
    {
        if (hWnd == IntPtr.Zero)
        {
            return;
        }

        if (IsIconic(hWnd))
        {
            ShowWindow(hWnd, SW_RESTORE);
        }

        BringWindowToTop(hWnd);
        SetForegroundWindow(hWnd);

        IntPtr foreground = GetForegroundWindow();
        if (foreground != hWnd)
        {
            uint foregroundProcessId;
            uint foregroundThread = GetWindowThreadProcessId(foreground, out foregroundProcessId);
            uint currentThread = GetCurrentThreadId();

            if (foregroundThread != 0 && foregroundThread != currentThread)
            {
                AttachThreadInput(currentThread, foregroundThread, true);
                BringWindowToTop(hWnd);
                SetForegroundWindow(hWnd);
                AttachThreadInput(currentThread, foregroundThread, false);
            }
        }
    }
}
'@
}

$visualChecksPath = Join-Path $PSScriptRoot 'RegionCaptureVisualChecks.cs'
if (-not ('RegionCaptureVisualChecks' -as [type])) {
    if (-not (Test-Path -LiteralPath $visualChecksPath -PathType Leaf)) {
        throw "The visual check helper was not found: $visualChecksPath"
    }

    Add-Type -Path $visualChecksPath -ReferencedAssemblies 'System.Drawing'
}

$dpiAware = [RegionCaptureSmokeNative]::SetProcessDPIAware()
if (-not $dpiAware) {
    Write-Host 'SetProcessDPIAware returned false; the process may already be DPI-aware.' -ForegroundColor DarkGray
}

# ---------------------------------------------------------------------------
# Result and artifact helpers
# ---------------------------------------------------------------------------

function Add-Result {
    param(
        [string]$Step,
        [string]$Status,
        [string]$Detail
    )

    $entry = [pscustomobject]@{
        Step = $Step
        Status = $Status
        Detail = $Detail
        Time = (Get-Date).ToString('HH:mm:ss')
    }

    [void]$script:Results.Add($entry)

    $color = switch ($Status) {
        'PASS' { 'Green' }
        'FAIL' { 'Red' }
        'WARN' { 'Yellow' }
        'SKIP' { 'DarkGray' }
        default { 'Gray' }
    }

    Write-Host ("[{0}] {1}: {2}" -f $Status, $Step, $Detail) -ForegroundColor $color
}

function Invoke-Step {
    param(
        [string]$Name,
        [scriptblock]$Body,
        [switch]$Fatal,
        [switch]$WarnOnFailure
    )

    try {
        $detail = & $Body
        if ($null -eq $detail -or "$detail" -eq '') {
            $detail = 'OK'
        }
        Add-Result $Name 'PASS' "$detail"
        return $true
    } catch {
        $message = $_.Exception.Message
        $unavailablePrefix = 'VISUAL-CHECK-UNAVAILABLE: '

        if ($message.StartsWith($unavailablePrefix)) {
            Add-Result $Name 'WARN' $message.Substring($unavailablePrefix.Length)
            return $false
        }

        $status = if ($WarnOnFailure) { 'WARN' } else { 'FAIL' }
        Add-Result $Name $status $message

        if ($Fatal -and -not $WarnOnFailure) {
            throw
        }

        return $false
    }
}

function New-VisualCheckUnavailable {
    param([string]$Message)

    throw ("VISUAL-CHECK-UNAVAILABLE: " + $Message)
}

function Add-Artifact {
    param([string]$Path)

    if ($Path -and (Test-Path -LiteralPath $Path -PathType Leaf)) {
        [void]$script:Artifacts.Add($Path)
        return $Path
    }

    return $null
}

function Get-ResultStatus {
    param([string]$Step)

    foreach ($result in $script:Results) {
        if ($result.Step -eq $Step) {
            return $result.Status
        }
    }

    return $null
}

# ---------------------------------------------------------------------------
# UI Automation helpers
# ---------------------------------------------------------------------------

function Get-UiaWindows {
    param([int]$ProcessId)

    try {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)

        $collection = [Windows.Automation.AutomationElement]::RootElement.FindAll(
            [Windows.Automation.TreeScope]::Children, $condition)

        $list = @()
        foreach ($item in $collection) {
            $list += $item
        }
        return $list
    } catch {
        return @()
    }
}

function Get-UiaName {
    param($Element)

    try {
        return [string]$Element.Current.Name
    } catch {
        return ''
    }
}

function Get-UiaClassName {
    param($Element)

    try {
        return [string]$Element.Current.ClassName
    } catch {
        return ''
    }
}

function Get-UiaRect {
    param($Element)

    try {
        $rect = $Element.Current.BoundingRectangle

        if ($null -eq $rect -or
            [double]::IsNaN($rect.Left) -or [double]::IsNaN($rect.Top) -or
            [double]::IsNaN($rect.Width) -or [double]::IsNaN($rect.Height) -or
            [double]::IsInfinity($rect.Left) -or [double]::IsInfinity($rect.Top) -or
            [double]::IsInfinity($rect.Width) -or [double]::IsInfinity($rect.Height) -or
            $rect.Width -le 0 -or $rect.Height -le 0) {
            return $null
        }

        $left = [int][Math]::Floor($rect.Left)
        $top = [int][Math]::Floor($rect.Top)
        $right = [int][Math]::Ceiling($rect.Right)
        $bottom = [int][Math]::Ceiling($rect.Bottom)

        return [pscustomobject]@{
            Left = $left
            Top = $top
            Right = $right
            Bottom = $bottom
            Width = $right - $left
            Height = $bottom - $top
        }
    } catch {
        return $null
    }
}

function Get-NativeWindows {
    param([int]$ProcessId)

    $list = @()

    foreach ($window in [RegionCaptureSmokeNative]::ListWindows([uint32]$ProcessId)) {
        $rect = New-Object 'RegionCaptureSmokeNative+RECT'
        $gotRect = [RegionCaptureSmokeNative]::GetWindowRect($window.Handle, [ref]$rect)

        $left = 0
        $top = 0
        $right = 0
        $bottom = 0

        if ($gotRect) {
            $left = $rect.Left
            $top = $rect.Top
            $right = $rect.Right
            $bottom = $rect.Bottom
        }

        $list += [pscustomobject]@{
            Handle = $window.Handle
            Title = [string]$window.Title
            ClassName = [string]$window.ClassName
            Visible = [bool]$window.Visible
            Left = $left
            Top = $top
            Right = $right
            Bottom = $bottom
            Width = $right - $left
            Height = $bottom - $top
        }
    }

    return $list
}

function Get-NativeWindowByTitle {
    param(
        [int]$ProcessId,
        [string]$Title
    )

    return @(Get-NativeWindows $ProcessId |
        Where-Object { $_.Visible -and $_.Title -eq $Title } |
        Select-Object -First 1)
}

function Get-NativeWindowRect {
    param([IntPtr]$Handle)

    $rect = New-Object 'RegionCaptureSmokeNative+RECT'
    if ([RegionCaptureSmokeNative]::GetWindowRect($Handle, [ref]$rect)) {
        return [pscustomobject]@{
            Left = $rect.Left
            Top = $rect.Top
            Right = $rect.Right
            Bottom = $rect.Bottom
            Width = $rect.Right - $rect.Left
            Height = $rect.Bottom - $rect.Top
        }
    }

    return $null
}

function Get-NativeHandle {
    param($Element)

    try {
        $handle = $Element.Current.NativeWindowHandle
        if ($handle -ne 0) {
            return [IntPtr]$handle
        }
    } catch {
    }

    if ($script:MainWindowNative) {
        return $script:MainWindowNative.Handle
    }

    if ($script:Process) {
        return $script:Process.MainWindowHandle
    }

    return [IntPtr]::Zero
}

function Wait-UiaWindow {
    param(
        [int]$ProcessId,
        [string]$NamePattern,
        [int]$TimeoutSeconds = 20
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)

    while ((Get-Date) -lt $deadline) {
        foreach ($window in @(Get-UiaWindows $ProcessId)) {
            $name = Get-UiaName $window
            if ($name -match $NamePattern) {
                return $window
            }
        }

        Start-Sleep -Milliseconds 250
    }

    return $null
}

function Wait-NativeWindow {
    param(
        [int]$ProcessId,
        [string]$TitlePattern,
        [int]$TimeoutSeconds = 20
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)

    while ((Get-Date) -lt $deadline) {
        foreach ($window in @(Get-NativeWindows $ProcessId)) {
            if ($window.Visible -and $window.Title -match $TitlePattern) {
                return $window
            }
        }

        Start-Sleep -Milliseconds 250
    }

    return $null
}

function Wait-NoNativeWindow {
    param(
        [int]$ProcessId,
        [string]$TitlePattern,
        [int]$TimeoutSeconds = 15
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)

    while ((Get-Date) -lt $deadline) {
        $found = @(Get-NativeWindows $ProcessId |
            Where-Object { $_.Visible -and $_.Title -match $TitlePattern })

        if ($found.Count -eq 0) {
            return $true
        }

        Start-Sleep -Milliseconds 200
    }

    return $false
}

function Get-UiaWindowClassMap {
    param([int]$ProcessId)

    $map = @{}

    foreach ($window in @(Get-UiaWindows $ProcessId)) {
        try {
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            if ($handle -ne [IntPtr]::Zero) {
                $map[$handle.ToInt64()] = Get-UiaClassName $window
            }
        } catch {
        }
    }

    return ,$map
}

function Get-RegionCaptureWindows {
    param([int]$ProcessId)

    $mainHandle = [IntPtr]::Zero
    if ($script:MainWindowNative) {
        $mainHandle = $script:MainWindowNative.Handle
    }

    $screens = @([System.Windows.Forms.Screen]::AllScreens)
    $uiaClasses = Get-UiaWindowClassMap $ProcessId
    $result = @()

    foreach ($window in @(Get-NativeWindows $ProcessId)) {
        if (-not $window.Visible) {
            continue
        }

        if ($mainHandle -ne [IntPtr]::Zero -and $window.Handle -eq $mainHandle) {
            continue
        }

        # A maximized main window or a Stohs settings/editor window must never be
        # mistaken for the overlay if the cached handle is stale.
        if ($window.Title -match '^Stohs \d' -or $window.Title -match '^Stohs\s*-\s') {
            continue
        }

        if ($window.Width -lt 400 -or $window.Height -lt 300) {
            continue
        }

        if ($window.ClassName -notmatch '^Avalonia-') {
            continue
        }

        $uiaClass = ''
        if ($uiaClasses.ContainsKey($window.Handle.ToInt64())) {
            $uiaClass = [string]$uiaClasses[$window.Handle.ToInt64()]
        }

        if ($uiaClass -in @('StartScreenWindow', 'MessageBoxWindow')) {
            continue
        }

        if ($window.Title -match 'Welcome|Start screen|Hotkey|warning') {
            continue
        }

        # The region capture overlay is a borderless Avalonia window that covers a
        # monitor (or the whole virtual screen). Localized titles are therefore not
        # needed to identify it; this also works when the UI is not English.
        $coversScreen = $false

        foreach ($screen in $screens) {
            $bounds = $screen.Bounds
            $left = [Math]::Max($window.Left, $bounds.Left)
            $top = [Math]::Max($window.Top, $bounds.Top)
            $right = [Math]::Min($window.Right, $bounds.Right)
            $bottom = [Math]::Min($window.Bottom, $bounds.Bottom)

            if ($right -le $left -or $bottom -le $top) {
                continue
            }

            $area = [double]($right - $left) * [double]($bottom - $top)
            $screenArea = [double]$bounds.Width * [double]$bounds.Height

            if ($screenArea -gt 0 -and ($area / $screenArea) -ge 0.80) {
                $coversScreen = $true
                break
            }
        }

        if (-not $coversScreen) {
            # English is the historical title; localized builds are normally caught
            # by the full-screen bounds above. These title checks are only a fallback.
            if ($window.Title -match '(?i)region capture|capture region' -or
                $window.Title -eq $script:LocalizedRegionCaptureTitle) {
                $coversScreen = $true
            }
        }

        if ($coversScreen) {
            $result += $window
        }
    }

    return $result
}

function Find-MainWindowElement {
    param([int]$ProcessId)

    $candidates = @()

    foreach ($window in @(Get-UiaWindows $ProcessId)) {
        $name = Get-UiaName $window
        $className = Get-UiaClassName $window
        $rect = Get-UiaRect $window

        if ($rect -and
            $rect.Width -ge 600 -and $rect.Height -ge 400 -and
            $name -match '^Stohs \d' -and
            $name -notmatch 'Region capture|capture region' -and
            $className -notin @('MessageBoxWindow', 'StartScreenWindow')) {
            $candidates += [pscustomobject]@{
                Element = $window
                Rect = $rect
                Title = $name
                ClassName = $className
            }
        }
    }

    if ($candidates.Count -eq 0) {
        return $null
    }

    return $candidates |
        Sort-Object { $_.Rect.Width * $_.Rect.Height } -Descending |
        Select-Object -First 1
}

function Find-NativeMainWindow {
    param([int]$ProcessId)

    $candidates = @(Get-NativeWindows $ProcessId | Where-Object {
        $_.Visible -and
        $_.Width -ge 600 -and $_.Height -ge 400 -and
        $_.Title -match '^Stohs \d' -and
        $_.Title -notmatch 'Region capture|capture region| - '
    })

    if ($candidates.Count -eq 0) {
        return $null
    }

    return $candidates |
        Sort-Object { $_.Width * $_.Height } -Descending |
        Select-Object -First 1
}

function Close-UiaWindow {
    param($Element)

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern)
        $pattern.Close()
        return $true
    } catch {
        return $false
    }
}

function Invoke-FirstButton {
    param($Element)

    try {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::Button)

        $button = $Element.FindFirst(
            [Windows.Automation.TreeScope]::Descendants, $condition)

        if ($button) {
            $pattern = $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
            $pattern.Invoke()
            return $true
        }
    } catch {
    }

    return $false
}

function Dismiss-BlockingWindows {
    param([int]$ProcessId)

    $dismissed = @()
    $deadline = (Get-Date).AddSeconds(30)

    while ((Get-Date) -lt $deadline) {
        $acted = $false

        # UIA class names are the reliable way to identify Avalonia dialogs;
        # the native class of every Avalonia window is Avalonia-<guid>.
        foreach ($uiaWindow in @(Get-UiaWindows $ProcessId)) {
            $className = Get-UiaClassName $uiaWindow
            $title = Get-UiaName $uiaWindow

            $isStartScreen = $className -eq 'StartScreenWindow'
            $isMessageBox = $className -eq 'MessageBoxWindow'

            if (-not $isStartScreen -and -not $isMessageBox) {
                continue
            }

            $closed = $false
            if ($isStartScreen) {
                $closed = Close-UiaWindow $uiaWindow
            } else {
                $closed = Invoke-FirstButton $uiaWindow
                if (-not $closed) {
                    $closed = Close-UiaWindow $uiaWindow
                }
            }

            if (-not $closed) {
                try {
                    $nativeHandle = [IntPtr]$uiaWindow.Current.NativeWindowHandle
                    if ($nativeHandle -ne [IntPtr]::Zero) {
                        [void][RegionCaptureSmokeNative]::PostMessage(
                            $nativeHandle, [RegionCaptureSmokeNative]::WM_CLOSE,
                            [UIntPtr]::Zero, [IntPtr]::Zero)
                    }
                } catch {
                }
            }

            $dismissed += $title
            $acted = $true
            Start-Sleep -Milliseconds 600
            break
        }

        if (-not $acted) {
            # Fallback for a dialog that UIA did not expose yet.
            $blocking = @(Get-NativeWindows $ProcessId | Where-Object {
                $_.Visible -and $_.Title -match 'Welcome|Start screen|Hotkey|warning'
            }) | Select-Object -First 1

            if ($blocking) {
                [void][RegionCaptureSmokeNative]::PostMessage(
                    $blocking.Handle, [RegionCaptureSmokeNative]::WM_CLOSE,
                    [UIntPtr]::Zero, [IntPtr]::Zero)
                $dismissed += $blocking.Title
                $acted = $true
                Start-Sleep -Milliseconds 600
            }
        }

        if (-not $acted -and (Find-NativeMainWindow $ProcessId)) {
            break
        }

        Start-Sleep -Milliseconds 250
    }

    return $dismissed
}

function Find-NavTargetByName {
    param(
        $MainElement,
        $MainRect,
        [string[]]$Names
    )

    if (-not $MainElement -or -not $MainRect) {
        return $null
    }

    try {
        $walker = [Windows.Automation.TreeWalker]::ControlViewWalker

        foreach ($name in $Names) {
            if (-not $name) {
                continue
            }

            $condition = New-Object Windows.Automation.PropertyCondition(
                [Windows.Automation.AutomationElement]::NameProperty, $name)

            $matches = @($MainElement.FindAll(
                [Windows.Automation.TreeScope]::Descendants, $condition))

            foreach ($match in $matches) {
                $element = $match
                $depth = 0

                while ($element -and $depth -lt 10 -and
                    $element.Current.ControlType.ProgrammaticName -notin @(
                        'ControlType.Button', 'ControlType.MenuItem',
                        'ControlType.ListItem', 'ControlType.TabItem',
                        'ControlType.DataItem')) {
                    $element = $walker.GetParent($element)
                    $depth++
                }

                if (-not $element) {
                    continue
                }

                $rect = Get-UiaRect $element
                if (-not $rect) {
                    continue
                }

                if ($rect.Width -lt 20 -or $rect.Height -lt 10) {
                    continue
                }

                if ($rect.Width -gt ($MainRect.Width * 0.9) -or
                    $rect.Height -gt ($MainRect.Height * 0.5)) {
                    continue
                }

                if ($rect.Right -gt (($MainRect.Left + $MainRect.Right) / 2) -or
                    $rect.Top -lt ($MainRect.Top + 20)) {
                    continue
                }

                if ($rect.Left -lt $MainRect.Left -or $rect.Top -lt $MainRect.Top -or
                    $rect.Right -gt $MainRect.Right -or $rect.Bottom -gt $MainRect.Bottom) {
                    continue
                }

                return [pscustomobject]@{
                    Element = $element
                    Rect = $rect
                    Point = [pscustomobject]@{
                        X = [int](($rect.Left + $rect.Right) / 2)
                        Y = [int](($rect.Top + $rect.Bottom) / 2)
                    }
                    Source = "UIA element Name=$name -> " +
                        $element.Current.ControlType.ProgrammaticName +
                        " '$($element.Current.Name)'"
                }
            }
        }
    } catch {
        # The name-based lookup is only a bonus; geometry below is authoritative.
    }

    return $null
}

function Get-NavButtonCandidates {
    param(
        $MainElement,
        $MainRect
    )

    if (-not $MainElement -or -not $MainRect) {
        return @()
    }

    try {
        $buttonCondition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::Button)

        $buttons = @()

        # Primary: the left navigation pane is a ScrollViewer Pane. Its items are
        # Buttons whose ClassName is "Button"; the visible label lives in a child
        # TextBlock. This is the same structural lookup used by ui-smoke.ps1 and
        # is independent of the UI language.
        try {
            $paneCondition = New-Object Windows.Automation.PropertyCondition(
                [Windows.Automation.AutomationElement]::ControlTypeProperty,
                [Windows.Automation.ControlType]::Pane)

            $panes = @($MainElement.FindAll(
                [Windows.Automation.TreeScope]::Descendants, $paneCondition))

            $navigationPane = $null
            foreach ($pane in $panes) {
                if ($pane.Current.ClassName -ne 'ScrollViewer') {
                    continue
                }

                if ($pane.Current.IsOffscreen) {
                    continue
                }

                $paneRect = $pane.Current.BoundingRectangle
                if ($paneRect.IsEmpty -or $paneRect.Width -le 0 -or $paneRect.Height -le 0) {
                    continue
                }

                if (-not $navigationPane -or
                    $paneRect.X -lt $navigationPane.Current.BoundingRectangle.X) {
                    $navigationPane = $pane
                }
            }

            if ($navigationPane) {
                $buttons = @($navigationPane.FindAll(
                    [Windows.Automation.TreeScope]::Descendants, $buttonCondition) |
                    Where-Object { $_.Current.ClassName -eq 'Button' })
            }
        } catch {
            $buttons = @()
        }

        if ($buttons.Count -eq 0) {
            # Fallback: all Buttons, filtered by the left-column geometry below.
            $buttons = @($MainElement.FindAll(
                [Windows.Automation.TreeScope]::Descendants, $buttonCondition))
        }

        $middleX = ($MainRect.Left + $MainRect.Right) / 2
        $candidates = @()

        foreach ($button in $buttons) {
            $rect = Get-UiaRect $button
            if (-not $rect) {
                continue
            }

            if ($rect.Width -lt 50 -or $rect.Width -gt 500 -or
                $rect.Height -lt 15 -or $rect.Height -gt 150) {
                continue
            }

            # The left navigation column: below the title bar and left of the
            # window midpoint. This is locale independent.
            if ($rect.Left -lt ($MainRect.Left + 2)) {
                continue
            }

            if ($rect.Right -gt $middleX) {
                continue
            }

            if ($rect.Top -lt ($MainRect.Top + 20)) {
                continue
            }

            if ($rect.Bottom -gt ($MainRect.Top + $MainRect.Height * 0.80)) {
                continue
            }

            $candidates += [pscustomobject]@{
                Element = $button
                Rect = $rect
                Point = [pscustomobject]@{
                    X = [int](($rect.Left + $rect.Right) / 2)
                    Y = [int](($rect.Top + $rect.Bottom) / 2)
                }
                Source = 'geometry: left-nav button ' +
                    $button.Current.ControlType.ProgrammaticName +
                    " '$($button.Current.Name)'"
            }
        }

        return @($candidates | Sort-Object { $_.Rect.Top }, { $_.Rect.Left })
    } catch {
        return @()
    }
}

function Find-NavTargetByIndex {
    param(
        $MainElement,
        $MainRect,
        [int]$Index
    )

    $candidates = @(Get-NavButtonCandidates $MainElement $MainRect)

    if ($Index -ge 0 -and $Index -lt $candidates.Count) {
        return $candidates[$Index]
    }

    return $null
}

function Find-AnimationTarget {
    param(
        $MainElement,
        $MainRect,
        $CaptureRect
    )

    $candidates = @(Get-NavButtonCandidates $MainElement $MainRect)
    if ($candidates.Count -ge 2) {
        return $candidates[1]
    }

    # Fallback: the first other Button inside the main window. This keeps the
    # hover-animation check useful even if the left navigation exposes only one
    # Button in the current theme.
    if (-not $MainElement -or -not $MainRect) {
        return $null
    }

    try {
        $buttonCondition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty,
            [Windows.Automation.ControlType]::Button)

        $buttons = @($MainElement.FindAll(
            [Windows.Automation.TreeScope]::Descendants, $buttonCondition))

        foreach ($button in $buttons) {
            $rect = Get-UiaRect $button
            if (-not $rect) {
                continue
            }

            if ($rect.Width -lt 40 -or $rect.Height -lt 15) {
                continue
            }

            if ($rect.Left -lt $MainRect.Left -or $rect.Right -gt $MainRect.Right -or
                $rect.Top -lt ($MainRect.Top + 40) -or $rect.Bottom -gt $MainRect.Bottom) {
                continue
            }

            if ($CaptureRect -and
                $rect.Left -eq $CaptureRect.Left -and $rect.Top -eq $CaptureRect.Top -and
                $rect.Width -eq $CaptureRect.Width -and $rect.Height -eq $CaptureRect.Height) {
                continue
            }

            return [pscustomobject]@{
                Element = $button
                Rect = $rect
                Point = [pscustomobject]@{
                    X = [int](($rect.Left + $rect.Right) / 2)
                    Y = [int](($rect.Top + $rect.Bottom) / 2)
                }
                Source = 'geometry: first other Button ' +
                    $button.Current.ControlType.ProgrammaticName +
                    " '$($button.Current.Name)'"
            }
        }
    } catch {
    }

    return $null
}

function Find-CaptureNavTarget {
    param(
        $MainElement,
        $MainRect
    )

    if ($MainElement) {
        # Bonus: use the English label when the UI exposes it. Localized builds
        # often expose only the generic Avalonia.Controls.Grid name, so the
        # geometry-based lookup below is the primary path.
        $named = Find-NavTargetByName $MainElement $MainRect @('Capture')
        if ($named) {
            return $named
        }

        $candidates = @(Get-NavButtonCandidates $MainElement $MainRect)
        if ($candidates.Count -gt 0) {
            return $candidates[0]
        }
    }

    return [pscustomobject]@{
        Element = $null
        Rect = $null
        Point = [pscustomobject]@{
            X = $MainRect.Left + 60
            Y = $MainRect.Top + 80
        }
        Source = 'derived from main window rect: left + 60, top + 80'
    }
}

# ---------------------------------------------------------------------------
# Focus, input and screenshot helpers
# ---------------------------------------------------------------------------

function Focus-MainWindow {
    if (-not $script:MainWindowNative) {
        return
    }

    [RegionCaptureSmokeNative]::FocusWindow($script:MainWindowNative.Handle)
    Start-Sleep -Milliseconds 500
}

function Assert-MainWindowForeground {
    if (-not $script:MainWindowNative) {
        throw 'The main window handle is not available.'
    }

    $handle = $script:MainWindowNative.Handle
    [RegionCaptureSmokeNative]::FocusWindow($handle)
    Start-Sleep -Milliseconds 600

    $foreground = [RegionCaptureSmokeNative]::GetForegroundWindow()

    if ($foreground -ne $handle) {
        [RegionCaptureSmokeNative]::BringWindowToTop($handle) | Out-Null
        [RegionCaptureSmokeNative]::SetForegroundWindow($handle) | Out-Null
        Start-Sleep -Milliseconds 600
        $foreground = [RegionCaptureSmokeNative]::GetForegroundWindow()
    }

    if ($foreground -ne $handle) {
        $message = "Stohs main window (HWND {0}) is not the foreground window (foreground HWND {1}). " +
            'Close or minimize the window covering it, then rerun.'
        throw ($message -f $handle.ToInt64(), $foreground.ToInt64())
    }
}

function Invoke-LeftClick {
    param(
        [int]$X,
        [int]$Y
    )

    # Do not move the cursor if it is already on the target: a new pointer move
    # can make the overlay recompute the hover and briefly fall back to the
    # whole-window rectangle before the UIA query finishes.
    $current = New-Object 'RegionCaptureSmokeNative+POINT'
    $hasPosition = [RegionCaptureSmokeNative]::GetCursorPos([ref]$current)

    if (-not $hasPosition -or $current.X -ne $X -or $current.Y -ne $Y) {
        [RegionCaptureSmokeNative]::SetCursorPos($X, $Y) | Out-Null
        Start-Sleep -Milliseconds 800
    }

    [RegionCaptureSmokeNative]::mouse_event(
        [RegionCaptureSmokeNative]::MOUSEEVENTF_LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 70
    [RegionCaptureSmokeNative]::mouse_event(
        [RegionCaptureSmokeNative]::MOUSEEVENTF_LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
}

function Invoke-LeftDrag {
    param(
        [int]$StartX,
        [int]$StartY,
        [int]$EndX,
        [int]$EndY,
        [string]$MidDragCapturePath = ''
    )

    [RegionCaptureSmokeNative]::SetCursorPos($StartX, $StartY) | Out-Null
    Start-Sleep -Milliseconds 250

    [RegionCaptureSmokeNative]::mouse_event(
        [RegionCaptureSmokeNative]::MOUSEEVENTF_LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150

    $steps = 12
    for ($i = 1; $i -le $steps; $i++) {
        $x = [int][Math]::Round($StartX + (($EndX - $StartX) * $i / $steps))
        $y = [int][Math]::Round($StartY + (($EndY - $StartY) * $i / $steps))
        [RegionCaptureSmokeNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 35
    }

    Start-Sleep -Milliseconds 250

    if ($MidDragCapturePath) {
        try {
            Save-ScreenCapture $MidDragCapturePath $script:MainMonitorBounds | Out-Null
            [void](Add-Artifact $MidDragCapturePath)
        } catch {
            Add-Result '7a. Mid-drag screenshot' 'WARN' $_.Exception.Message
        }
    }

    [RegionCaptureSmokeNative]::mouse_event(
        [RegionCaptureSmokeNative]::MOUSEEVENTF_LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
}

function Send-KeyToWindow {
    param(
        $NativeWindow,
        [byte]$VirtualKey
    )

    if (-not $NativeWindow -or $NativeWindow.Handle -eq [IntPtr]::Zero) {
        throw 'No region capture window handle is available for keyboard input.'
    }

    [RegionCaptureSmokeNative]::FocusWindow($NativeWindow.Handle)
    Start-Sleep -Milliseconds 450

    if ([RegionCaptureSmokeNative]::GetForegroundWindow() -ne $NativeWindow.Handle) {
        [RegionCaptureSmokeNative]::FocusWindow($NativeWindow.Handle)
        Start-Sleep -Milliseconds 450
    }

    [RegionCaptureSmokeNative]::keybd_event(
        $VirtualKey, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [RegionCaptureSmokeNative]::keybd_event(
        $VirtualKey, 0, [RegionCaptureSmokeNative]::KEYEVENTF_KEYUP, [UIntPtr]::Zero)
}

function Get-MonitorBounds {
    param([IntPtr]$Handle)

    try {
        $screen = [System.Windows.Forms.Screen]::FromHandle($Handle)
        if ($screen) {
            return $screen.Bounds
        }
    } catch {
    }

    return [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
}

function Get-WorkingArea {
    param([IntPtr]$Handle)

    try {
        $screen = [System.Windows.Forms.Screen]::FromHandle($Handle)
        if ($screen) {
            return $screen.WorkingArea
        }
    } catch {
    }

    return [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
}

function New-ScreenBitmap {
    param($Bounds)

    $bitmap = New-Object System.Drawing.Bitmap $Bounds.Width, $Bounds.Height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)

    try {
        $graphics.CopyFromScreen($Bounds.Left, $Bounds.Top, 0, 0, $bitmap.Size)
    } catch {
        $graphics.Dispose()
        $bitmap.Dispose()
        throw
    }

    $graphics.Dispose()
    return $bitmap
}

function Save-BitmapPng {
    param(
        $Bitmap,
        [string]$Path
    )

    $Bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    return $Path
}

function Save-BitmapCrop {
    param(
        $Bitmap,
        $Rect,
        [string]$Path,
        [int]$Scale = 1
    )

    $left = [Math]::Max(0, [int]$Rect.Left)
    $top = [Math]::Max(0, [int]$Rect.Top)
    $right = [Math]::Min($Bitmap.Width, [int]$Rect.Right)
    $bottom = [Math]::Min($Bitmap.Height, [int]$Rect.Bottom)

    if ($right -le $left -or $bottom -le $top) {
        throw "Crop rectangle is empty: $($Rect.Left),$($Rect.Top) $($Rect.Width)x$($Rect.Height)"
    }

    $cropRect = New-Object System.Drawing.Rectangle $left, $top, ($right - $left), ($bottom - $top)
    $crop = $Bitmap.Clone($cropRect, $Bitmap.PixelFormat)

    try {
        if ($Scale -gt 1) {
            $scaled = New-Object System.Drawing.Bitmap ($crop.Width * $Scale), ($crop.Height * $Scale)
            $graphics = [System.Drawing.Graphics]::FromImage($scaled)

            try {
                $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
                $graphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Half
                $graphics.DrawImage($crop, 0, 0, $scaled.Width, $scaled.Height)
            } finally {
                $graphics.Dispose()
            }

            try {
                $scaled.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
            } finally {
                $scaled.Dispose()
            }
        } else {
            $crop.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
        }
    } finally {
        $crop.Dispose()
    }

    return $Path
}

function Get-WindowScale {
    param([IntPtr]$Handle)

    try {
        $dpi = [RegionCaptureSmokeNative]::GetDpiForWindow($Handle)
        if ($dpi -ge 48) {
            return [double]$dpi / 96.0
        }
    } catch {
    }

    try {
        $graphics = [System.Drawing.Graphics]::FromHwnd($Handle)
        try {
            return [double]$graphics.DpiX / 96.0
        } finally {
            $graphics.Dispose()
        }
    } catch {
    }

    return 1.0
}

function Get-ExpectedMagnifierPanelRect {
    param(
        [int]$X,
        [int]$Y
    )

    $scale = [Math]::Max(1.0, [double]$script:RenderScaling)
    $outer = ([double]$script:MagnifierSize + 2.0) * $scale
    $panelWidth = [Math]::Max($outer, 170.0 * $scale)
    $panelHeight = ([double]$script:MagnifierSize + 2.0 + 53.0) * $scale
    $offset = 10.0 * $scale
    $monitor = $script:MainMonitorBounds

    $left = [double]$X + $offset
    $top = [double]$Y + $offset

    if ($left + $panelWidth -gt $monitor.Right) {
        $left = [double]$X - $panelWidth - $offset
    }

    if ($top + $panelHeight -gt $monitor.Bottom) {
        $top = [double]$Y - $panelHeight - $offset
    }

    $left = [Math]::Max([double]$monitor.Left,
        [Math]::Min($left, [double]$monitor.Right - $panelWidth))
    $top = [Math]::Max([double]$monitor.Top,
        [Math]::Min($top, [double]$monitor.Bottom - $panelHeight))

    return [pscustomobject]@{
        Left = [int][Math]::Round($left)
        Top = [int][Math]::Round($top)
        Right = [int][Math]::Round($left + $panelWidth)
        Bottom = [int][Math]::Round($top + $panelHeight)
        Width = [int][Math]::Round($panelWidth)
        Height = [int][Math]::Round($panelHeight)
        Outer = [double]$outer
    }
}

function Test-RectOverlap {
    param($First, $Second)

    if (-not $First -or -not $Second) {
        return $false
    }

    return $First.Left -le $Second.Right -and $First.Right -ge $Second.Left -and
        $First.Top -le $Second.Bottom -and $First.Bottom -ge $Second.Top
}

function Convert-ScreenRectToCaptureRect {
    param($Rect, $Bounds)

    return [pscustomobject]@{
        Left = [int]($Rect.Left - $Bounds.Left)
        Top = [int]($Rect.Top - $Bounds.Top)
        Right = [int]($Rect.Right - $Bounds.Left)
        Bottom = [int]($Rect.Bottom - $Bounds.Top)
        Width = [int]$Rect.Width
        Height = [int]$Rect.Height
    }
}

function Save-ScreenCapture {
    param(
        [string]$Path,
        $Bounds
    )

    $bitmap = New-ScreenBitmap $Bounds

    try {
        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $bitmap.Dispose()
    }

    return $Path
}

function Save-WindowCapture {
    param(
        [IntPtr]$Handle,
        [string]$Path
    )

    $rect = Get-NativeWindowRect $Handle
    if (-not $rect -or $rect.Width -le 0 -or $rect.Height -le 0) {
        throw "Window $($Handle.ToInt64()) has no visible rectangle."
    }

    $bitmap = New-Object System.Drawing.Bitmap $rect.Width, $rect.Height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()

    try {
        $printed = [RegionCaptureSmokeNative]::PrintWindow($Handle, $hdc, 2)
    } finally {
        $graphics.ReleaseHdc($hdc)
        $graphics.Dispose()
    }

    try {
        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $bitmap.Dispose()
    }

    if (-not $printed) {
        Add-Result "Window screenshot $([System.IO.Path]::GetFileName($Path))" 'WARN' `
            'PrintWindow returned false; the image may be incomplete.'
    }

    return $Path
}

function Find-MagnifierInFrame {
    param(
        $Bitmap,
        [int]$ScreenX,
        [int]$ScreenY,
        [int]$SearchRadius = 45
    )

    $panel = Get-ExpectedMagnifierPanelRect $ScreenX $ScreenY
    $bounds = $script:MainMonitorBounds
    $expectedCenterX = $panel.Left + ($panel.Outer / 2.0) - $bounds.Left
    $expectedCenterY = $panel.Top + ($panel.Outer / 2.0) - $bounds.Top

    $searchLeft = [int][Math]::Round($expectedCenterX - $SearchRadius)
    $searchTop = [int][Math]::Round($expectedCenterY - $SearchRadius)
    $searchRight = [int][Math]::Round($expectedCenterX + $SearchRadius)
    $searchBottom = [int][Math]::Round($expectedCenterY + $SearchRadius)

    return [RegionCaptureVisualChecks]::FindMagnifier(
        $Bitmap,
        $searchLeft,
        $searchTop,
        $searchRight,
        $searchBottom,
        ($panel.Outer / 2.0),
        $script:UseSquareMagnifier)
}

function Get-MagnifierExclusionRect {
    param(
        $Bitmap,
        [int]$ScreenX,
        [int]$ScreenY
    )

    $bounds = $script:MainMonitorBounds

    if (-not $script:ShowMagnifier -and -not $script:ShowInfo) {
        return [pscustomobject]@{
            Left = 0
            Top = 0
            Right = 0
            Bottom = 0
            Detection = $null
        }
    }

    $detection = Find-MagnifierInFrame $Bitmap $ScreenX $ScreenY
    $scale = [Math]::Max(1.0, [double]$script:RenderScaling)

    if ($detection -and $detection.Found) {
        $radius = [int]$detection.Radius
        return [pscustomobject]@{
            Left = [int]($detection.CenterX - $radius - 8)
            Top = [int]($detection.CenterY - $radius - 8)
            Right = [int]($detection.CenterX + $radius + 8)
            Bottom = [int]($detection.CenterY + $radius +
                [Math]::Round(60.0 * $scale) + 8)
            Detection = $detection
        }
    }

    $panel = Get-ExpectedMagnifierPanelRect $ScreenX $ScreenY
    return [pscustomobject]@{
        Left = [int]($panel.Left - $bounds.Left - 8)
        Top = [int]($panel.Top - $bounds.Top - 8)
        Right = [int]($panel.Right - $bounds.Left + 8)
        Bottom = [int]($panel.Bottom - $bounds.Top + 8)
        Detection = $null
    }
}

function Get-EdgeAnimationState {
    param(
        [int]$Value,
        [int]$OldValue,
        [int]$NewValue,
        [int]$Tolerance = 2
    )

    $min = [Math]::Min($OldValue, $NewValue)
    $max = [Math]::Max($OldValue, $NewValue)
    $moved = ($max - $min) -gt ($Tolerance * 2)
    $satisfied = if (-not $moved) {
        $true
    } else {
        $Value -ge ($min + $Tolerance) -and $Value -le ($max - $Tolerance)
    }

    return [pscustomobject]@{
        Satisfied = $satisfied
        Moved = $moved
        Min = $min
        Max = $max
        Value = $Value
    }
}

function Format-DetectedBorder {
    param($Border)

    if (-not $Border) {
        return 'not detected'
    }

    $left = if ($Border.Left.Found) { "$($Border.Left.Position)" } else { '?' }
    $top = if ($Border.Top.Found) { "$($Border.Top.Position)" } else { '?' }
    $right = if ($Border.Right.Found) { "$($Border.Right.Position)" } else { '?' }
    $bottom = if ($Border.Bottom.Found) { "$($Border.Bottom.Position)" } else { '?' }

    return "L=$left T=$top R=$right B=$bottom"
}

function Format-MagnifierDetection {
    param($Detection, $Bounds)

    if (-not $Detection -or -not $Detection.Found) {
        return 'not detected'
    }

    $screenX = $Detection.CenterX + $Bounds.Left
    $screenY = $Detection.CenterY + $Bounds.Top
    $scoreText = if ($Detection.SampleCount -gt 0) {
        "score $($Detection.Score)/$($Detection.SampleCount)"
    } else {
        "area $($Detection.Score)"
    }
    return "center $screenX,$screenY radius $($Detection.Radius) $scoreText"
}

# ---------------------------------------------------------------------------
# Screenshot folder and PNG helpers
# ---------------------------------------------------------------------------

function Get-PortableScreenshotsFolder {
    param([string]$ExePath)

    return Join-Path (Split-Path -Parent $ExePath) 'Stohs\Screenshots'
}

function Get-PngSnapshot {
    param([string]$Folder)

    $snapshot = @{}

    if (Test-Path -LiteralPath $Folder) {
        foreach ($file in @(Get-ChildItem -LiteralPath $Folder -Filter '*.png' `
            -Recurse -File -ErrorAction SilentlyContinue)) {
            $snapshot[$file.FullName] = $file.LastWriteTimeUtc
        }
    }

    return ,$snapshot
}

function Get-PngDimensions {
    param([string]$Path)

    $stream = $null
    $image = $null

    try {
        $stream = [System.IO.File]::Open(
            $Path,
            [System.IO.FileMode]::Open,
            [System.IO.FileAccess]::Read,
            [System.IO.FileShare]::ReadWrite)

        $image = [System.Drawing.Image]::FromStream($stream)

        return [pscustomobject]@{
            Width = $image.Width
            Height = $image.Height
        }
    } finally {
        if ($image) {
            $image.Dispose()
        }
        if ($stream) {
            $stream.Dispose()
        }
    }
}

function Wait-NewPng {
    param(
        [string]$Folder,
        [hashtable]$Before,
        [datetime]$NotBefore,
        [int]$TimeoutSeconds = 20
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $lastError = ''

    while ((Get-Date) -lt $deadline) {
        if (Test-Path -LiteralPath $Folder) {
            $files = @(Get-ChildItem -LiteralPath $Folder -Filter '*.png' `
                -Recurse -File -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTimeUtc -Descending)

            foreach ($file in $files) {
                $isNew = (-not $Before.ContainsKey($file.FullName)) -or
                    ($file.LastWriteTimeUtc -gt $NotBefore.ToUniversalTime().AddSeconds(-1))

                if (-not $isNew -or $file.Length -le 0) {
                    continue
                }

                try {
                    $dimensions = Get-PngDimensions $file.FullName
                    if ($dimensions) {
                        return [pscustomobject]@{
                            Path = $file.FullName
                            Width = $dimensions.Width
                            Height = $dimensions.Height
                            Length = $file.Length
                            LastWriteTime = $file.LastWriteTime
                        }
                    }
                } catch {
                    $lastError = $_.Exception.Message
                }
            }
        }

        Start-Sleep -Milliseconds 250
    }

    throw "No new PNG appeared in '$Folder' within $TimeoutSeconds seconds. $lastError"
}

# ---------------------------------------------------------------------------
# Region capture invocation
# ---------------------------------------------------------------------------

function Invoke-RegionCaptureCommand {
    param([string]$StepLabel)

    $arguments = @('-portable', '-NoHotkeys', '-RectangleRegion')
    $forwarder = Start-Process -FilePath $Exe -ArgumentList $arguments `
        -WorkingDirectory (Split-Path -Parent $Exe) -PassThru

    if (-not $forwarder) {
        throw 'Could not start the -RectangleRegion forwarder.'
    }

    if (-not $forwarder.WaitForExit(15000)) {
        throw "The -RectangleRegion forwarder (PID $($forwarder.Id)) did not exit within 15 seconds."
    }

    if ($forwarder.ExitCode -ne 0) {
        Add-Result "$StepLabel forwarder" 'WARN' "Exit code $($forwarder.ExitCode)."
    }

    return $forwarder.ExitCode
}

function Wait-NoRegionWindow {
    param(
        [int]$ProcessId,
        [int]$TimeoutSeconds = 15
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)

    while ((Get-Date) -lt $deadline) {
        $found = @(Get-RegionCaptureWindows $ProcessId)

        if ($found.Count -eq 0) {
            return $true
        }

        Start-Sleep -Milliseconds 200
    }

    return $false
}

function Wait-RegionWindow {
    param(
        [int]$RunNumber,
        [int]$TimeoutSeconds = 20
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $region = $null

    while ((Get-Date) -lt $deadline -and -not $region) {
        $region = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1

        if (-not $region) {
            Start-Sleep -Milliseconds 250
        }
    }

    if (-not $region) {
        throw "The region capture window did not appear within $TimeoutSeconds seconds (run $RunNumber)."
    }

    $script:RegionNative = $region
    $script:RegionWindowTitle = $region.Title

    [void]$script:RegionRuns.Add([pscustomobject]@{
        Run = $RunNumber
        Title = $region.Title
        Left = $region.Left
        Top = $region.Top
        Width = $region.Width
        Height = $region.Height
    })

    return $region
}

function Complete-RegionCaptureWithFallback {
    param(
        [string]$StepLabel,
        [int]$TimeoutSeconds = 10
    )

    if (Wait-NoRegionWindow $script:Process.Id $TimeoutSeconds) {
        return $false
    }

    Add-Result "$StepLabel quick-capture fallback" 'WARN' `
        'The region capture window did not close after the mouse action; sending Enter.'

    Send-KeyToWindow $script:RegionNative ([RegionCaptureSmokeNative]::VK_RETURN)

    if (Wait-NoRegionWindow $script:Process.Id $TimeoutSeconds) {
        return $true
    }

    Send-KeyToWindow $script:RegionNative ([RegionCaptureSmokeNative]::VK_ESCAPE)
    [void](Wait-NoRegionWindow $script:Process.Id 5)
    throw 'The region capture window did not close after the mouse action (and Enter fallback).'
}

# ---------------------------------------------------------------------------
# Shutdown and summary
# ---------------------------------------------------------------------------

function Close-OpenRegionCapture {
    if (-not $script:Process) {
        return
    }

    try {
        $region = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $region) {
            return
        }

        Send-KeyToWindow $region ([RegionCaptureSmokeNative]::VK_ESCAPE)

        if (-not (Wait-NoRegionWindow $script:Process.Id 5)) {
            [void][RegionCaptureSmokeNative]::PostMessage(
                $region.Handle, [RegionCaptureSmokeNative]::WM_CLOSE,
                [UIntPtr]::Zero, [IntPtr]::Zero)
            [void](Wait-NoRegionWindow $script:Process.Id 3)
        }
    } catch {
        # Cleanup is best-effort; the exit step below reports the real result.
    }
}

function Exit-StohsGracefully {
    if ($script:ExitCompleted) {
        return 'Stohs was already exited or kept running.'
    }

    if ($KeepRunning) {
        $script:ExitCompleted = $true
        if ($script:Process) {
            return "Kept running because -KeepRunning was specified (PID $($script:Process.Id))."
        }
        return 'Kept running because -KeepRunning was specified.'
    }

    if (-not $script:Process) {
        $script:ExitCompleted = $true
        return 'No Stohs process was started or reused.'
    }

    $alreadyExited = $false
    try {
        $alreadyExited = $script:Process.HasExited
    } catch {
        $alreadyExited = $true
    }

    if ($alreadyExited) {
        $script:ExitCompleted = $true
        return 'Stohs was already exited.'
    }

    $processId = $script:Process.Id

    $forwarder = Start-Process -FilePath $Exe -ArgumentList @('-portable', '-ExitStohs') `
        -WorkingDirectory (Split-Path -Parent $Exe) -PassThru

    if ($forwarder) {
        [void]$forwarder.WaitForExit(15000)
    }

    $exited = $false
    try {
        $exited = $script:Process.WaitForExit(15000)
    } catch {
        $exited = $true
    }

    if (-not $exited) {
        Stop-Process -Id $processId -Force -ErrorAction SilentlyContinue

        $deadline = (Get-Date).AddSeconds(5)
        while ((Get-Date) -lt $deadline) {
            if (-not (Get-Process -Id $processId -ErrorAction SilentlyContinue)) {
                break
            }
            Start-Sleep -Milliseconds 200
        }

        $script:ExitCompleted = $true
        throw "Stohs (PID $processId) did not exit within 15 seconds after -ExitStohs; it was force-stopped."
    }

    $script:ExitCompleted = $true
    return "Stohs exited gracefully after -ExitStohs (PID $processId)."
}

function Get-ArtifactInfo {
    param([string]$Path)

    $info = [ordered]@{
        Path = $Path
        Exists = (Test-Path -LiteralPath $Path -PathType Leaf)
        Width = $null
        Height = $null
        Length = $null
    }

    if ($info.Exists) {
        try {
            $file = Get-Item -LiteralPath $Path
            $info.Length = $file.Length

            $dimensions = Get-PngDimensions $Path
            if ($dimensions) {
                $info.Width = $dimensions.Width
                $info.Height = $dimensions.Height
            }
        } catch {
        }
    }

    return [pscustomobject]$info
}

function Get-SummaryJson {
    $chosenTarget = $null
    if ($script:CaptureTarget) {
        $chosenTarget = [ordered]@{
            Source = $script:CaptureTarget.Source
            Rect = $script:CaptureTarget.Rect
            Point = $script:CaptureTarget.Point
        }
    }

    $animationTarget = $null
    if ($script:AnimationTarget) {
        $animationTarget = [ordered]@{
            Source = $script:AnimationTarget.Source
            Rect = $script:AnimationTarget.Rect
            Point = $script:AnimationTarget.Point
        }
    }

    $mainMonitor = $null
    if ($script:MainMonitorBounds) {
        $mainMonitor = [ordered]@{
            Left = $script:MainMonitorBounds.Left
            Top = $script:MainMonitorBounds.Top
            Width = $script:MainMonitorBounds.Width
            Height = $script:MainMonitorBounds.Height
        }
    }

    $steps = @()
    foreach ($step in $script:AllSteps) {
        $result = $script:Results | Where-Object { $_.Step -eq $step } | Select-Object -First 1
        if ($result) {
            $steps += [pscustomobject]@{
                Step = $step
                Status = $result.Status
                Detail = $result.Detail
                Time = $result.Time
            }
        } else {
            $steps += [pscustomobject]@{
                Step = $step
                Status = 'SKIP'
                Detail = 'Not reached because an earlier step failed.'
                Time = ''
            }
        }
    }

    $extraResults = @()
    foreach ($result in $script:Results) {
        if ($script:AllSteps -notcontains $result.Step) {
            $extraResults += [pscustomobject]@{
                Step = $result.Step
                Status = $result.Status
                Detail = $result.Detail
                Time = $result.Time
            }
        }
    }

    $artifacts = @()
    foreach ($artifact in $script:Artifacts) {
        $artifacts += Get-ArtifactInfo $artifact
    }

    $mode = if (-not $script:Process) {
        'none'
    } elseif ($script:ReusedProcess) {
        'reused'
    } else {
        'launched'
    }
    $processId = if ($script:Process) { $script:Process.Id } else { $null }

    return [ordered]@{
        Started = $script:ScriptStart.ToString('o')
        Finished = (Get-Date).ToString('o')
        Overall = if (@($script:Results | Where-Object { $_.Status -eq 'FAIL' }).Count -gt 0) { 'FAIL' } else { 'PASS' }
        Exe = $Exe
        Mode = $mode
        ProcessId = $processId
        StaleProcess = $script:StaleProcess
        DifferentExePath = $script:DifferentExePath
        MainWindow = [ordered]@{
            Title = $script:MainWindowTitle
            Rect = $script:MainWindowRect
            UiaRect = $script:MainWindowUiaRect
        }
        MainMonitor = $mainMonitor
        ScreenshotsFolder = $script:ScreenshotsFolder
        RenderScaling = $script:RenderScaling
        Magnifier = [ordered]@{
            Show = $script:ShowMagnifier
            Size = $script:MagnifierSize
            Square = $script:UseSquareMagnifier
            ShowInfo = $script:ShowInfo
        }
        ChosenTarget = $chosenTarget
        AnimationTarget = $animationTarget
        RegionWindows = @($script:RegionRuns)
        Captures = [ordered]@{
            Control = $script:ControlCapture
            Drag = $script:DragCapture
            EscapeCancelStatus = (Get-ResultStatus '8. Press Escape and verify no new PNG')
            EscapeCancelNewFiles = @($script:CancelNewFiles)
        }
        VisualChecks = $script:VisualChecks
        Steps = $steps
        ExtraResults = $extraResults
        Artifacts = $artifacts
    }
}

function Write-Summary {
    $failed = @($script:Results | Where-Object { $_.Status -eq 'FAIL' })
    $overall = if ($failed.Count -gt 0) { 'FAIL' } else { 'PASS' }

    $lines = New-Object System.Collections.ArrayList

    [void]$lines.Add('Stohs region capture smoke test')
    [void]$lines.Add('================================')
    [void]$lines.Add("Started:  $($script:ScriptStart.ToString('yyyy-MM-dd HH:mm:ss'))")
    [void]$lines.Add("Finished: $((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))")
    [void]$lines.Add("Overall:  $overall")
    [void]$lines.Add('')

    [void]$lines.Add('Environment')
    [void]$lines.Add('-----------')
    [void]$lines.Add("Exe: $Exe")
    try {
        [void]$lines.Add("Exe last write: $((Get-Item -LiteralPath $Exe).LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss'))")
    } catch {
    }

    if ($script:Process) {
        $mode = if ($script:ReusedProcess) { 'reused existing process' } else { 'launched new process' }
        [void]$lines.Add("Mode: $mode")
        [void]$lines.Add("Process ID: $($script:Process.Id)")
        try {
            [void]$lines.Add("Process start: $($script:Process.StartTime.ToString('yyyy-MM-dd HH:mm:ss'))")
        } catch {
        }
    } else {
        [void]$lines.Add('Process: none')
    }

    if ($script:DifferentExePath) {
        [void]$lines.Add('Warning: the reused process was started from a different Stohs.exe path.')
    }

    if ($script:StaleProcess) {
        [void]$lines.Add('Warning: the reused process started before the current Stohs.exe was written; it may not include the latest build.')
    }

    [void]$lines.Add("Main window title: $($script:MainWindowTitle)")

    if ($script:MainWindowRect) {
        [void]$lines.Add("Main window rect: $($script:MainWindowRect.Left),$($script:MainWindowRect.Top) $($script:MainWindowRect.Width)x$($script:MainWindowRect.Height)")
    }

    if ($script:MainWindowUiaRect) {
        [void]$lines.Add("Main window UIA rect: $($script:MainWindowUiaRect.Left),$($script:MainWindowUiaRect.Top) $($script:MainWindowUiaRect.Width)x$($script:MainWindowUiaRect.Height)")
    }

    if ($script:MainMonitorBounds) {
        [void]$lines.Add("Main monitor: $($script:MainMonitorBounds.Left),$($script:MainMonitorBounds.Top) $($script:MainMonitorBounds.Width)x$($script:MainMonitorBounds.Height)")
    }

    [void]$lines.Add("Screenshots folder: $($script:ScreenshotsFolder)")
    [void]$lines.Add("Render scaling: $([Math]::Round($script:RenderScaling, 3))")
    [void]$lines.Add("Magnifier: show=$($script:ShowMagnifier) size=$($script:MagnifierSize) square=$($script:UseSquareMagnifier) info=$($script:ShowInfo)")
    [void]$lines.Add('')

    [void]$lines.Add('Steps')
    [void]$lines.Add('-----')

    foreach ($step in $script:AllSteps) {
        $result = $script:Results | Where-Object { $_.Step -eq $step } | Select-Object -First 1
        if ($result) {
            [void]$lines.Add("[$($result.Status)] $step")
            [void]$lines.Add("    $($result.Detail)")
        } else {
            [void]$lines.Add("[SKIP] $step")
            [void]$lines.Add('    Not reached because an earlier step failed.')
        }
    }

    foreach ($result in $script:Results) {
        if ($script:AllSteps -notcontains $result.Step) {
            [void]$lines.Add("[$($result.Status)] $($result.Step)")
            [void]$lines.Add("    $($result.Detail)")
        }
    }

    [void]$lines.Add('')
    [void]$lines.Add('Region capture windows')
    [void]$lines.Add('----------------------')

    if ($script:RegionRuns.Count -eq 0) {
        [void]$lines.Add('(none)')
    } else {
        foreach ($run in $script:RegionRuns) {
            [void]$lines.Add("Run $($run.Run): '$($run.Title)' at $($run.Left),$($run.Top) $($run.Width)x$($run.Height)")
        }
    }

    [void]$lines.Add('')
    [void]$lines.Add('Chosen Capture nav target')
    [void]$lines.Add('-------------------------')

    if ($script:CaptureTarget) {
        [void]$lines.Add("Source: $($script:CaptureTarget.Source)")
        if ($script:CaptureTarget.Rect) {
            $rect = $script:CaptureTarget.Rect
            [void]$lines.Add("Rectangle: $($rect.Left),$($rect.Top) $($rect.Width)x$($rect.Height)")
        } else {
            [void]$lines.Add('Rectangle: (not available; derived click point used)')
        }
        [void]$lines.Add("Click point: $($script:CaptureTarget.Point.X),$($script:CaptureTarget.Point.Y)")
    } else {
        [void]$lines.Add('(not resolved)')
    }

    [void]$lines.Add('')
    [void]$lines.Add('Animation target')
    [void]$lines.Add('----------------')
    if ($script:AnimationTarget) {
        [void]$lines.Add("Source: $($script:AnimationTarget.Source)")
        $rect = $script:AnimationTarget.Rect
        [void]$lines.Add("Rectangle: $($rect.Left),$($rect.Top) $($rect.Width)x$($rect.Height)")
        [void]$lines.Add("Point: $($script:AnimationTarget.Point.X),$($script:AnimationTarget.Point.Y)")
    } else {
        [void]$lines.Add('(not resolved; step 5d is expected to warn)')
    }

    [void]$lines.Add('')
    [void]$lines.Add('Visual checks')
    [void]$lines.Add('-------------')

    $ants = $script:VisualChecks.MarchingAnts
    if ($ants) {
        $antsRect = if ($ants.DetectedRect) {
            "detected $($ants.DetectedRect.Left),$($ants.DetectedRect.Top) " +
                "$($ants.DetectedRect.Width)x$($ants.DetectedRect.Height)"
        } else {
            "UIA $($ants.UiaRect.Left),$($ants.UiaRect.Top) " +
                "$($ants.UiaRect.Width)x$($ants.UiaRect.Height)"
        }
        [void]$lines.Add("Marching ants: $antsRect; frames $($ants.IntervalMs) ms apart; " +
            "changed $($ants.ChangedSamples)/$($ants.TotalSamples) samples across " +
            "$($ants.ChangedEdges) edges (L=$($ants.ChangedLeft) R=$($ants.ChangedRight) " +
            "T=$($ants.ChangedTop) B=$($ants.ChangedBottom), max delta $($ants.MaxDelta)).")
        [void]$lines.Add("    Frames: $($ants.Frame1), $($ants.Frame2)")
        [void]$lines.Add("    Crops:  $($ants.BorderCrop1), $($ants.BorderCrop2)")
    } else {
        [void]$lines.Add('Marching ants: (not run)')
    }

    $hover = $script:VisualChecks.HoverAnimation
    if ($hover) {
        $hoverText = if ($hover.IntermediateFrame) {
            "intermediate at $($hover.IntermediateElapsedMs) ms ($($hover.IntermediateFrame))"
        } else {
            'no intermediate frame found'
        }
        [void]$lines.Add("Hover animation: $hoverText; old $($hover.OldRect.Left),$($hover.OldRect.Top) " +
            "$($hover.OldRect.Width)x$($hover.OldRect.Height); new $($hover.NewRect.Left),$($hover.NewRect.Top) " +
            "$($hover.NewRect.Width)x$($hover.NewRect.Height); corridor $($hover.Corridor) px.")
        foreach ($frame in @($hover.Frames)) {
            [void]$lines.Add("    $([System.IO.Path]::GetFileName($frame.Path)) @$($frame.ElapsedMs) ms: " +
                "$($frame.Detected) complete=$($frame.Complete) intermediate=$($frame.Intermediate)")
        }
        [void]$lines.Add("    Settled: $($hover.SettledFrame) ($($hover.SettledDetected))")
    } else {
        [void]$lines.Add('Hover animation: (not run)')
    }

    $magnifier = $script:VisualChecks.Magnifier
    if ($magnifier) {
        [void]$lines.Add("Magnifier: method=$($magnifier.Method); cursor " +
            "$($magnifier.Point1.X),$($magnifier.Point1.Y) -> $($magnifier.Point2.X),$($magnifier.Point2.Y); " +
            "expected delta $($magnifier.ExpectedDelta.X),$($magnifier.ExpectedDelta.Y); " +
            "detected $($magnifier.Detection1) -> $($magnifier.Detection2).")
        if ($magnifier.PSObject.Properties['ActualDelta']) {
            [void]$lines.Add("    Actual delta: $($magnifier.ActualDelta.X),$($magnifier.ActualDelta.Y) " +
                "(tolerance $($magnifier.Tolerance) px).")
        }
        [void]$lines.Add("    Frames: $($magnifier.Frame1), $($magnifier.Frame2)")
        [void]$lines.Add("    Crops:  $($magnifier.Crop1), $($magnifier.Crop2)")
    } else {
        [void]$lines.Add('Magnifier: (not run)')
    }

    [void]$lines.Add('')
    [void]$lines.Add('Captured PNGs')
    [void]$lines.Add('-------------')

    if ($script:ControlCapture) {
        [void]$lines.Add("Control click: $($script:ControlCapture.Path) ($($script:ControlCapture.Width)x$($script:ControlCapture.Height), $($script:ControlCapture.Length) bytes)")
    } else {
        [void]$lines.Add('Control click: (none)')
    }

    if ($script:DragCapture) {
        [void]$lines.Add("Drag region:   $($script:DragCapture.Path) ($($script:DragCapture.Width)x$($script:DragCapture.Height), $($script:DragCapture.Length) bytes)")
    } else {
        [void]$lines.Add('Drag region:   (none)')
    }

    $cancelStatus = Get-ResultStatus '8. Press Escape and verify no new PNG'
    if ($script:CancelNewFiles.Count -gt 0) {
        [void]$lines.Add("Escape cancel unexpectedly created: $($script:CancelNewFiles -join ', ')")
    } elseif ($cancelStatus -eq 'PASS') {
        [void]$lines.Add('Escape cancel: no new PNG')
    } elseif ($cancelStatus -eq 'FAIL') {
        [void]$lines.Add('Escape cancel: see the step 8 failure above')
    } else {
        [void]$lines.Add('Escape cancel: not run')
    }

    [void]$lines.Add('')
    [void]$lines.Add('Artifacts')
    [void]$lines.Add('---------')

    if ($script:Artifacts.Count -eq 0) {
        [void]$lines.Add('(none)')
    } else {
        foreach ($artifact in $script:Artifacts) {
            $info = Get-ArtifactInfo $artifact
            $sizeText = if ($info.Width -and $info.Height) {
                "$($info.Width)x$($info.Height)"
            } else {
                'unknown dimensions'
            }
            [void]$lines.Add("$($info.Path) ($sizeText, $($info.Length) bytes)")
        }
    }

    [void]$lines.Add('')
    [void]$lines.Add('Assumptions and notes')
    [void]$lines.Add('---------------------')
    [void]$lines.Add('- Windows PowerShell 5.1, interactive desktop, same integrity level as Stohs.')
    [void]$lines.Add('- The default task settings must save PNGs (AfterCaptureJob includes SaveImageToFile).')
    [void]$lines.Add('- QuickCapture is expected to be true; the script sends Enter as a fallback if a selection remains open.')
    [void]$lines.Add('- The region capture window is found by its full-monitor bounds and Avalonia class, not by its English title; localized UIs (for example Vietnamese) are supported.')
    [void]$lines.Add('- The first left-nav button is resolved by geometry (below the title bar, left of the window midpoint). The English Name=Capture lookup is only a bonus.')
    [void]$lines.Add('- Steps 5d and 5e are WARN-only because frame timing and magnifier detection depend on the desktop compositor and theme.')
    [void]$lines.Add('- Step 5c samples a band around the UIA target rectangle and falls back to detecting the border line within 40 px. A failure means no marching-ants movement was visible.')
    [void]$lines.Add('- The control-sized thresholds assume a display scale of 200% or less (at 125% the nav button is about 249x39 physical pixels).')
    [void]$lines.Add('- The portable screenshots folder is <exe dir>\Stohs\Screenshots (searched recursively).')
    [void]$lines.Add('- If Stohs was already running it was reused; the summary above says whether it may be stale.')
    [void]$lines.Add('- CLI commands are used instead of hotkeys, so ShareX may keep running and was not modified.')
    [void]$lines.Add('- The script moves the real mouse; do not use the mouse or keyboard while it runs.')
    [void]$lines.Add('- Nothing is uploaded. Overlay screenshots stay under the output directory; captured PNGs stay in the portable Stohs\Screenshots folder.')

    $summaryPath = Join-Path $OutDir 'summary.txt'
    $jsonPath = Join-Path $OutDir 'summary.json'

    Set-Content -LiteralPath $summaryPath -Value $lines -Encoding UTF8
    Get-SummaryJson | ConvertTo-Json -Depth 10 |
        Set-Content -LiteralPath $jsonPath -Encoding UTF8

    Add-Result '10. Write summary' 'PASS' "Wrote $summaryPath and $jsonPath."

    Write-Host "Summary: $summaryPath"
    Write-Host "JSON:    $jsonPath"

    return $overall
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

$runFailed = $false

try {
    [void](Invoke-Step '1. Launch or reuse Stohs' {
        if ($ExistingProcessId -ne 0) {
            $process = Get-Process -Id $ExistingProcessId -ErrorAction Stop
            if ($process.ProcessName -ne 'Stohs') {
                throw "Process $ExistingProcessId is '$($process.ProcessName)', not Stohs."
            }
            $script:Process = $process
            $script:ReusedProcess = $true
            try {
                if ($process.Path -ne $Exe) {
                    $script:DifferentExePath = $true
                }
            } catch {
            }
        } else {
            $existing = @(Get-Process -Name 'Stohs' -ErrorAction SilentlyContinue)

            $exactPath = @()
            foreach ($candidate in $existing) {
                try {
                    if ($candidate.Path -eq $Exe) {
                        $exactPath += $candidate
                    }
                } catch {
                }
            }

            if ($exactPath.Count -gt 0) {
                $script:Process = $exactPath[0]
                $script:ReusedProcess = $true
            } elseif ($existing.Count -gt 0) {
                $script:Process = $existing[0]
                $script:ReusedProcess = $true
                $script:DifferentExePath = $true
            } else {
                $script:Process = Start-Process -FilePath $Exe `
                    -ArgumentList @('-portable', '-NoHotkeys') `
                    -WorkingDirectory (Split-Path -Parent $Exe) -PassThru
                $script:ReusedProcess = $false
            }
        }

        if (-not $script:Process) {
            throw 'Could not start or find a Stohs process.'
        }

        $exeTime = (Get-Item -LiteralPath $Exe).LastWriteTime
        $startTime = $null
        try {
            $startTime = $script:Process.StartTime
        } catch {
        }

        if ($startTime -and $startTime -lt $exeTime.AddSeconds(-2)) {
            $script:StaleProcess = $true
            $message = "Reused PID $($script:Process.Id) started $($startTime.ToString('yyyy-MM-dd HH:mm:ss')), " +
                "before Stohs.exe was written $($exeTime.ToString('yyyy-MM-dd HH:mm:ss')); " +
                'the running process may not include the latest build.'

            if ($FailOnStaleProcess) {
                throw $message
            }

            Add-Result '1a. Process freshness' 'WARN' $message
        }

        if ($script:DifferentExePath) {
            Add-Result '1b. Process path' 'WARN' `
                "The reused process was started from a different path than '$Exe'."
        }

        $configPath = Join-Path (Split-Path -Parent $Exe) 'Stohs\ApplicationConfig.json'
        if (Test-Path -LiteralPath $configPath -PathType Leaf) {
            try {
                $config = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
                $afterCapture = [string]$config.DefaultTaskSettings.AfterCaptureJob

                if ($afterCapture -notmatch 'SaveImageToFile') {
                    Add-Result '1c. Capture configuration' 'WARN' `
                        "AfterCaptureJob does not include SaveImageToFile ('$afterCapture'). The test expects saved PNGs."
                }

                if ($afterCapture -match 'ShowQuickTaskMenu') {
                    Add-Result '1d. Capture configuration' 'WARN' `
                        'AfterCaptureJob includes ShowQuickTaskMenu; captures may wait for a menu choice.'
                }

                if ($config.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.QuickCapture -eq $false -or
                    $config.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.MultiRegionMode -eq $true) {
                    Add-Result '1e. Capture configuration' 'WARN' `
                        'Quick capture is not active (QuickCapture false or MultiRegionMode true); the script will send Enter after mouse actions.'
                }

                if ($config.SilentRun -eq $true) {
                    Add-Result '1f. Capture configuration' 'WARN' `
                        'SilentRun is true; the main window may start hidden and the test may not find it.'
                }

                if ($config.DefaultTaskSettings.CaptureSettings.ScreenshotDelay -gt 0) {
                    Add-Result '1h. Capture configuration' 'WARN' `
                        "ScreenshotDelay is $($config.DefaultTaskSettings.CaptureSettings.ScreenshotDelay) seconds; the test waits up to 20 seconds for the region capture window."
                }

                if ($config.UseCustomScreenshotsPath -eq $true) {
                    Add-Result '1g. Capture configuration' 'WARN' `
                        "UseCustomScreenshotsPath is true ('$($config.CustomScreenshotsPath)'); the script searches the portable Stohs\Screenshots folder."
                }

                $regionOptions = $config.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions
                if ($null -ne $regionOptions) {
                    if ($null -ne $regionOptions.ShowMagnifier) {
                        $script:ShowMagnifier = [bool]$regionOptions.ShowMagnifier
                    }
                    if ($null -ne $regionOptions.MagnifierSize -and [int]$regionOptions.MagnifierSize -gt 0) {
                        $script:MagnifierSize = [Math]::Max(50,
                            [Math]::Min(500, [int]$regionOptions.MagnifierSize))
                    }
                    if ($null -ne $regionOptions.UseSquareMagnifier) {
                        $script:UseSquareMagnifier = [bool]$regionOptions.UseSquareMagnifier
                    }
                    if ($null -ne $regionOptions.ShowInfo) {
                        $script:ShowInfo = [bool]$regionOptions.ShowInfo
                    }
                }

                if (-not $script:ShowMagnifier) {
                    Add-Result '1i. Capture configuration' 'WARN' `
                        'ShowMagnifier is false; step 5e will be skipped.'
                }
            } catch {
                Add-Result '1c. Capture configuration' 'WARN' `
                    "Could not read '$configPath': $($_.Exception.Message)"
            }
        }

        $mode = if ($script:ReusedProcess) { 'reused existing process' } else { 'launched new process' }
        return "$mode; PID $($script:Process.Id); exe $Exe"
    } -Fatal)

    [void](Invoke-Step '2. Find main window and dismiss start screen' {
        $dismissed = @(Dismiss-BlockingWindows $script:Process.Id)

        $main = $null
        $deadline = (Get-Date).AddSeconds(30)
        while ((Get-Date) -lt $deadline -and -not $main) {
            $main = Find-MainWindowElement $script:Process.Id
            if (-not $main) {
                $nativeMain = Find-NativeMainWindow $script:Process.Id
                if ($nativeMain) {
                    $script:MainWindowNative = $nativeMain
                    $main = [pscustomobject]@{
                        Element = $null
                        Rect = [pscustomobject]@{
                            Left = $nativeMain.Left
                            Top = $nativeMain.Top
                            Right = $nativeMain.Right
                            Bottom = $nativeMain.Bottom
                            Width = $nativeMain.Width
                            Height = $nativeMain.Height
                        }
                        Title = $nativeMain.Title
                        ClassName = $nativeMain.ClassName
                    }
                }
            }

            if (-not $main) {
                Start-Sleep -Milliseconds 300
            }
        }

        if (-not $main) {
            throw "No main Stohs window appeared for PID $($script:Process.Id) within 30 seconds."
        }

        $script:MainWindowElement = $main.Element
        $script:MainWindowRect = $main.Rect
        $script:MainWindowUiaRect = if ($main.Element) { $main.Rect } else { $null }
        $script:MainWindowTitle = $main.Title

        $nativeByTitle = Get-NativeWindowByTitle $script:Process.Id $main.Title
        if ($nativeByTitle) {
            $script:MainWindowNative = $nativeByTitle
        }
        if (-not $script:MainWindowNative) {
            $handle = Get-NativeHandle $main.Element
            if ($handle -ne [IntPtr]::Zero) {
                $nativeRect = Get-NativeWindowRect $handle
                $script:MainWindowNative = [pscustomobject]@{
                    Handle = $handle
                    Title = $main.Title
                    ClassName = $main.ClassName
                    Visible = $true
                    Left = if ($nativeRect) { $nativeRect.Left } else { $main.Rect.Left }
                    Top = if ($nativeRect) { $nativeRect.Top } else { $main.Rect.Top }
                    Right = if ($nativeRect) { $nativeRect.Right } else { $main.Rect.Right }
                    Bottom = if ($nativeRect) { $nativeRect.Bottom } else { $main.Rect.Bottom }
                    Width = if ($nativeRect) { $nativeRect.Width } else { $main.Rect.Width }
                    Height = if ($nativeRect) { $nativeRect.Height } else { $main.Rect.Height }
                }
            }
        }

        if (-not $script:MainWindowNative -or $script:MainWindowNative.Handle -eq [IntPtr]::Zero) {
            throw 'Could not obtain the main Stohs window handle.'
        }

        # A previous interrupted run may have left a region capture overlay open.
        Close-OpenRegionCapture

        Focus-MainWindow
        Start-Sleep -Milliseconds 600

        $refreshedRect = Get-NativeWindowRect $script:MainWindowNative.Handle
        if ($refreshedRect) {
            $script:MainWindowRect = $refreshedRect
        }

        $script:MainMonitorBounds = Get-MonitorBounds $script:MainWindowNative.Handle
        $script:RenderScaling = Get-WindowScale $script:MainWindowNative.Handle
        $script:ScreenshotsFolder = Get-PortableScreenshotsFolder $Exe

        $mainShot = Join-Path $OutDir '01-main-window.png'
        try {
            Save-WindowCapture $script:MainWindowNative.Handle $mainShot | Out-Null
            [void](Add-Artifact $mainShot)
        } catch {
            Add-Result '2a. Main window screenshot' 'WARN' $_.Exception.Message
        }

        $dismissedText = if ($dismissed.Count -gt 0) {
            "Dismissed: $($dismissed -join ', '). "
        } else {
            ''
        }

        return "$dismissedTextMain window '$($script:MainWindowTitle)' at " +
            "$($script:MainWindowRect.Left),$($script:MainWindowRect.Top) " +
            "$($script:MainWindowRect.Width)x$($script:MainWindowRect.Height)."
    } -Fatal)

    [void](Invoke-Step '3. Resolve Capture nav target' {
        $mainRectForTarget = if ($script:MainWindowUiaRect) {
            $script:MainWindowUiaRect
        } else {
            $script:MainWindowRect
        }

        $target = Find-CaptureNavTarget $script:MainWindowElement $mainRectForTarget
        if (-not $target) {
            throw 'Could not resolve the Capture navigation target.'
        }

        $virtualScreen = [System.Windows.Forms.SystemInformation]::VirtualScreen
        if ($target.Point.X -lt $virtualScreen.Left -or $target.Point.X -ge $virtualScreen.Right -or
            $target.Point.Y -lt $virtualScreen.Top -or $target.Point.Y -ge $virtualScreen.Bottom) {
            throw "The Capture target point ($($target.Point.X),$($target.Point.Y)) is outside the virtual screen."
        }

        $script:CaptureTarget = $target

        $script:AnimationTarget = Find-AnimationTarget $script:MainWindowElement $mainRectForTarget $target.Rect
        if ($script:AnimationTarget -and $target.Rect -and
            $script:AnimationTarget.Rect.Left -eq $target.Rect.Left -and
            $script:AnimationTarget.Rect.Top -eq $target.Rect.Top -and
            $script:AnimationTarget.Rect.Width -eq $target.Rect.Width -and
            $script:AnimationTarget.Rect.Height -eq $target.Rect.Height) {
            $script:AnimationTarget = $null
        }

        $rectText = if ($target.Rect) {
            "$($target.Rect.Width)x$($target.Rect.Height) at $($target.Rect.Left),$($target.Rect.Top)"
        } else {
            'no UIA rectangle (derived fallback)'
        }

        $animationText = if ($script:AnimationTarget) {
            " Animation target: $($script:AnimationTarget.Rect.Width)x$($script:AnimationTarget.Rect.Height) " +
                "at $($script:AnimationTarget.Rect.Left),$($script:AnimationTarget.Rect.Top) " +
                "($($script:AnimationTarget.Source))."
        } else {
            ' No second navigation/control target was found; step 5d will warn.'
        }

        return "Chosen rectangle: $rectText; click point " +
            "($($target.Point.X), $($target.Point.Y)); source: $($target.Source).$animationText"
    } -Fatal)

    [void](Invoke-Step '4. Trigger region capture (CLI forwarding)' {
        Focus-MainWindow
        Assert-MainWindowForeground
        [void](Invoke-RegionCaptureCommand '4.')
        return "Ran '$Exe -portable -NoHotkeys -RectangleRegion' through single-instance forwarding."
    } -Fatal)

    [void](Invoke-Step '5. Wait for Region capture window and move over Capture nav item' {
        $region = Wait-RegionWindow 1 20

        Start-Sleep -Milliseconds 1500

        $overlayShot = Join-Path $OutDir '02-region-overlay.png'
        try {
            Save-WindowCapture $region.Handle $overlayShot | Out-Null
            [void](Add-Artifact $overlayShot)
        } catch {
            Add-Result '5a. Overlay window screenshot' 'WARN' $_.Exception.Message
        }

        $x = $script:CaptureTarget.Point.X
        $y = $script:CaptureTarget.Point.Y

        [RegionCaptureSmokeNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 2500
        [RegionCaptureSmokeNative]::SetCursorPos($x + 2, $y + 2) | Out-Null
        Start-Sleep -Milliseconds 150
        [RegionCaptureSmokeNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 2500
        [RegionCaptureSmokeNative]::SetCursorPos($x + 2, $y + 2) | Out-Null
        Start-Sleep -Milliseconds 150
        [RegionCaptureSmokeNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 2500

        $hoverShot = Join-Path $OutDir '03-region-hover.png'
        try {
            Save-ScreenCapture $hoverShot $script:MainMonitorBounds | Out-Null
            [void](Add-Artifact $hoverShot)
        } catch {
            Add-Result '5b. Hover screenshot' 'WARN' $_.Exception.Message
        }

        return "Region capture window '$($region.Title)' at " +
            "$($region.Left),$($region.Top) $($region.Width)x$($region.Height); " +
            "moved cursor to ($x, $y) over $($script:CaptureTarget.Source)."
    } -Fatal)

    [void](Invoke-Step '5c. Verify marching-ants border animation' {
        if (-not $script:CaptureTarget.Rect) {
            New-VisualCheckUnavailable 'The Capture nav target has no UIA rectangle, so the border band cannot be sampled.'
        }

        $region = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $region) {
            New-VisualCheckUnavailable 'The region capture overlay is not open.'
        }

        $bounds = $script:MainMonitorBounds
        $rect = Convert-ScreenRectToCaptureRect $script:CaptureTarget.Rect $bounds
        $frame1 = $null
        $frame2 = $null
        $path1 = Join-Path $OutDir '05c-ant-frame-1.png'
        $path2 = Join-Path $OutDir '05c-ant-frame-2.png'
        $crop1 = Join-Path $OutDir '05c-ant-border-1.png'
        $crop2 = Join-Path $OutDir '05c-ant-border-2.png'

        try {
            $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
            $frame1 = New-ScreenBitmap $bounds
            $time1 = $stopwatch.Elapsed.TotalMilliseconds
            Start-Sleep -Milliseconds 190
            $frame2 = New-ScreenBitmap $bounds
            $time2 = $stopwatch.Elapsed.TotalMilliseconds
            $stopwatch.Stop()
        } catch {
            if ($frame1) { $frame1.Dispose() }
            if ($frame2) { $frame2.Dispose() }
            New-VisualCheckUnavailable "Could not capture the overlay frames: $($_.Exception.Message)"
        }

        $interval = [int][Math]::Round($time2 - $time1)
        if ($interval -lt 120) {
            $frame1.Dispose()
            $frame2.Dispose()
            New-VisualCheckUnavailable "The two frames were only $interval ms apart; marching-ants movement cannot be measured reliably."
        }

        try {
            Save-BitmapPng $frame1 $path1 | Out-Null
            Save-BitmapPng $frame2 $path2 | Out-Null
            [void](Add-Artifact $path1)
            [void](Add-Artifact $path2)

            $cropRect = [pscustomobject]@{
                Left = $rect.Left - 10
                Top = $rect.Top - 10
                Right = $rect.Right + 10
                Bottom = $rect.Bottom + 10
                Width = $rect.Width + 20
                Height = $rect.Height + 20
            }

            try {
                Save-BitmapCrop $frame1 $cropRect $crop1 3 | Out-Null
                Save-BitmapCrop $frame2 $cropRect $crop2 3 | Out-Null
                [void](Add-Artifact $crop1)
                [void](Add-Artifact $crop2)
            } catch {
                Add-Result '5c. Border crop evidence' 'WARN' $_.Exception.Message
            }

            $diff = [RegionCaptureVisualChecks]::CompareBorderBand(
                $frame1, $frame2, $rect.Left, $rect.Top, $rect.Right, $rect.Bottom, 4, 30)

            $detectedRect = $null

            if ($diff.Changed -lt 20 -or $diff.ChangedEdges -lt 2) {
                # The UIA rectangle can be a few pixels off, or the overlay may
                # outline a slightly different control rectangle. Look for the
                # actual black/white border line within 40 px of the UIA edges.
                $exclusion = Get-MagnifierExclusionRect $frame1 `
                    $script:CaptureTarget.Point.X $script:CaptureTarget.Point.Y
                $detected = [RegionCaptureVisualChecks]::DetectHoverRectangle(
                    $frame1,
                    $rect.Left, $rect.Top, $rect.Right, $rect.Bottom,
                    $rect.Left, $rect.Top, $rect.Right, $rect.Bottom,
                    $exclusion.Left, $exclusion.Top,
                    $exclusion.Right, $exclusion.Bottom,
                    40, 8)

                if ($detected.Complete -and
                    $detected.Right.Position - $detected.Left.Position -gt 10 -and
                    $detected.Bottom.Position - $detected.Top.Position -gt 10) {
                    $detectedRect = [pscustomobject]@{
                        Left = $detected.Left.Position
                        Top = $detected.Top.Position
                        Right = $detected.Right.Position
                        Bottom = $detected.Bottom.Position
                        Width = $detected.Right.Position - $detected.Left.Position
                        Height = $detected.Bottom.Position - $detected.Top.Position
                    }

                    $diff = [RegionCaptureVisualChecks]::CompareBorderBand(
                        $frame1, $frame2,
                        $detectedRect.Left, $detectedRect.Top,
                        $detectedRect.Right, $detectedRect.Bottom,
                        4, 30)
                }
            }

            $script:VisualChecks.MarchingAnts = [pscustomobject]@{
                UiaRect = $rect
                DetectedRect = $detectedRect
                Frame1 = $path1
                Frame2 = $path2
                BorderCrop1 = $crop1
                BorderCrop2 = $crop2
                IntervalMs = $interval
                TotalSamples = $diff.Total
                ChangedSamples = $diff.Changed
                ChangedLeft = $diff.ChangedLeft
                ChangedRight = $diff.ChangedRight
                ChangedTop = $diff.ChangedTop
                ChangedBottom = $diff.ChangedBottom
                ChangedEdges = $diff.ChangedEdges
                MaxDelta = $diff.MaxDelta
            }

            if ($diff.Changed -lt 20 -or $diff.ChangedEdges -lt 2) {
                $message = "The hover border did not change between frames $interval ms apart: " +
                    "$($diff.Changed)/$($diff.Total) samples changed across " +
                    "$($diff.ChangedEdges) edges (max delta $($diff.MaxDelta)). " +
                    "The marching-ants animation may not be running. " +
                    "Frames: $path1, $path2."
                throw $message
            }

            $rectText = if ($detectedRect) {
                "detected border $($detectedRect.Width)x$($detectedRect.Height) " +
                    "at $($detectedRect.Left),$($detectedRect.Top)"
            } else {
                "UIA border at $($rect.Left),$($rect.Top) $($rect.Width)x$($rect.Height)"
            }

            return "Border changed $($diff.Changed)/$($diff.Total) samples across " +
                "$($diff.ChangedEdges) edges in $interval ms ($rectText). " +
                "Frames: $path1, $path2."
        } finally {
            if ($frame1) { $frame1.Dispose() }
            if ($frame2) { $frame2.Dispose() }
        }
    })

    [void](Invoke-Step '5d. Verify hover-frame animation (WARN-only)' {
        $old = $script:CaptureTarget.Rect
        $new = if ($script:AnimationTarget) { $script:AnimationTarget.Rect } else { $null }

        if (-not $old -or -not $new) {
            New-VisualCheckUnavailable 'No second UIA target was resolved, so the 200 ms hover-frame animation cannot be sampled.'
        }

        $region = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $region) {
            New-VisualCheckUnavailable 'The region capture overlay is not open.'
        }

        $bounds = $script:MainMonitorBounds
        $oldRect = Convert-ScreenRectToCaptureRect $old $bounds
        $newRect = Convert-ScreenRectToCaptureRect $new $bounds
        $newPoint = $script:AnimationTarget.Point
        $oldPoint = $script:CaptureTarget.Point

        $frames = New-Object System.Collections.ArrayList
        $paths = New-Object System.Collections.ArrayList
        $settled = $null
        $settledPath = Join-Path $OutDir '05d-hover-settled.png'
        $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()

        try {
            [RegionCaptureSmokeNative]::SetCursorPos($newPoint.X, $newPoint.Y) | Out-Null

            $targetTimes = @(0, 40, 80, 120, 160)
            foreach ($targetTime in $targetTimes) {
                $remaining = $targetTime - $stopwatch.Elapsed.TotalMilliseconds
                if ($remaining -gt 0) {
                    Start-Sleep -Milliseconds ([int][Math]::Ceiling($remaining))
                }

                $bitmap = New-ScreenBitmap $bounds
                $elapsed = [int][Math]::Round($stopwatch.Elapsed.TotalMilliseconds)
                [void]$frames.Add([pscustomobject]@{
                    Bitmap = $bitmap
                    ElapsedMs = $elapsed
                })
            }

            Start-Sleep -Milliseconds 300
            $settled = New-ScreenBitmap $bounds
            $stopwatch.Stop()
        } catch {
            foreach ($frame in $frames) {
                if ($frame.Bitmap) { $frame.Bitmap.Dispose() }
            }
            if ($settled) { $settled.Dispose() }
            New-VisualCheckUnavailable "Could not capture the hover-animation frames: $($_.Exception.Message)"
        }

        try {
            for ($index = 0; $index -lt $frames.Count; $index++) {
                $path = Join-Path $OutDir ("05d-hover-frame-{0}.png" -f ($index + 1))
                Save-BitmapPng $frames[$index].Bitmap $path | Out-Null
                [void](Add-Artifact $path)
                [void]$paths.Add($path)
                $frames[$index] | Add-Member -NotePropertyName Path -NotePropertyValue $path -Force
            }

            Save-BitmapPng $settled $settledPath | Out-Null
            [void](Add-Artifact $settledPath)

            $maxDelta = [Math]::Max(
                [Math]::Max(
                    [Math]::Abs($newRect.Left - $oldRect.Left),
                    [Math]::Abs($newRect.Top - $oldRect.Top)),
                [Math]::Max(
                    [Math]::Abs($newRect.Right - $oldRect.Right),
                    [Math]::Abs($newRect.Bottom - $oldRect.Bottom)))
            $corridor = [Math]::Max(12, $maxDelta + 8)
            $analysis = @()
            $intermediate = $null

            foreach ($frame in $frames) {
                $exclusion = Get-MagnifierExclusionRect $frame.Bitmap $newPoint.X $newPoint.Y

                if (-not $exclusion.Detection) {
                    $oldExclusion = Get-MagnifierExclusionRect $frame.Bitmap $oldPoint.X $oldPoint.Y
                    if ($oldExclusion.Detection) {
                        $exclusion = $oldExclusion
                    }
                }

                $detected = [RegionCaptureVisualChecks]::DetectHoverRectangle(
                    $frame.Bitmap,
                    $oldRect.Left, $oldRect.Top, $oldRect.Right, $oldRect.Bottom,
                    $newRect.Left, $newRect.Top, $newRect.Right, $newRect.Bottom,
                    $exclusion.Left, $exclusion.Top, $exclusion.Right, $exclusion.Bottom,
                    $corridor, 8)

                $satisfiedCount = 0
                $movedCount = 0

                if ($detected.Complete) {
                    $leftState = Get-EdgeAnimationState $detected.Left.Position $oldRect.Left $newRect.Left 3
                    $topState = Get-EdgeAnimationState $detected.Top.Position $oldRect.Top $newRect.Top 3
                    $rightState = Get-EdgeAnimationState $detected.Right.Position $oldRect.Right $newRect.Right 3
                    $bottomState = Get-EdgeAnimationState $detected.Bottom.Position $oldRect.Bottom $newRect.Bottom 3

                    if ($leftState.Satisfied) { $satisfiedCount++ }
                    if ($topState.Satisfied) { $satisfiedCount++ }
                    if ($rightState.Satisfied) { $satisfiedCount++ }
                    if ($bottomState.Satisfied) { $satisfiedCount++ }

                    if ($leftState.Moved) { $movedCount++ }
                    if ($topState.Moved) { $movedCount++ }
                    if ($rightState.Moved) { $movedCount++ }
                    if ($bottomState.Moved) { $movedCount++ }
                }

                # Two edges are enough to prove the frame is between the old and
                # new rectangles; thin adjacent controls can hide the other two
                # edges behind the area label or the magnifier.
                $isIntermediate = $detected.Complete -and $satisfiedCount -ge 2 -and
                    $movedCount -ge 1 -and $frame.ElapsedMs -le 240

                $entry = [pscustomobject]@{
                    Path = $frame.Path
                    ElapsedMs = $frame.ElapsedMs
                    Detected = (Format-DetectedBorder $detected)
                    Complete = $detected.Complete
                    Intermediate = $isIntermediate
                    Left = $detected.Left.Position
                    Top = $detected.Top.Position
                    Right = $detected.Right.Position
                    Bottom = $detected.Bottom.Position
                    LeftRun = $detected.Left.RunLength
                    TopRun = $detected.Top.RunLength
                    RightRun = $detected.Right.RunLength
                    BottomRun = $detected.Bottom.RunLength
                }

                $analysis += $entry

                if ($isIntermediate -and -not $intermediate) {
                    $intermediate = $entry
                }
            }

            $settledExclusion = Get-MagnifierExclusionRect $settled $newPoint.X $newPoint.Y
            $settledDetected = [RegionCaptureVisualChecks]::DetectHoverRectangle(
                $settled,
                $oldRect.Left, $oldRect.Top, $oldRect.Right, $oldRect.Bottom,
                $newRect.Left, $newRect.Top, $newRect.Right, $newRect.Bottom,
                $settledExclusion.Left, $settledExclusion.Top,
                $settledExclusion.Right, $settledExclusion.Bottom,
                $corridor, 8)
            $settledText = Format-DetectedBorder $settledDetected

            $script:VisualChecks.HoverAnimation = [pscustomobject]@{
                OldRect = $oldRect
                NewRect = $newRect
                OldPoint = $oldPoint
                NewPoint = $newPoint
                Corridor = $corridor
                Frames = $analysis
                SettledFrame = $settledPath
                SettledDetected = $settledText
                IntermediateFrame = if ($intermediate) { $intermediate.Path } else { $null }
                IntermediateElapsedMs = if ($intermediate) { $intermediate.ElapsedMs } else { $null }
            }

            if (-not $intermediate) {
                $frameText = ($analysis | ForEach-Object {
                    "$([System.IO.Path]::GetFileName($_.Path)) @$($_.ElapsedMs)ms [$($_.Detected)]"
                }) -join '; '

                $message = "No intermediate hover frame was found within 200 ms. " +
                    "Old rectangle: $($oldRect.Left),$($oldRect.Top) $($oldRect.Width)x$($oldRect.Height); " +
                    "new rectangle: $($newRect.Left),$($newRect.Top) $($newRect.Width)x$($newRect.Height). " +
                    "Frames: $frameText. Settled frame: $settledPath ($settledText)."
                throw $message
            }

            return "Hover frame was intermediate at $($intermediate.ElapsedMs) ms " +
                "($($intermediate.Detected)); old $($oldRect.Left),$($oldRect.Top) " +
                "$($oldRect.Width)x$($oldRect.Height), new $($newRect.Left),$($newRect.Top) " +
                "$($newRect.Width)x$($newRect.Height). Frames: $($paths -join ', ')."
        } finally {
            foreach ($frame in $frames) {
                if ($frame.Bitmap) { $frame.Bitmap.Dispose() }
            }
            if ($settled) { $settled.Dispose() }
        }
    } -WarnOnFailure)

    [void](Invoke-Step '5e. Verify magnifier follows cursor (WARN-only)' {
        if (-not $script:ShowMagnifier) {
            New-VisualCheckUnavailable 'ShowMagnifier is false in the running configuration.'
        }

        $region = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $region) {
            New-VisualCheckUnavailable 'The region capture overlay is not open.'
        }

        $bounds = $script:MainMonitorBounds
        $main = $script:MainWindowRect
        $deltaX = 200
        $deltaY = 0

        $p1x = [int]($main.Left + $main.Width * 0.65)
        $p1y = [int]($main.Top + $main.Height * 0.55)
        $p2x = $p1x + $deltaX
        $p2y = $p1y + $deltaY

        # Keep both points and the magnifier panel away from monitor edges so the
        # panel does not flip sides between the two samples.
        $margin = [int][Math]::Round(280 * [Math]::Max(1.0, $script:RenderScaling))

        if ($p2x -gt $bounds.Right - $margin) {
            $p2x = $bounds.Right - $margin
            $p1x = $p2x - $deltaX
        }

        if ($p1x -lt $bounds.Left + $margin) {
            $p1x = $bounds.Left + $margin
            $p2x = $p1x + $deltaX
        }

        if ($p1y -lt $bounds.Top + $margin) {
            $p1y = $bounds.Top + $margin
            $p2y = $p1y + $deltaY
        }

        if ($p1y -gt $bounds.Bottom - $margin) {
            $p1y = $bounds.Bottom - $margin
            $p2y = $p1y + $deltaY
        }

        $frame1Path = Join-Path $OutDir '05e-magnifier-1.png'
        $frame2Path = Join-Path $OutDir '05e-magnifier-2.png'
        $crop1Path = Join-Path $OutDir '05e-magnifier-crop-1.png'
        $crop2Path = Join-Path $OutDir '05e-magnifier-crop-2.png'
        $frame1 = $null
        $frame2 = $null

        try {
            [RegionCaptureSmokeNative]::SetCursorPos($p1x, $p1y) | Out-Null
            Start-Sleep -Milliseconds 600
            $frame1 = New-ScreenBitmap $bounds

            [RegionCaptureSmokeNative]::SetCursorPos($p2x, $p2y) | Out-Null
            Start-Sleep -Milliseconds 600
            $frame2 = New-ScreenBitmap $bounds
        } catch {
            if ($frame1) { $frame1.Dispose() }
            if ($frame2) { $frame2.Dispose() }
            New-VisualCheckUnavailable "Could not capture the magnifier frames: $($_.Exception.Message)"
        }

        try {
            Save-BitmapPng $frame1 $frame1Path | Out-Null
            Save-BitmapPng $frame2 $frame2Path | Out-Null
            [void](Add-Artifact $frame1Path)
            [void](Add-Artifact $frame2Path)

            $panel1 = Get-ExpectedMagnifierPanelRect $p1x $p1y
            $panel2 = Get-ExpectedMagnifierPanelRect $p2x $p2y
            $panel1Capture = [pscustomobject]@{
                Left = $panel1.Left - $bounds.Left
                Top = $panel1.Top - $bounds.Top
                Right = $panel1.Right - $bounds.Left
                Bottom = $panel1.Bottom - $bounds.Top
                Width = $panel1.Width
                Height = $panel1.Height
            }
            $panel2Capture = [pscustomobject]@{
                Left = $panel2.Left - $bounds.Left
                Top = $panel2.Top - $bounds.Top
                Right = $panel2.Right - $bounds.Left
                Bottom = $panel2.Bottom - $bounds.Top
                Width = $panel2.Width
                Height = $panel2.Height
            }

            try {
                Save-BitmapCrop $frame1 $panel1Capture $crop1Path 2 | Out-Null
                Save-BitmapCrop $frame2 $panel2Capture $crop2Path 2 | Out-Null
                [void](Add-Artifact $crop1Path)
                [void](Add-Artifact $crop2Path)
            } catch {
                Add-Result '5e. Magnifier crop evidence' 'WARN' $_.Exception.Message
            }

            $detection1 = Find-MagnifierInFrame $frame1 $p1x $p1y
            $detection2 = Find-MagnifierInFrame $frame2 $p2x $p2y
            $method = 'ring detection'
            $detected1 = $detection1
            $detected2 = $detection2

            if (-not ($detection1.Found -and $detection2.Found)) {
                # Fallback: the magnifier panel is a large frame-difference blob.
                $roiLeft = [Math]::Min($panel1Capture.Left, $panel2Capture.Left) - 40
                $roiTop = [Math]::Min($panel1Capture.Top, $panel2Capture.Top) - 40
                $roiRight = [Math]::Max($panel1Capture.Right, $panel2Capture.Right) + 40
                $roiBottom = [Math]::Max($panel1Capture.Bottom, $panel2Capture.Bottom) + 40

                $components = [RegionCaptureVisualChecks]::FindDifferenceComponents(
                    $frame1, $frame2, $roiLeft, $roiTop, $roiRight, $roiBottom, 60, 150)

                $component1 = $null
                $component2 = $null
                $maxComponentArea = [int]([Math]::Max(
                    [double]$panel1Capture.Width * [double]$panel1Capture.Height,
                    [double]$panel2Capture.Width * [double]$panel2Capture.Height) * 1.5)

                foreach ($component in $components) {
                    if ($component.Area -gt $maxComponentArea) {
                        # A large hovered panel can also change brightness between
                        # frames; keep the fallback focused on magnifier-sized blobs.
                        continue
                    }

                    if (-not $component1 -and (Test-RectOverlap $component $panel1Capture)) {
                        $component1 = $component
                        continue
                    }

                    if (-not $component2 -and (Test-RectOverlap $component $panel2Capture)) {
                        $component2 = $component
                        continue
                    }
                }

                if ($component1 -and $component2) {
                    $method = 'frame-difference blob'
                    $detected1 = [pscustomobject]@{
                        Found = $true
                        CenterX = [int][Math]::Round($component1.CentroidX)
                        CenterY = [int][Math]::Round($component1.CentroidY)
                        Radius = 0
                        Score = $component1.Area
                        SampleCount = 0
                    }
                    $detected2 = [pscustomobject]@{
                        Found = $true
                        CenterX = [int][Math]::Round($component2.CentroidX)
                        CenterY = [int][Math]::Round($component2.CentroidY)
                        Radius = 0
                        Score = $component2.Area
                        SampleCount = 0
                    }
                }
            }

            $script:VisualChecks.Magnifier = [pscustomobject]@{
                Point1 = [pscustomobject]@{ X = $p1x; Y = $p1y }
                Point2 = [pscustomobject]@{ X = $p2x; Y = $p2y }
                ExpectedDelta = [pscustomobject]@{ X = $deltaX; Y = $deltaY }
                Frame1 = $frame1Path
                Frame2 = $frame2Path
                Crop1 = $crop1Path
                Crop2 = $crop2Path
                Method = $method
                Detection1 = Format-MagnifierDetection $detected1 $bounds
                Detection2 = Format-MagnifierDetection $detected2 $bounds
                Detected1 = $detected1
                Detected2 = $detected2
            }

            if (-not ($detected1.Found -and $detected2.Found)) {
                $message = "The magnifier could not be detected in both frames. " +
                    "Frames: $frame1Path, $frame2Path. The raw frames and crops are kept for inspection."
                throw $message
            }

            $actualDeltaX = [int]($detected2.CenterX - $detected1.CenterX)
            $actualDeltaY = [int]($detected2.CenterY - $detected1.CenterY)
            $expectedDistance = [Math]::Sqrt([double]($deltaX * $deltaX + $deltaY * $deltaY))

            $tolerance = if ($method -eq 'frame-difference blob') {
                [int][Math]::Max(50, [Math]::Round($expectedDistance * 0.30))
            } else {
                [int][Math]::Max(25, [Math]::Round($expectedDistance * 0.20))
            }

            $script:VisualChecks.Magnifier | Add-Member -NotePropertyName ActualDelta `
                -NotePropertyValue ([pscustomobject]@{ X = $actualDeltaX; Y = $actualDeltaY }) -Force
            $script:VisualChecks.Magnifier | Add-Member -NotePropertyName Tolerance `
                -NotePropertyValue $tolerance -Force

            if ([Math]::Abs($actualDeltaX - $deltaX) -gt $tolerance -or
                [Math]::Abs($actualDeltaY - $deltaY) -gt $tolerance) {
                $message = "The magnifier moved by $actualDeltaX,$actualDeltaY but the cursor " +
                    "moved by $deltaX,$deltaY (tolerance $tolerance px, method: $method). " +
                    "Frames: $frame1Path, $frame2Path."
                throw $message
            }

            return "Magnifier moved $actualDeltaX,$actualDeltaY for a cursor delta of " +
                "$deltaX,$deltaY (tolerance $tolerance px, method: $method). " +
                "Frames: $frame1Path, $frame2Path."
        } finally {
            if ($frame1) { $frame1.Dispose() }
            if ($frame2) { $frame2.Dispose() }
        }
    } -WarnOnFailure)

    [void](Invoke-Step '6. Click Capture nav item and verify control-sized PNG' {
        $x = $script:CaptureTarget.Point.X
        $y = $script:CaptureTarget.Point.Y

        $currentRegion = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $currentRegion -or $currentRegion.Handle -ne $script:RegionNative.Handle) {
            throw 'The Region capture window closed before the click.'
        }

        $before = Get-PngSnapshot $script:ScreenshotsFolder
        $notBefore = Get-Date

        Invoke-LeftClick $x $y

        $usedEnterFallback = Complete-RegionCaptureWithFallback '6.' 10

        $png = Wait-NewPng $script:ScreenshotsFolder $before $notBefore 20
        [void](Add-Artifact $png.Path)

        $dimensions = "$($png.Width)x$($png.Height)"
        $script:ControlCapture = $png

        $isControlSized = $png.Width -lt 400 -and $png.Height -lt 100 -and
            $png.Width -ge 40 -and $png.Height -ge 15

        if (-not $isControlSized) {
            throw ("New PNG is $dimensions ($($png.Path)), which is not control-sized " +
                "(expected width < 400, height < 100, and at least 40x15). " +
                "The chosen target was $($script:CaptureTarget.Source) at ($x,$y).")
        }

        $fallbackText = if ($usedEnterFallback) { ' Enter fallback was used.' } else { '' }
        return "New PNG $($png.Path) is $dimensions (control-sized). " +
            "Chosen target: $($script:CaptureTarget.Source) at ($x,$y).$fallbackText"
    } -Fatal)

    [void](Invoke-Step '7. Drag 300x200 region and verify dimensions' {
        Focus-MainWindow
        Assert-MainWindowForeground

        $before = Get-PngSnapshot $script:ScreenshotsFolder
        $notBefore = Get-Date

        [void](Invoke-RegionCaptureCommand '7.')
        $region = Wait-RegionWindow 2 20

        Start-Sleep -Milliseconds 800

        $currentRegion = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $currentRegion -or $currentRegion.Handle -ne $script:RegionNative.Handle) {
            throw 'The Region capture window closed before the drag.'
        }

        $workingArea = Get-WorkingArea $script:MainWindowNative.Handle
        $x1 = $workingArea.Left + [int]($workingArea.Width * 0.15)
        $y1 = $workingArea.Top + [int]($workingArea.Height * 0.35)

        $dragWidth = 299
        $dragHeight = 199

        if ($x1 + $dragWidth -ge $workingArea.Right - 10) {
            $x1 = $workingArea.Right - $dragWidth - 20
        }
        if ($y1 + $dragHeight -ge $workingArea.Bottom - 10) {
            $y1 = $workingArea.Bottom - $dragHeight - 20
        }
        if ($y1 -lt $workingArea.Top + 150) {
            $y1 = $workingArea.Top + 150
        }

        $x2 = $x1 + $dragWidth
        $y2 = $y1 + $dragHeight

        $dragShot = Join-Path $OutDir '04-region-drag.png'
        Invoke-LeftDrag $x1 $y1 $x2 $y2 $dragShot

        $usedEnterFallback = Complete-RegionCaptureWithFallback '7.' 10

        $png = Wait-NewPng $script:ScreenshotsFolder $before $notBefore 20
        [void](Add-Artifact $png.Path)

        $dimensions = "$($png.Width)x$($png.Height)"
        $script:DragCapture = $png

        $isExpectedSize = [Math]::Abs($png.Width - 300) -le 5 -and
            [Math]::Abs($png.Height - 200) -le 5

        if (-not $isExpectedSize) {
            throw ("New PNG is $dimensions ($($png.Path)), expected about 300x200 " +
                "(allow 5 pixels). Drag was from ($x1,$y1) to ($x2,$y2).")
        }

        $fallbackText = if ($usedEnterFallback) { ' Enter fallback was used.' } else { '' }
        return "New PNG $($png.Path) is $dimensions (expected ~300x200). " +
            "Drag: ($x1,$y1) to ($x2,$y2).$fallbackText"
    } -Fatal)

    [void](Invoke-Step '8. Press Escape and verify no new PNG' {
        Focus-MainWindow
        Assert-MainWindowForeground

        $before = Get-PngSnapshot $script:ScreenshotsFolder

        [void](Invoke-RegionCaptureCommand '8.')
        $region = Wait-RegionWindow 3 20

        Start-Sleep -Milliseconds 2000

        $currentRegion = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
        if (-not $currentRegion -or $currentRegion.Handle -ne $script:RegionNative.Handle) {
            throw 'The Region capture window closed before Escape was sent.'
        }

        $cancelShot = Join-Path $OutDir '05-region-before-escape.png'
        try {
            Save-ScreenCapture $cancelShot $script:MainMonitorBounds | Out-Null
            [void](Add-Artifact $cancelShot)
        } catch {
            Add-Result '8a. Cancel overlay screenshot' 'WARN' $_.Exception.Message
        }

        Send-KeyToWindow $region ([RegionCaptureSmokeNative]::VK_ESCAPE)

        if (-not (Wait-NoRegionWindow $script:Process.Id 10)) {
            throw "The Region capture window '$($region.Title)' did not close after Escape."
        }

        Start-Sleep -Seconds 2

        $after = Get-PngSnapshot $script:ScreenshotsFolder
        $newFiles = @()

        foreach ($path in $after.Keys) {
            $isNew = (-not $before.ContainsKey($path)) -or
                ($after[$path] -gt $before[$path])

            if ($isNew) {
                $newFiles += $path
            }
        }

        $script:CancelNewFiles = $newFiles

        if ($newFiles.Count -gt 0) {
            throw "Escape cancel created new PNG(s): $($newFiles -join ', ')"
        }

        return "Escape closed '$($region.Title)'; no new PNG appeared " +
            "(checked $($after.Count) PNG files)."
    } -Fatal)

    [void](Invoke-Step '9. Exit Stohs gracefully' {
        return Exit-StohsGracefully
    } -Fatal)
} catch {
    $existingFailures = @($script:Results | Where-Object { $_.Status -eq 'FAIL' })
    if ($existingFailures.Count -eq 0) {
        Add-Result 'Test run' 'FAIL' $_.Exception.Message
    }
    $runFailed = $true
} finally {
    # Best-effort cleanup of a region capture overlay left open by a failed step.
    Close-OpenRegionCapture

    # Always attempt the graceful exit, even if an earlier step failed.
    if (-not (Get-ResultStatus '9. Exit Stohs gracefully')) {
        try {
            $exitDetail = Exit-StohsGracefully
            Add-Result '9. Exit Stohs gracefully' 'PASS' "$exitDetail (performed during cleanup)"
        } catch {
            Add-Result '9. Exit Stohs gracefully' 'FAIL' $_.Exception.Message
        }
    }

    # Mark unreached steps.
    foreach ($step in $script:AllSteps) {
        if (-not (Get-ResultStatus $step)) {
            Add-Result $step 'SKIP' 'Not reached because an earlier step failed.'
        }
    }

    try {
        $overall = Write-Summary
        Write-Host ''
        if ($overall -eq 'PASS') {
            Write-Host 'Region capture smoke test PASSED.' -ForegroundColor Green
        } else {
            Write-Host 'Region capture smoke test FAILED.' -ForegroundColor Red
            $runFailed = $true
        }
    } catch {
        Write-Host "Could not write the summary: $($_.Exception.Message)" -ForegroundColor Red
        Write-Host 'Region capture smoke test FAILED.' -ForegroundColor Red
        if (-not $runFailed) {
            $runFailed = $true
        }
    }

    if ($runFailed) {
        exit 1
    }
}
