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
    Artifact directory. Defaults to ..\artifacts\region-capture-smoke.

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

$script:AllSteps = @(
    '1. Launch or reuse Stohs',
    '2. Find main window and dismiss start screen',
    '3. Resolve Capture nav target',
    '4. Trigger region capture (CLI forwarding)',
    '5. Wait for Region capture window and move over Capture nav item',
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
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\region-capture-smoke'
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
        [switch]$Fatal
    )

    try {
        $detail = & $Body
        if ($null -eq $detail -or "$detail" -eq '') {
            $detail = 'OK'
        }
        Add-Result $Name 'PASS' "$detail"
        return $true
    } catch {
        Add-Result $Name 'FAIL' $_.Exception.Message
        if ($Fatal) {
            throw
        }
        return $false
    }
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
            $name -notmatch 'Region capture' -and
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
        $_.Title -notmatch 'Region capture| - '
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

function Find-CaptureNavTarget {
    param(
        $MainElement,
        $MainRect
    )

    if ($MainElement) {
        try {
            $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
            $condition = New-Object Windows.Automation.PropertyCondition(
                [Windows.Automation.AutomationElement]::NameProperty, 'Capture')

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
                    Source = 'UIA element Name=Capture -> ' +
                        $element.Current.ControlType.ProgrammaticName +
                        " '$($element.Current.Name)'"
                }
            }
        } catch {
            # Fall through to the nav-button search.
        }

        try {
            # Fallback: the first Button in the left navigation column, below
            # the title bar. This adapts to the current DPI scaling and locale.
            $buttonCondition = New-Object Windows.Automation.PropertyCondition(
                [Windows.Automation.AutomationElement]::ControlTypeProperty,
                [Windows.Automation.ControlType]::Button)

            $buttons = @($MainElement.FindAll(
                [Windows.Automation.TreeScope]::Descendants, $buttonCondition))

            $navCandidates = @()
            foreach ($button in $buttons) {
                $rect = Get-UiaRect $button
                if (-not $rect) {
                    continue
                }

                if ($rect.Width -lt 50 -or $rect.Width -gt 400 -or
                    $rect.Height -lt 15 -or $rect.Height -gt 100) {
                    continue
                }

                if ($rect.Left -lt ($MainRect.Left + 5) -or
                    $rect.Left -gt ($MainRect.Left + [Math]::Min(500, $MainRect.Width * 0.45))) {
                    continue
                }

                if ($rect.Top -lt ($MainRect.Top + 20) -or
                    $rect.Bottom -gt ($MainRect.Top + [Math]::Min(400, $MainRect.Height * 0.5))) {
                    continue
                }

                $navCandidates += [pscustomobject]@{
                    Element = $button
                    Rect = $rect
                }
            }

            if ($navCandidates.Count -gt 0) {
                $chosen = $navCandidates |
                    Sort-Object { $_.Rect.Top }, { $_.Rect.Left } |
                    Select-Object -First 1

                return [pscustomobject]@{
                    Element = $chosen.Element
                    Rect = $chosen.Rect
                    Point = [pscustomobject]@{
                        X = [int](($chosen.Rect.Left + $chosen.Rect.Right) / 2)
                        Y = [int](($chosen.Rect.Top + $chosen.Rect.Bottom) / 2)
                    }
                    Source = 'UIA nav button fallback (' +
                        $chosen.Element.Current.ControlType.ProgrammaticName +
                        " '$($chosen.Element.Current.Name)')"
                }
            }
        } catch {
            # Fall through to the derived coordinates.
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

function Save-ScreenCapture {
    param(
        [string]$Path,
        $Bounds
    )

    $bitmap = New-Object System.Drawing.Bitmap $Bounds.Width, $Bounds.Height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)

    try {
        $graphics.CopyFromScreen($Bounds.Left, $Bounds.Top, 0, 0, $bitmap.Size)
        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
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

function Wait-RegionWindow {
    param(
        [int]$RunNumber,
        [int]$TimeoutSeconds = 20
    )

    $region = Wait-NativeWindow $script:Process.Id 'Region capture' $TimeoutSeconds
    if (-not $region) {
        throw "The Region capture window did not appear within $TimeoutSeconds seconds (run $RunNumber)."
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

    if (Wait-NoNativeWindow $script:Process.Id 'Region capture' $TimeoutSeconds) {
        return $false
    }

    Add-Result "$StepLabel quick-capture fallback" 'WARN' `
        'Region capture did not close after the mouse action; sending Enter.'

    Send-KeyToWindow $script:RegionNative ([RegionCaptureSmokeNative]::VK_RETURN)

    if (Wait-NoNativeWindow $script:Process.Id 'Region capture' $TimeoutSeconds) {
        return $true
    }

    Send-KeyToWindow $script:RegionNative ([RegionCaptureSmokeNative]::VK_ESCAPE)
    [void](Wait-NoNativeWindow $script:Process.Id 'Region capture' 5)
    throw 'The Region capture window did not close after the mouse action (and Enter fallback).'
}

# ---------------------------------------------------------------------------
# Shutdown and summary
# ---------------------------------------------------------------------------

function Close-OpenRegionCapture {
    if (-not $script:Process) {
        return
    }

    try {
        $region = Wait-NativeWindow $script:Process.Id 'Region capture' 1
        if (-not $region) {
            return
        }

        Send-KeyToWindow $region ([RegionCaptureSmokeNative]::VK_ESCAPE)

        if (-not (Wait-NoNativeWindow $script:Process.Id 'Region capture' 5)) {
            [void][RegionCaptureSmokeNative]::PostMessage(
                $region.Handle, [RegionCaptureSmokeNative]::WM_CLOSE,
                [UIntPtr]::Zero, [IntPtr]::Zero)
            [void](Wait-NoNativeWindow $script:Process.Id 'Region capture' 3)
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
        ChosenTarget = $chosenTarget
        RegionWindows = @($script:RegionRuns)
        Captures = [ordered]@{
            Control = $script:ControlCapture
            Drag = $script:DragCapture
            EscapeCancelStatus = (Get-ResultStatus '8. Press Escape and verify no new PNG')
            EscapeCancelNewFiles = @($script:CancelNewFiles)
        }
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
    [void]$lines.Add('- English UI is assumed for the window title "Region capture" and nav item "Capture".')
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

        $rectText = if ($target.Rect) {
            "$($target.Rect.Width)x$($target.Rect.Height) at $($target.Rect.Left),$($target.Rect.Top)"
        } else {
            'no UIA rectangle (derived fallback)'
        }

        return "Chosen rectangle: $rectText; click point " +
            "($($target.Point.X), $($target.Point.Y)); source: $($target.Source)."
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

    [void](Invoke-Step '6. Click Capture nav item and verify control-sized PNG' {
        $x = $script:CaptureTarget.Point.X
        $y = $script:CaptureTarget.Point.Y

        $currentRegion = Wait-NativeWindow $script:Process.Id 'Region capture' 1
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

        $currentRegion = Wait-NativeWindow $script:Process.Id 'Region capture' 1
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

        $currentRegion = Wait-NativeWindow $script:Process.Id 'Region capture' 1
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

        if (-not (Wait-NoNativeWindow $script:Process.Id 'Region capture' 10)) {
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
