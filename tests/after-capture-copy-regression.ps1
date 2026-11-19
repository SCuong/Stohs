#requires -Version 5.1
<#
.SYNOPSIS
    End-to-end regression test for the Stohs after-capture checkboxes, with
    emphasis on CopyImageToClipboard.

.DESCRIPTION
    Launches a fresh portable Stohs instance for every scenario, writes explicit
    TaskSettings values, triggers region capture through the single-instance CLI
    forwarder, and verifies:

      * whether a PNG was saved,
      * whether the clipboard still contains the sentinel image or a new capture,
      * clipboard sequence number, image dimensions and RGB hash,
      * editor AutoCopyImageToClipboard behavior,
      * default-task versus hotkey-task after-capture inheritance and overrides,
      * persistence across a graceful restart, including a UI toggle.

    The test backs up ApplicationConfig.json and HotkeysConfig.json before it
    changes anything and restores them in finally. It redirects screenshots to a
    unique subfolder below the portable Screenshots folder and removes only that
    subfolder at the end.

    This script does not build the application. It requires an already-built
    Stohs.exe and an interactive, unlocked desktop.

.PARAMETER Exe
    Path to Stohs.exe. Defaults to ..\Stohs\bin\Release\win-x64\Stohs.exe.

.PARAMETER OutDir
    Artifact directory. Defaults to ..\artifacts\tests\after-capture-copy-regression.

.PARAMETER SkipUiChecks
    Do not attempt UI Automation checkbox checks. Behavior checks still run.

.PARAMETER KeepExisting
    Fail instead of gracefully exiting an already-running Stohs instance.

.PARAMETER RelaxClipboardHash
    Downgrade a clipboard-image hash mismatch (against the saved PNG or the
    pre-capture reference crop) to WARN. The dimensions and "new image differs
    from sentinel" checks stay hard.

.PARAMETER TimeoutSeconds
    Per-capture timeout for the PNG / editor / clipboard waits. Defaults to 20.

.NOTES
    Run with Windows PowerShell 5.1 in STA mode:
        powershell.exe -NoProfile -Sta -ExecutionPolicy Bypass -File tests\after-capture-copy-regression.ps1

    The script moves the real mouse and briefly takes over the desktop. Do not
    use the mouse or keyboard while it runs.
#>
param(
    [string]$Exe = '',
    [string]$OutDir = '',
    [switch]$SkipUiChecks,
    [switch]$KeepExisting,
    [switch]$RelaxClipboardHash,
    [int]$TimeoutSeconds = 20
)

$ErrorActionPreference = 'Stop'

if ([System.Threading.Thread]::CurrentThread.GetApartmentState() -ne [System.Threading.ApartmentState]::STA) {
    throw "This test requires an STA PowerShell host. Run: powershell.exe -NoProfile -Sta -ExecutionPolicy Bypass -File `"$PSCommandPath`""
}

$script:ScriptStart = Get-Date
$script:RunId = Get-Date -Format 'yyyyMMdd-HHmmss'
$script:Results = New-Object System.Collections.ArrayList
$script:Evidence = New-Object System.Collections.ArrayList
$script:Artifacts = New-Object System.Collections.ArrayList
$script:Process = $null
$script:MainWindowElement = $null
$script:MainWindowNative = $null
$script:MainWindowRect = $null
$script:CaptureRect = $null
$script:Sentinel = $null
$script:ConfigBackupReady = $false
$script:ConfigRestored = $false
$script:LastMenuDismissClick = [datetime]::MinValue
$script:LastNavButtonClick = [datetime]::MinValue
$script:OriginalAppConfigBytes = $null
$script:OriginalHotkeysBytes = $null
$script:OriginalUploadersBytes = $null
$script:OriginalAppConfigText = ''
$script:OriginalHotkeysText = ''
$script:OriginalAppConfigExisted = $false
$script:OriginalHotkeysExisted = $false
$script:OriginalUploadersExisted = $false
$script:BackupFolderPath = ''
$script:OriginalBackupFolderExisted = $false
$script:OriginalBackupManifest = @{}
$script:BackupFolderRestoreReady = $false
$script:TestScreenshotsFolder = ''
$script:ScreenshotsRoot = ''
$script:AppConfigPath = ''
$script:HotkeysConfigPath = ''
$script:DataDir = ''
$script:ExeDir = ''
$script:TempBackupDir = ''
$script:BackupDir = ''
$script:TestSubfolderName = 'after-capture-copy-regression-' + $script:RunId
$script:UiLanguage = 'English'

if (-not $Exe) {
    $Exe = Join-Path $PSScriptRoot '..\Stohs\bin\Release\win-x64\Stohs.exe'
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "Stohs.exe was not found: $Exe"
}
$script:Exe = $Exe
$script:ExeDir = Split-Path -Parent $Exe

if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\artifacts\tests\after-capture-copy-regression'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$script:OutDir = $OutDir
$script:BackupDir = Join-Path $OutDir 'backup'
New-Item -ItemType Directory -Force -Path $script:BackupDir | Out-Null

$script:DataDir = Join-Path $script:ExeDir 'Stohs'
$script:AppConfigPath = Join-Path $script:DataDir 'ApplicationConfig.json'
$script:HotkeysConfigPath = Join-Path $script:DataDir 'HotkeysConfig.json'
$script:UploadersConfigPath = Join-Path $script:DataDir 'UploadersConfig.json'
$script:BackupFolderPath = Join-Path $script:DataDir 'Backup'
$script:ScreenshotsRoot = Join-Path $script:DataDir 'Screenshots'
$script:TestScreenshotsFolder = Join-Path $script:ScreenshotsRoot $script:TestSubfolderName

if (-not (Test-Path -LiteralPath $script:AppConfigPath -PathType Leaf)) {
    throw "ApplicationConfig.json was not found: $($script:AppConfigPath)"
}
if (-not (Test-Path -LiteralPath $script:HotkeysConfigPath -PathType Leaf)) {
    throw "HotkeysConfig.json was not found: $($script:HotkeysConfigPath)"
}

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

if (-not ('AfterCaptureRegressionNative' -as [type])) {
    Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class AfterCaptureRegressionNative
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

    [DllImport("user32.dll")]
    public static extern uint GetClipboardSequenceNumber();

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

$dpiAware = [AfterCaptureRegressionNative]::SetProcessDPIAware()
if (-not $dpiAware) {
    Write-Host 'SetProcessDPIAware returned false; the process may already be DPI-aware.' -ForegroundColor DarkGray
}

# ---------------------------------------------------------------------------
# Result and artifact helpers
# ---------------------------------------------------------------------------

function Add-Result {
    param(
        [string]$Case,
        [string]$Check,
        [ValidateSet('PASS', 'FAIL', 'WARN', 'SKIP')]
        [string]$Status,
        [string]$Expected = '',
        [string]$Actual = '',
        [string]$Detail = ''
    )

    $entry = [pscustomobject]@{
        Case = $Case
        Check = $Check
        Status = $Status
        Expected = $Expected
        Actual = $Actual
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

    $line = "[$Status] $Case / $Check"
    if ($Expected) { $line += " | expected: $Expected" }
    if ($Actual) { $line += " | actual: $Actual" }
    if ($Detail) { $line += " | $Detail" }

    Write-Host $line -ForegroundColor $color
}

function Add-Check {
    param(
        [string]$Case,
        [string]$Check,
        [bool]$Pass,
        [string]$Expected = '',
        [string]$Actual = '',
        [string]$Detail = ''
    )

    if ($Pass) {
        Add-Result $Case $Check 'PASS' $Expected $Actual $Detail
    } else {
        Add-Result $Case $Check 'FAIL' $Expected $Actual $Detail
    }

    return $Pass
}

function Add-Artifact {
    param([string]$Path)

    if ($Path -and (Test-Path -LiteralPath $Path -PathType Leaf)) {
        [void]$script:Artifacts.Add($Path)
        return $Path
    }

    return $null
}

function Add-CaseEvidence {
    param($Evidence)

    if ($null -ne $Evidence) {
        [void]$script:Evidence.Add([pscustomobject]$Evidence)
    }
}

function Get-OverallStatus {
    $failed = @($script:Results | Where-Object { $_.Status -eq 'FAIL' }).Count
    $warned = @($script:Results | Where-Object { $_.Status -eq 'WARN' }).Count

    if ($failed -gt 0) {
        return 'FAIL'
    }

    if ($warned -gt 0) {
        return 'PASS (with warnings)'
    }

    return 'PASS'
}

# ---------------------------------------------------------------------------
# JSON helpers
# ---------------------------------------------------------------------------

function Read-JsonFile {
    param([string]$Path)

    return (Get-Content -LiteralPath $Path -Raw -ErrorAction Stop | ConvertFrom-Json)
}

function Write-JsonFile {
    param(
        [string]$Path,
        $Object
    )

    $json = $Object | ConvertTo-Json -Depth 100
    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $json, $encoding)
}

function Set-JsonValue {
    param(
        $Object,
        [string]$Name,
        $Value
    )

    $property = $Object.PSObject.Properties[$Name]

    if ($null -eq $property) {
        $Object | Add-Member -NotePropertyName $Name -NotePropertyValue $Value -Force
    } else {
        $property.Value = $Value
    }
}

function Set-JsonPath {
    param(
        $Object,
        [string[]]$Path,
        $Value
    )

    $current = $Object

    for ($i = 0; $i -lt ($Path.Length - 1); $i++) {
        $name = $Path[$i]
        $property = $current.PSObject.Properties[$name]

        if ($null -eq $property -or $null -eq $property.Value) {
            $child = [pscustomobject]@{}
            if ($null -eq $property) {
                $current | Add-Member -NotePropertyName $name -NotePropertyValue $child -Force
            } else {
                $property.Value = $child
            }
            $current = $child
        } else {
            $current = $property.Value
        }
    }

    Set-JsonValue $current $Path[$Path.Length - 1] $Value
}

function Get-BytesHash {
    param([byte[]]$Bytes)

    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $hash = $sha.ComputeHash($Bytes)
    } finally {
        $sha.Dispose()
    }

    return (-join ($hash | ForEach-Object { $_.ToString('x2') }))
}

function Get-FileSha256 {
    param([string]$Path)

    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-FolderManifest {
    param([string]$Folder)

    $manifest = @{}

    if (Test-Path -LiteralPath $Folder) {
        foreach ($file in @(Get-ChildItem -LiteralPath $Folder -Recurse -File -Force -ErrorAction SilentlyContinue)) {
            $relative = $file.FullName.Substring($Folder.Length).TrimStart([char[]]@('\', '/'))
            $manifest[$relative] = Get-FileSha256 $file.FullName
        }
    }

    return ,$manifest
}

function Test-FolderManifest {
    param(
        [string]$Folder,
        [hashtable]$Expected
    )

    $actual = Get-FolderManifest $Folder

    if ($actual.Count -ne $Expected.Count) {
        return $false
    }

    foreach ($key in $Expected.Keys) {
        if (-not $actual.ContainsKey($key) -or $actual[$key] -ne $Expected[$key]) {
            return $false
        }
    }

    return $true
}

# ---------------------------------------------------------------------------
# Native window / UIA helpers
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
        if ($rect.IsEmpty) {
            return $null
        }

        return [pscustomobject]@{
            Left = [int][Math]::Floor($rect.Left)
            Top = [int][Math]::Floor($rect.Top)
            Right = [int][Math]::Ceiling($rect.Right)
            Bottom = [int][Math]::Ceiling($rect.Bottom)
            Width = [int][Math]::Ceiling($rect.Width)
            Height = [int][Math]::Ceiling($rect.Height)
        }
    } catch {
        return $null
    }
}

function Get-NativeWindows {
    param([int]$ProcessId)

    $list = @()

    foreach ($window in [AfterCaptureRegressionNative]::ListWindows([uint32]$ProcessId)) {
        $rect = New-Object 'AfterCaptureRegressionNative+RECT'
        $gotRect = [AfterCaptureRegressionNative]::GetWindowRect($window.Handle, [ref]$rect)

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

function Get-NativeWindowByHandle {
    param(
        [int]$ProcessId,
        [IntPtr]$Handle
    )

    return @(Get-NativeWindows $ProcessId | Where-Object { $_.Handle -eq $Handle }) | Select-Object -First 1
}

function Get-NativeWindowRect {
    param([IntPtr]$Handle)

    $rect = New-Object 'AfterCaptureRegressionNative+RECT'
    if ([AfterCaptureRegressionNative]::GetWindowRect($Handle, [ref]$rect)) {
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

function Find-MainWindowElement {
    param([int]$ProcessId)

    $candidates = @()

    foreach ($window in @(Get-UiaWindows $ProcessId)) {
        $name = Get-UiaName $window
        $className = Get-UiaClassName $window
        $rect = Get-UiaRect $window

        if ($rect -and
            $rect.Width -ge 600 -and $rect.Height -ge 400 -and
            $name -match '^Stohs' -and
            $name -notmatch '(?i)region capture|task settings|image editor' -and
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
        $_.Title -match '^Stohs' -and
        $_.Title -notmatch '(?i)region capture|task settings|image editor| - '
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

function Invoke-UiaElement {
    param($Element)

    if (-not $Element) {
        return $false
    }

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
        $pattern.Invoke()
        return $true
    } catch {
    }

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern)
        $pattern.Expand()
        return $true
    } catch {
    }

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
        $pattern.Toggle()
        return $true
    } catch {
    }

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern)
        $pattern.Select()
        return $true
    } catch {
    }

    $rect = Get-UiaRect $Element
    if ($rect) {
        $x = [int](($rect.Left + $rect.Right) / 2)
        $y = [int](($rect.Top + $rect.Bottom) / 2)
        [AfterCaptureRegressionNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 150
        [AfterCaptureRegressionNative]::mouse_event(
            [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 70
        [AfterCaptureRegressionNative]::mouse_event(
            [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
        return $true
    }

    return $false
}

function Invoke-RealMouseClick {
    param(
        $Rect,
        [int]$X = [int]::MinValue,
        [int]$Y = [int]::MinValue
    )

    if ($Rect) {
        $X = [int](($Rect.Left + $Rect.Right) / 2)
        $Y = [int](($Rect.Top + $Rect.Bottom) / 2)
    }

    if ($X -eq [int]::MinValue -or $Y -eq [int]::MinValue) {
        return $false
    }

    [AfterCaptureRegressionNative]::SetCursorPos($X, $Y) | Out-Null
    Start-Sleep -Milliseconds 150
    [AfterCaptureRegressionNative]::mouse_event(
        [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 70
    [AfterCaptureRegressionNative]::mouse_event(
        [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250

    return $true
}

function Get-UiaDescendantsByType {
    param(
        $Root,
        [string]$ControlType
    )

    try {
        $type = switch ($ControlType) {
            'Button' { [Windows.Automation.ControlType]::Button }
            'CheckBox' { [Windows.Automation.ControlType]::CheckBox }
            'Menu' { [Windows.Automation.ControlType]::Menu }
            'MenuItem' { [Windows.Automation.ControlType]::MenuItem }
            'Pane' { [Windows.Automation.ControlType]::Pane }
            'Text' { [Windows.Automation.ControlType]::Text }
            'Tree' { [Windows.Automation.ControlType]::Tree }
            'TreeItem' { [Windows.Automation.ControlType]::TreeItem }
            default { [Windows.Automation.ControlType]::Custom }
        }

        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ControlTypeProperty, $type)

        return @($Root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition))
    } catch {
        return @()
    }
}

function Find-UiaByName {
    param(
        $Root,
        [string]$Name,
        [string]$ControlType = ''
    )

    if (-not $Root) {
        return $null
    }

    try {
        $elements = @()
        if ($ControlType) {
            $elements = @(Get-UiaDescendantsByType $Root $ControlType)
        } else {
            $elements = @($Root.FindAll(
                [Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition))
        }

        foreach ($element in $elements) {
            if ((Get-UiaName $element) -eq $Name) {
                return $element
            }
        }
    } catch {
    }

    return $null
}

function Find-UiaByNameContains {
    param(
        $Root,
        [string]$Text,
        [string]$ControlType = ''
    )

    if (-not $Root) {
        return $null
    }

    try {
        $elements = @()
        if ($ControlType) {
            $elements = @(Get-UiaDescendantsByType $Root $ControlType)
        } else {
            $elements = @($Root.FindAll(
                [Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition))
        }

        $needle = Get-NormalizedLabel $Text

        foreach ($element in $elements) {
            $name = Get-NormalizedLabel (Get-UiaName $element)
            if ($needle -and $name.Contains($needle)) {
                return $element
            }
        }
    } catch {
    }

    return $null
}

function Get-ToggleState {
    param($Element)

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
        return [string]$pattern.Current.ToggleState
    } catch {
        return $null
    }
}

function Send-KeyToWindow {
    param(
        $NativeWindow,
        [byte]$VirtualKey
    )

    if (-not $NativeWindow -or $NativeWindow.Handle -eq [IntPtr]::Zero) {
        throw 'No window handle is available for keyboard input.'
    }

    [AfterCaptureRegressionNative]::FocusWindow($NativeWindow.Handle)
    Start-Sleep -Milliseconds 450

    if ([AfterCaptureRegressionNative]::GetForegroundWindow() -ne $NativeWindow.Handle) {
        [AfterCaptureRegressionNative]::FocusWindow($NativeWindow.Handle)
        Start-Sleep -Milliseconds 450
    }

    [AfterCaptureRegressionNative]::keybd_event($VirtualKey, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [AfterCaptureRegressionNative]::keybd_event(
        $VirtualKey, 0, [AfterCaptureRegressionNative]::KEYEVENTF_KEYUP, [UIntPtr]::Zero)
}

function Focus-MainWindow {
    if (-not $script:MainWindowNative) {
        return
    }

    [AfterCaptureRegressionNative]::FocusWindow($script:MainWindowNative.Handle)
    Start-Sleep -Milliseconds 500
}

function Assert-MainWindowForeground {
    if (-not $script:MainWindowNative) {
        throw 'The main window handle is not available.'
    }

    $handle = $script:MainWindowNative.Handle
    [AfterCaptureRegressionNative]::FocusWindow($handle)
    Start-Sleep -Milliseconds 600

    $foreground = [AfterCaptureRegressionNative]::GetForegroundWindow()

    if ($foreground -ne $handle) {
        [AfterCaptureRegressionNative]::BringWindowToTop($handle) | Out-Null
        [AfterCaptureRegressionNative]::SetForegroundWindow($handle) | Out-Null
        Start-Sleep -Milliseconds 600
        $foreground = [AfterCaptureRegressionNative]::GetForegroundWindow()
    }

    if ($foreground -ne $handle) {
        $message = "Stohs main window (HWND {0}) is not the foreground window (foreground HWND {1}). " +
            'Close or minimize the window covering it, then rerun.'
        throw ($message -f $handle.ToInt64(), $foreground.ToInt64())
    }
}

function Dismiss-BlockingWindows {
    param([int]$ProcessId)

    $dismissed = @()
    $deadline = (Get-Date).AddSeconds(30)

    while ((Get-Date) -lt $deadline) {
        $acted = $false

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
                        [void][AfterCaptureRegressionNative]::PostMessage(
                            $nativeHandle, [AfterCaptureRegressionNative]::WM_CLOSE,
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
            $blocking = @(Get-NativeWindows $ProcessId | Where-Object {
                $_.Visible -and $_.Title -match '(?i)welcome|start screen|hotkey|warning'
            }) | Select-Object -First 1

            if ($blocking) {
                [void][AfterCaptureRegressionNative]::PostMessage(
                    $blocking.Handle, [AfterCaptureRegressionNative]::WM_CLOSE,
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

# ---------------------------------------------------------------------------
# Process helpers
# ---------------------------------------------------------------------------

function Get-StohsProcesses {
    return @(Get-Process -Name 'Stohs' -ErrorAction SilentlyContinue)
}

function Get-StohsLogTail {
    $logsFolder = Join-Path $script:DataDir 'Logs'
    if (-not (Test-Path -LiteralPath $logsFolder)) {
        return ''
    }

    $log = Get-ChildItem -LiteralPath $logsFolder -Filter 'Stohs-Log-*.txt' -File -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTimeUtc -Descending |
        Select-Object -First 1

    if (-not $log) {
        return ''
    }

    try {
        return (Get-Content -LiteralPath $log.FullName -Tail 80 -ErrorAction Stop) -join [Environment]::NewLine
    } catch {
        return ''
    }
}

function Exit-ExistingStohs {
    $existing = @(Get-StohsProcesses)

    if ($existing.Count -eq 0) {
        return
    }

    if ($KeepExisting) {
        throw "Stohs is already running (PID(s): $($existing.Id -join ', ')). Close it first or omit -KeepExisting."
    }

    Add-Result 'setup' 'existing Stohs instance' 'WARN' 'no running instance' `
        ("PID(s): " + ($existing.Id -join ', ')) 'Sending -ExitStohs so the test can load explicit config values.'

    $forwarder = Start-Process -FilePath $script:Exe -ArgumentList @('-portable', '-ExitStohs') `
        -WorkingDirectory $script:ExeDir -PassThru

    if ($forwarder) {
        [void]$forwarder.WaitForExit(15000)
    }

    $deadline = (Get-Date).AddSeconds(25)
    while ((Get-Date) -lt $deadline) {
        $remaining = @(Get-StohsProcesses)
        if ($remaining.Count -eq 0) {
            return
        }
        Start-Sleep -Milliseconds 250
    }

    $remaining = @(Get-StohsProcesses)
    throw "Stohs did not exit after -ExitStohs. Remaining PID(s): $($remaining.Id -join ', '). Close them and rerun."
}

function Start-Stohs {
    $script:MainWindowElement = $null
    $script:MainWindowNative = $null
    $script:MainWindowRect = $null

    $script:Process = Start-Process -FilePath $script:Exe -ArgumentList @('-portable', '-NoHotkeys') `
        -WorkingDirectory $script:ExeDir -PassThru

    if (-not $script:Process) {
        throw 'Could not start Stohs.exe.'
    }

    $deadline = (Get-Date).AddSeconds(40)
    $dismissAt = (Get-Date).AddSeconds(3)
    $dismissAttempted = $false
    $main = $null

    while ((Get-Date) -lt $deadline) {
        if ($script:Process.HasExited) {
            $log = Get-StohsLogTail
            throw ("Stohs exited during startup (exit code {0}). Log tail: {1}{2}" -f `
                $script:Process.ExitCode, [Environment]::NewLine, $log)
        }

        $main = Find-MainWindowElement $script:Process.Id
        if ($main) {
            break
        }

        if (-not $dismissAttempted -and (Get-Date) -ge $dismissAt) {
            $dismissAttempted = $true
            [void](Dismiss-BlockingWindows $script:Process.Id)
            $main = Find-MainWindowElement $script:Process.Id
            if ($main) {
                break
            }
        }

        Start-Sleep -Milliseconds 250
    }

    if (-not $main) {
        $log = Get-StohsLogTail
        throw ("The Stohs main window did not appear within 40 seconds. Log tail: {0}{1}" -f `
            [Environment]::NewLine, $log)
    }

    [void](Dismiss-BlockingWindows $script:Process.Id)

    $mainCandidate = Find-MainWindowElement $script:Process.Id
    if (-not $mainCandidate) {
        $mainCandidate = $main
    }

    # Find-MainWindowElement returns a wrapper ({ Element, Rect, Title,
    # ClassName }). All UI Automation helpers need the real AutomationElement,
    # not the wrapper.
    $script:MainWindowElement = $mainCandidate.Element
    $script:MainWindowRect = $mainCandidate.Rect

    $script:MainWindowNative = Find-NativeMainWindow $script:Process.Id
    if (-not $script:MainWindowNative) {
        try {
            $handle = [IntPtr]$script:MainWindowElement.Current.NativeWindowHandle
            if ($handle -ne [IntPtr]::Zero) {
                $script:MainWindowNative = Get-NativeWindowByHandle $script:Process.Id $handle
            }
        } catch {
        }
    }

    if (-not $script:MainWindowNative) {
        throw 'Could not resolve the native Stohs main window.'
    }

    if (-not $script:MainWindowRect) {
        $script:MainWindowRect = Get-UiaRect $script:MainWindowElement
    }

    if (-not $script:MainWindowRect) {
        $script:MainWindowRect = Get-NativeWindowRect $script:MainWindowNative.Handle
    }

    if (-not $script:MainWindowRect) {
        throw 'Could not resolve the Stohs main window rectangle.'
    }

    Focus-MainWindow
    Start-Sleep -Milliseconds 500
    Assert-MainWindowForeground

    $processCount = @(Get-StohsProcesses).Count
    if ($processCount -ne 1) {
        throw "Expected one Stohs process after launch, found $processCount. Single-instance forwarding may have failed."
    }
}

function Stop-Stohs {
    if (-not $script:Process) {
        return
    }

    $process = $script:Process

    try {
        if ($process.HasExited) {
            $script:Process = $null
            return
        }
    } catch {
        $script:Process = $null
        return
    }

    $processId = $process.Id
    $forwarder = Start-Process -FilePath $script:Exe -ArgumentList @('-portable', '-ExitStohs') `
        -WorkingDirectory $script:ExeDir -PassThru

    if ($forwarder) {
        [void]$forwarder.WaitForExit(15000)
    }

    $exited = $false
    try {
        $exited = $process.WaitForExit(20000)
    } catch {
        $exited = $true
    }

    if (-not $exited) {
        Add-Result 'cleanup' 'graceful exit' 'FAIL' 'Stohs exits after -ExitStohs' `
            "PID $processId still running" 'Force-stopping the test instance.'
        Stop-Process -Id $processId -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    } else {
        Add-Result 'cleanup' 'graceful exit' 'PASS' 'Stohs exits after -ExitStohs' "PID $processId exited"
    }

    $script:Process = $null

    Start-Sleep -Milliseconds 500
    $remaining = @(Get-StohsProcesses)
    foreach ($extra in $remaining) {
        Add-Result 'cleanup' 'extra Stohs process' 'WARN' 'no extra Stohs process' `
            "PID $($extra.Id) still running" 'Force-stopping the extra test-created process.'
        Stop-Process -Id $extra.Id -Force -ErrorAction SilentlyContinue
    }
}

# ---------------------------------------------------------------------------
# Clipboard and image helpers
# ---------------------------------------------------------------------------

function Get-ClipboardSequence {
    return [uint32][AfterCaptureRegressionNative]::GetClipboardSequenceNumber()
}

function Get-ImageInfo {
    param([System.Drawing.Image]$Image)

    if ($null -eq $Image) {
        return $null
    }

    $width = $Image.Width
    $height = $Image.Height

    $clone = New-Object System.Drawing.Bitmap -ArgumentList $width, $height, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)

    try {
        $graphics = [System.Drawing.Graphics]::FromImage($clone)

        try {
            $graphics.Clear([System.Drawing.Color]::White)
            $graphics.DrawImage($Image, 0, 0, $width, $height)
        } finally {
            $graphics.Dispose()
        }

        $rect = New-Object System.Drawing.Rectangle 0, 0, $width, $height
        $data = $clone.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly,
            [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)

        try {
            $bytes = New-Object byte[] ($data.Stride * $height)
            [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)

            $sha = [System.Security.Cryptography.SHA256]::Create()
            try {
                $hashBytes = $sha.ComputeHash($bytes)
            } finally {
                $sha.Dispose()
            }

            $hash = -join ($hashBytes | ForEach-Object { $_.ToString('x2') })

            return [pscustomobject]@{
                Width = $width
                Height = $height
                Hash = $hash
            }
        } finally {
            $clone.UnlockBits($data)
        }
    } finally {
        $clone.Dispose()
    }
}

function Get-PngInfo {
    param([string]$Path)

    $stream = $null
    $image = $null
    $bitmap = $null

    try {
        $stream = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open,
            [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $image = [System.Drawing.Image]::FromStream($stream)
        $bitmap = New-Object System.Drawing.Bitmap $image
        return (Get-ImageInfo $bitmap)
    } finally {
        if ($bitmap) { $bitmap.Dispose() }
        if ($image) { $image.Dispose() }
        if ($stream) { $stream.Dispose() }
    }
}

function Get-ClipboardImage {
    for ($attempt = 0; $attempt -lt 10; $attempt++) {
        try {
            if ([System.Windows.Forms.Clipboard]::ContainsImage()) {
                $image = [System.Windows.Forms.Clipboard]::GetImage()
                if ($image) {
                    return $image
                }
            }

            $data = [System.Windows.Forms.Clipboard]::GetDataObject()
            if ($data) {
                foreach ($format in @('PNG', 'image/png')) {
                    if ($data.GetDataPresent($format)) {
                        $value = $data.GetData($format)
                        $stream = $null
                        $disposeStream = $false

                        if ($value -is [byte[]]) {
                            $stream = New-Object System.IO.MemoryStream -ArgumentList (,$value)
                            $disposeStream = $true
                        } elseif ($value -is [System.IO.MemoryStream]) {
                            $stream = $value
                        }

                        if ($stream) {
                            try {
                                $stream.Position = 0
                                $image = [System.Drawing.Image]::FromStream($stream)
                                return (New-Object System.Drawing.Bitmap -ArgumentList $image)
                            } finally {
                                if ($image) { $image.Dispose() }
                                if ($disposeStream -and $stream) { $stream.Dispose() }
                            }
                        }
                    }
                }
            }

            return $null
        } catch [System.Runtime.InteropServices.ExternalException] {
            Start-Sleep -Milliseconds 200
        } catch {
            Start-Sleep -Milliseconds 200
        }
    }

    return $null
}

function Get-ClipboardState {
    $sequence = Get-ClipboardSequence
    $image = Get-ClipboardImage

    if (-not $image) {
        return [pscustomobject]@{
            Seq = $sequence
            HasImage = $false
            Width = 0
            Height = 0
            Hash = ''
        }
    }

    try {
        $info = Get-ImageInfo $image
        return [pscustomobject]@{
            Seq = $sequence
            HasImage = $true
            Width = $info.Width
            Height = $info.Height
            Hash = $info.Hash
        }
    } finally {
        $image.Dispose()
    }
}

function Format-ClipboardState {
    param($State)

    if ($null -eq $State) {
        return 'null'
    }

    if (-not $State.HasImage) {
        return "seq=$($State.Seq) no-image"
    }

    return "seq=$($State.Seq) dims=$($State.Width)x$($State.Height) hash=$($State.Hash)"
}

function Set-ClipboardSentinel {
    $bitmap = New-Object System.Drawing.Bitmap 64, 48
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)

    try {
        $graphics.Clear([System.Drawing.Color]::FromArgb(255, 17, 99, 201))

        $brush1 = New-Object System.Drawing.SolidBrush -ArgumentList ([System.Drawing.Color]::FromArgb(255, 250, 220, 30))
        $brush2 = New-Object System.Drawing.SolidBrush -ArgumentList ([System.Drawing.Color]::FromArgb(255, 220, 40, 90))
        $brush3 = New-Object System.Drawing.SolidBrush -ArgumentList ([System.Drawing.Color]::FromArgb(255, 30, 210, 120))
        $pen = New-Object System.Drawing.Pen -ArgumentList ([System.Drawing.Color]::White), 3

        try {
            $graphics.FillRectangle($brush1, 0, 0, 32, 24)
            $graphics.FillRectangle($brush2, 32, 0, 32, 24)
            $graphics.FillRectangle($brush3, 0, 24, 32, 24)
            $graphics.FillRectangle($brush1, 32, 24, 32, 24)
            $graphics.DrawLine($pen, 0, 47, 63, 0)
        } finally {
            $brush1.Dispose()
            $brush2.Dispose()
            $brush3.Dispose()
            $pen.Dispose()
        }
    } finally {
        $graphics.Dispose()
    }

    $sentinelPath = Join-Path $script:OutDir 'clipboard-sentinel.png'
    $bitmap.Save($sentinelPath, [System.Drawing.Imaging.ImageFormat]::Png)
    [void](Add-Artifact $sentinelPath)

    $set = $false
    for ($attempt = 0; $attempt -lt 10 -and -not $set; $attempt++) {
        try {
            [System.Windows.Forms.Clipboard]::SetImage($bitmap)
            $set = $true
        } catch [System.Runtime.InteropServices.ExternalException] {
            Start-Sleep -Milliseconds 250
        }
    }

    $bitmap.Dispose()

    if (-not $set) {
        throw 'Could not set the clipboard sentinel image.'
    }

    Start-Sleep -Milliseconds 600

    $readBack = Get-ClipboardImage
    if (-not $readBack) {
        throw 'The clipboard sentinel image could not be read back.'
    }

    try {
        $info = Get-ImageInfo $readBack
    } finally {
        $readBack.Dispose()
    }

    $sequence = Get-ClipboardSequence

    return [pscustomobject]@{
        Seq = $sequence
        Width = $info.Width
        Height = $info.Height
        Hash = $info.Hash
    }
}

function Save-ClipboardEvidence {
    param(
        [string]$CaseId,
        [string]$Suffix = 'clipboard'
    )

    $image = Get-ClipboardImage
    if (-not $image) {
        return $null
    }

    $path = Join-Path $script:OutDir ("{0}-{1}.png" -f $CaseId, $Suffix)

    try {
        $image.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        $info = Get-ImageInfo $image
    } finally {
        $image.Dispose()
    }

    [void](Add-Artifact $path)

    return [pscustomobject]@{
        Path = $path
        Width = $info.Width
        Height = $info.Height
        Hash = $info.Hash
        Seq = (Get-ClipboardSequence)
    }
}

function Wait-NewClipboardImage {
    param(
        $Sentinel,
        [int]$ExpectedWidth,
        [int]$ExpectedHeight,
        [int]$Timeout = 15,
        [int]$PollMilliseconds = 250
    )

    $deadline = (Get-Date).AddSeconds($Timeout)
    $last = $null

    while ((Get-Date) -lt $deadline) {
        $last = Get-ClipboardState

        if ($last.Seq -ne $Sentinel.Seq -and
            $last.HasImage -and
            ([Math]::Abs($last.Width - $ExpectedWidth) -le 2) -and
            ([Math]::Abs($last.Height - $ExpectedHeight) -le 2) -and
            ($last.Hash -ne $Sentinel.Hash)) {
            return $last
        }

        Start-Sleep -Milliseconds $PollMilliseconds
    }

    return $last
}

function Test-ClipboardSentinel {
    param(
        $Sentinel,
        [int]$Samples = 4,
        [int]$IntervalMilliseconds = 1200
    )

    $observed = @()

    for ($i = 0; $i -lt $Samples; $i++) {
        $state = Get-ClipboardState
        $observed += $state

        $ok = ($state.Seq -eq $Sentinel.Seq) -and
            $state.HasImage -and
            ($state.Width -eq $Sentinel.Width) -and
            ($state.Height -eq $Sentinel.Height) -and
            ($state.Hash -eq $Sentinel.Hash)

        if (-not $ok) {
            return [pscustomobject]@{
                Ok = $false
                Sample = $i + 1
                State = $state
                Observed = $observed
            }
        }

        if ($i -lt ($Samples - 1)) {
            Start-Sleep -Milliseconds $IntervalMilliseconds
        }
    }

    return [pscustomobject]@{
        Ok = $true
        Sample = $Samples
        State = $observed[$observed.Count - 1]
        Observed = $observed
    }
}

# ---------------------------------------------------------------------------
# Screenshot helpers
# ---------------------------------------------------------------------------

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
    [void](Add-Artifact $Path)
    return $Path
}

function Get-ScreenCrop {
    param($Rect)

    $width = $Rect.Right - $Rect.Left
    $height = $Rect.Bottom - $Rect.Top

    if ($width -le 0 -or $height -le 0) {
        throw "Invalid screen crop rectangle: $($Rect.Left),$($Rect.Top) $($width)x$($height)"
    }

    $bitmap = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)

    try {
        $graphics.CopyFromScreen($Rect.Left, $Rect.Top, 0, 0, $bitmap.Size)
    } catch {
        $graphics.Dispose()
        $bitmap.Dispose()
        throw
    }

    $graphics.Dispose()
    return $bitmap
}

function Save-ScreenCrop {
    param(
        $Rect,
        [string]$Path
    )

    $bitmap = Get-ScreenCrop $Rect
    try {
        return (Save-BitmapPng $bitmap $Path)
    } finally {
        $bitmap.Dispose()
    }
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

function Get-NewPngs {
    param(
        [string]$Folder,
        [hashtable]$Before
    )

    $newFiles = @()

    if (Test-Path -LiteralPath $Folder) {
        foreach ($file in @(Get-ChildItem -LiteralPath $Folder -Filter '*.png' `
            -Recurse -File -ErrorAction SilentlyContinue)) {
            $isNew = (-not $Before.ContainsKey($file.FullName)) -or
                ($Before[$file.FullName] -ne $file.LastWriteTimeUtc)

            if ($isNew) {
                $newFiles += $file
            }
        }
    }

    return $newFiles
}

function Wait-NewPng {
    param(
        [string]$Folder,
        [hashtable]$Before,
        [int]$Timeout = 20
    )

    $deadline = (Get-Date).AddSeconds($Timeout)
    $lastError = ''

    while ((Get-Date) -lt $deadline) {
        $files = @()

        if (Test-Path -LiteralPath $Folder) {
            $files = @(Get-ChildItem -LiteralPath $Folder -Filter '*.png' `
                -Recurse -File -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTimeUtc -Descending)
        }

        foreach ($file in $files) {
            $isNew = (-not $Before.ContainsKey($file.FullName)) -or
                ($Before[$file.FullName] -ne $file.LastWriteTimeUtc)

            if (-not $isNew -or $file.Length -le 0) {
                continue
            }

            try {
                $info = Get-PngInfo $file.FullName
                if ($info) {
                    return [pscustomobject]@{
                        Path = $file.FullName
                        Width = $info.Width
                        Height = $info.Height
                        Hash = $info.Hash
                        Length = $file.Length
                        LastWriteTime = $file.LastWriteTime
                    }
                }
            } catch {
                $lastError = $_.Exception.Message
            }
        }

        Start-Sleep -Milliseconds 250
    }

    throw "No new PNG appeared in '$Folder' within $Timeout seconds. $lastError"
}

function Get-CaptureTargetRect {
    $main = $script:MainWindowRect
    if (-not $main) {
        throw 'The main window rectangle is not available.'
    }

    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $width = 320
    $height = 180

    $x = $main.Left + 300
    $y = $main.Top + 250

    if (($x + $width) -gt ($main.Right - 20)) {
        $x = $main.Right - $width - 20
    }

    if (($y + $height) -gt ($main.Bottom - 20)) {
        $y = $main.Bottom - $height - 20
    }

    if ($x -lt ($screen.Left + 10)) { $x = $screen.Left + 10 }
    if ($y -lt ($screen.Top + 10)) { $y = $screen.Top + 10 }
    if (($x + $width) -gt ($screen.Right - 10)) { $x = $screen.Right - $width - 10 }
    if (($y + $height) -gt ($screen.Bottom - 10)) { $y = $screen.Bottom - $height - 10 }

    if ($x -lt $screen.Left -or $y -lt $screen.Top -or
        ($x + $width) -gt $screen.Right -or ($y + $height) -gt $screen.Bottom) {
        throw "Could not fit a ${width}x${height} capture region on the primary screen."
    }

    return [pscustomobject]@{
        Left = $x
        Top = $y
        Right = $x + $width
        Bottom = $y + $height
        Width = $width
        Height = $height
    }
}

# ---------------------------------------------------------------------------
# Config helpers
# ---------------------------------------------------------------------------

function Backup-Configs {
    # Only enable restore after this backup attempt has fully succeeded. If the
    # second (post-exit) backup fails, do not restore an older pre-exit snapshot
    # over settings the app may have saved while exiting.
    $script:ConfigBackupReady = $false
    $script:OriginalAppConfigExisted = Test-Path -LiteralPath $script:AppConfigPath -PathType Leaf
    $script:OriginalHotkeysExisted = Test-Path -LiteralPath $script:HotkeysConfigPath -PathType Leaf
    $script:OriginalUploadersExisted = Test-Path -LiteralPath $script:UploadersConfigPath -PathType Leaf
    $script:OriginalBackupFolderExisted = Test-Path -LiteralPath $script:BackupFolderPath -PathType Container

    if (-not $script:OriginalAppConfigExisted) {
        throw "ApplicationConfig.json was not found: $($script:AppConfigPath)"
    }
    if (-not $script:OriginalHotkeysExisted) {
        throw "HotkeysConfig.json was not found: $($script:HotkeysConfigPath)"
    }

    $script:OriginalAppConfigBytes = [System.IO.File]::ReadAllBytes($script:AppConfigPath)
    $script:OriginalHotkeysBytes = [System.IO.File]::ReadAllBytes($script:HotkeysConfigPath)
    $script:OriginalAppConfigText = [System.IO.File]::ReadAllText($script:AppConfigPath)
    $script:OriginalHotkeysText = [System.IO.File]::ReadAllText($script:HotkeysConfigPath)

    if ($script:OriginalUploadersExisted) {
        $script:OriginalUploadersBytes = [System.IO.File]::ReadAllBytes($script:UploadersConfigPath)
    } else {
        $script:OriginalUploadersBytes = $null
    }

    $script:TempBackupDir = Join-Path ([System.IO.Path]::GetTempPath()) `
        ("StohsAfterCaptureRegression-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $script:TempBackupDir | Out-Null

    Copy-Item -LiteralPath $script:AppConfigPath -Destination (Join-Path $script:BackupDir 'ApplicationConfig.json') -Force
    Copy-Item -LiteralPath $script:HotkeysConfigPath -Destination (Join-Path $script:BackupDir 'HotkeysConfig.json') -Force
    Copy-Item -LiteralPath $script:AppConfigPath -Destination (Join-Path $script:TempBackupDir 'ApplicationConfig.json') -Force
    Copy-Item -LiteralPath $script:HotkeysConfigPath -Destination (Join-Path $script:TempBackupDir 'HotkeysConfig.json') -Force

    if ($script:OriginalUploadersExisted) {
        Copy-Item -LiteralPath $script:UploadersConfigPath -Destination (Join-Path $script:BackupDir 'UploadersConfig.json') -Force
        Copy-Item -LiteralPath $script:UploadersConfigPath -Destination (Join-Path $script:TempBackupDir 'UploadersConfig.json') -Force
    }

    if ($script:OriginalBackupFolderExisted) {
        $artifactBackupFolder = Join-Path $script:BackupDir 'Backup'
        if (Test-Path -LiteralPath $artifactBackupFolder) {
            Remove-Item -LiteralPath $artifactBackupFolder -Recurse -Force
        }

        Copy-Item -LiteralPath $script:BackupFolderPath -Destination $artifactBackupFolder -Recurse -Force
        Copy-Item -LiteralPath $script:BackupFolderPath -Destination (Join-Path $script:TempBackupDir 'Backup') -Recurse -Force

        $script:OriginalBackupManifest = Get-FolderManifest $script:BackupFolderPath
        $script:BackupFolderRestoreReady = $true
    } else {
        $script:OriginalBackupManifest = @{}
        $script:BackupFolderRestoreReady = $true
    }

    $appHash = Get-BytesHash $script:OriginalAppConfigBytes
    $hotkeysHash = Get-BytesHash $script:OriginalHotkeysBytes
    $uploadersHash = ''
    if ($script:OriginalUploadersBytes) {
        $uploadersHash = Get-BytesHash $script:OriginalUploadersBytes
    }

    $backupAppHash = Get-FileSha256 (Join-Path $script:TempBackupDir 'ApplicationConfig.json')
    $backupHotkeysHash = Get-FileSha256 (Join-Path $script:TempBackupDir 'HotkeysConfig.json')

    if ($appHash -ne $backupAppHash -or $hotkeysHash -ne $backupHotkeysHash) {
        throw 'Config backup verification failed.'
    }

    if ($script:OriginalUploadersExisted) {
        $backupUploadersHash = Get-FileSha256 (Join-Path $script:TempBackupDir 'UploadersConfig.json')
        if ($uploadersHash -ne $backupUploadersHash) {
            throw 'UploadersConfig.json backup verification failed.'
        }
    }

    if ($script:OriginalBackupFolderExisted) {
        $tempBackupFolder = Join-Path $script:TempBackupDir 'Backup'
        if (-not (Test-FolderManifest $tempBackupFolder $script:OriginalBackupManifest)) {
            throw 'Backup folder backup verification failed.'
        }
    }

    $script:ConfigBackupReady = $true

    Add-Result 'setup' 'config backup' 'PASS' 'byte-identical backups' `
        "app=$appHash hotkeys=$hotkeysHash uploaders=$uploadersHash" `
        "Temp backup: $($script:TempBackupDir); Backup folder files: $($script:OriginalBackupManifest.Count)"
}

function Restore-Configs {
    if (-not $script:ConfigBackupReady -or $script:ConfigRestored) {
        return
    }

    $restored = $true

    try {
        $remaining = @(Get-StohsProcesses)
        foreach ($process in $remaining) {
            Add-Result 'cleanup' 'config restore precheck' 'WARN' 'no Stohs process' `
                "PID $($process.Id) still running" 'Force-stopping before restoring config files.'
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        }

        if ($remaining.Count -gt 0) {
            Start-Sleep -Milliseconds 800
        }

        if ($script:OriginalAppConfigExisted) {
            [System.IO.File]::WriteAllBytes($script:AppConfigPath, $script:OriginalAppConfigBytes)
        } elseif (Test-Path -LiteralPath $script:AppConfigPath) {
            Remove-Item -LiteralPath $script:AppConfigPath -Force
        }

        if ($script:OriginalHotkeysExisted) {
            [System.IO.File]::WriteAllBytes($script:HotkeysConfigPath, $script:OriginalHotkeysBytes)
        } elseif (Test-Path -LiteralPath $script:HotkeysConfigPath) {
            Remove-Item -LiteralPath $script:HotkeysConfigPath -Force
        }

        if ($script:OriginalUploadersExisted) {
            [System.IO.File]::WriteAllBytes($script:UploadersConfigPath, $script:OriginalUploadersBytes)
        } elseif (Test-Path -LiteralPath $script:UploadersConfigPath) {
            Remove-Item -LiteralPath $script:UploadersConfigPath -Force
        }

        if ($script:BackupFolderRestoreReady) {
            if ($script:OriginalBackupFolderExisted) {
                $tempBackupFolder = Join-Path $script:TempBackupDir 'Backup'
                if (-not (Test-Path -LiteralPath $tempBackupFolder -PathType Container)) {
                    throw "The temporary Backup folder copy is missing: $tempBackupFolder"
                }

                if (Test-Path -LiteralPath $script:BackupFolderPath) {
                    Remove-Item -LiteralPath $script:BackupFolderPath -Recurse -Force
                }

                Copy-Item -LiteralPath $tempBackupFolder -Destination $script:BackupFolderPath -Recurse -Force
            } elseif (Test-Path -LiteralPath $script:BackupFolderPath) {
                Remove-Item -LiteralPath $script:BackupFolderPath -Recurse -Force
            }
        }

        $appHash = Get-FileSha256 $script:AppConfigPath
        $hotkeysHash = Get-FileSha256 $script:HotkeysConfigPath
        $expectedAppHash = Get-BytesHash $script:OriginalAppConfigBytes
        $expectedHotkeysHash = Get-BytesHash $script:OriginalHotkeysBytes

        if ($appHash -ne $expectedAppHash -or $hotkeysHash -ne $expectedHotkeysHash) {
            $restored = $false
        }

        if ($script:OriginalUploadersExisted) {
            $uploadersHash = Get-FileSha256 $script:UploadersConfigPath
            $expectedUploadersHash = Get-BytesHash $script:OriginalUploadersBytes
            if ($uploadersHash -ne $expectedUploadersHash) {
                $restored = $false
            }
        } elseif (Test-Path -LiteralPath $script:UploadersConfigPath) {
            $restored = $false
        }

        if ($script:BackupFolderRestoreReady) {
            if (-not (Test-FolderManifest $script:BackupFolderPath $script:OriginalBackupManifest)) {
                $restored = $false
            }
        }
    } catch {
        $restored = $false
        Add-Result 'cleanup' 'config restore' 'FAIL' 'restore original configs' `
            $_.Exception.Message "Backup remains at $($script:TempBackupDir)"
    }

    if ($restored) {
        Add-Result 'cleanup' 'config restore' 'PASS' `
            'original ApplicationConfig.json, HotkeysConfig.json, UploadersConfig.json and Backup folder' `
            'restored and hash-verified' "Backup: $($script:TempBackupDir)"
        $script:ConfigRestored = $true
    } else {
        Add-Result 'cleanup' 'config restore' 'FAIL' 'original configs' 'hash mismatch' `
            "Restore manually from $($script:TempBackupDir)"
    }
}

function Set-TestDefaultTaskSettings {
    param(
        $AppConfig,
        [string]$AfterCaptureJob,
        [bool]$EditorAutoCopy
    )

    $settings = $AppConfig
    $defaults = $settings.DefaultTaskSettings

    Set-JsonValue $settings 'ShowStartScreen' $false
    Set-JsonValue $settings 'Language' $script:UiLanguage
    Set-JsonValue $settings 'DisableHotkeys' $true
    Set-JsonValue $settings 'ShowTray' $true
    Set-JsonValue $settings 'SilentRun' $false
    Set-JsonValue $settings 'FirstTimeMinimizeToTray' $false
    Set-JsonValue $settings 'AutoCheckUpdate' $false
    Set-JsonValue $settings 'AutoCleanupBackupFiles' $false
    Set-JsonValue $settings 'AutoCleanupLogFiles' $false
    Set-JsonValue $settings 'HistorySaveTasks' $false
    Set-JsonValue $settings 'RecentTasksSave' $false
    Set-JsonValue $settings 'SaveSettingsAfterTaskCompleted' $true
    Set-JsonValue $settings 'TrayAutoExpandCaptureMenu' $false
    Set-JsonValue $settings 'ActionsToolbarRunAtStartup' $false
    Set-JsonValue $settings 'ShowClipboardContentViewer' $false
    Set-JsonValue $settings 'UseAlternativeClipboardCopyImage' $false
    Set-JsonValue $settings 'DefaultClipboardCopyImageFillBackground' $true
    Set-JsonValue $settings 'UseAlternativeClipboardGetImage' $false
    Set-JsonValue $settings 'UseCustomScreenshotsPath' $false
    Set-JsonValue $settings 'CustomScreenshotsPath' ''
    Set-JsonValue $settings 'CustomScreenshotsPath2' ''
    Set-JsonValue $settings 'SaveImageSubFolderPattern' $script:TestSubfolderName
    Set-JsonValue $settings 'SaveImageSubFolderPatternWindow' ''

    Set-JsonValue $defaults 'Description' ''
    Set-JsonValue $defaults 'Job' 'None'
    Set-JsonValue $defaults 'UseDefaultAfterCaptureJob' $true
    Set-JsonValue $defaults 'AfterCaptureJob' $AfterCaptureJob
    Set-JsonValue $defaults 'UseDefaultAfterUploadJob' $true
    Set-JsonValue $defaults 'AfterUploadJob' 'CopyURLToClipboard'
    Set-JsonValue $defaults 'UseDefaultDestinations' $true
    Set-JsonValue $defaults 'OverrideFTP' $false
    Set-JsonValue $defaults 'OverrideCustomUploader' $false
    Set-JsonValue $defaults 'OverrideScreenshotsFolder' $false
    Set-JsonValue $defaults 'ScreenshotsFolder' ''
    Set-JsonValue $defaults 'UseDefaultGeneralSettings' $true
    Set-JsonValue $defaults 'UseDefaultImageSettings' $true
    Set-JsonValue $defaults 'UseDefaultCaptureSettings' $true
    Set-JsonValue $defaults 'UseDefaultUploadSettings' $true
    Set-JsonValue $defaults 'UseDefaultActions' $true
    Set-JsonValue $defaults 'UseDefaultToolsSettings' $true
    Set-JsonValue $defaults 'UseDefaultAdvancedSettings' $true
    Set-JsonValue $defaults 'WatchFolderEnabled' $false
    Set-JsonValue $defaults 'WatchFolderList' @()
    Set-JsonValue $defaults 'ExternalPrograms' @()

    Set-JsonPath $defaults @('GeneralSettings', 'PlaySoundAfterCapture') $false
    Set-JsonPath $defaults @('GeneralSettings', 'PlaySoundAfterUpload') $false
    Set-JsonPath $defaults @('GeneralSettings', 'PlaySoundAfterAction') $false
    Set-JsonPath $defaults @('GeneralSettings', 'ShowToastNotificationAfterTaskCompleted') $false
    Set-JsonPath $defaults @('GeneralSettings', 'ToastWindowAutoHide') $true
    Set-JsonPath $defaults @('GeneralSettings', 'DisableNotificationsOnFullscreen') $true

    Set-JsonPath $defaults @('ImageSettings', 'ImageFormat') 'PNG'
    Set-JsonPath $defaults @('ImageSettings', 'ImagePNGBitDepth') 'Default'
    Set-JsonPath $defaults @('ImageSettings', 'ImageAutoUseJPEG') $false
    Set-JsonPath $defaults @('ImageSettings', 'ImageAutoJPEGQuality') $false
    Set-JsonPath $defaults @('ImageSettings', 'FileExistAction') 'UniqueName'
    Set-JsonPath $defaults @('ImageSettings', 'ShowImageEffectsWindowAfterCapture') $false
    Set-JsonPath $defaults @('ImageSettings', 'ImageEffectOnlyRegionCapture') $false
    Set-JsonPath $defaults @('ImageSettings', 'UseRandomImageEffect') $false

    Set-JsonPath $defaults @('CaptureSettings', 'ShowCursor') $false
    Set-JsonPath $defaults @('CaptureSettings', 'ScreenshotDelay') 0.0
    Set-JsonPath $defaults @('CaptureSettings', 'CaptureTransparent') $false
    Set-JsonPath $defaults @('CaptureSettings', 'CaptureShadow') $false
    Set-JsonPath $defaults @('CaptureSettings', 'CaptureClientArea') $false
    Set-JsonPath $defaults @('CaptureSettings', 'CaptureAutoHideTaskbar') $false
    Set-JsonPath $defaults @('CaptureSettings', 'CaptureAutoHideDesktopIcons') $false
    Set-JsonPath $defaults @('CaptureSettings', 'HDRScreenshotColorCorrection') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'QuickCapture') $true
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'MultiRegionMode') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'DetectWindows') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'DetectControls') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'ActiveMonitorMode') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'BackgroundDimStrength') 0
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'DimAllExceptSelection') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'CompactToolbar') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'ShowInfo') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'ShowMagnifier') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'ShowCenterCrosshair') $false
    Set-JsonPath $defaults @('CaptureSettings', 'RegionCaptureOptions', 'ShowScreenCrosshair') $false

    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'AutoCopyImageToClipboard') $EditorAutoCopy
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'AutoCloseEditorOnTask') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'ShowExitConfirmation') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'ShowInsertImageDialog') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'ShowNotifications') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'RememberWindowState') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'IsWindowMaximized') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'QuickCrop') $false
    Set-JsonPath $defaults @('ToolsSettings', 'ImageEditorOptions', 'ZoomToFitOnOpen') $false

    Set-JsonPath $defaults @('AdvancedSettings', 'AutoClearClipboard') $false
    Set-JsonPath $defaults @('AdvancedSettings', 'RegionCaptureDisableAnnotation') $false
}

function New-TestHotkeysConfig {
    param(
        [string]$HotkeyMode,
        [string]$HotkeyAfterCaptureJob,
        [string]$HotkeyDescription
    )

    $hotkeys = $script:OriginalHotkeysText | ConvertFrom-Json

    if ($HotkeyMode -eq 'none') {
        return $hotkeys
    }

    $rectangleTask = @($hotkeys.Hotkeys | Where-Object {
        $_.TaskSettings -and $_.TaskSettings.Job -eq 'RectangleRegion'
    }) | Select-Object -First 1

    if (-not $rectangleTask) {
        throw 'HotkeysConfig.json does not contain a RectangleRegion task to use for the workflow cases.'
    }

    $task = $rectangleTask.TaskSettings

    Set-JsonValue $task 'Description' $HotkeyDescription
    Set-JsonValue $task 'Job' 'RectangleRegion'
    Set-JsonValue $task 'UseDefaultAfterCaptureJob' ($HotkeyMode -eq 'inherit')
    Set-JsonValue $task 'AfterCaptureJob' $HotkeyAfterCaptureJob
    Set-JsonValue $task 'UseDefaultAfterUploadJob' $true
    Set-JsonValue $task 'UseDefaultDestinations' $true
    Set-JsonValue $task 'OverrideFTP' $false
    Set-JsonValue $task 'OverrideCustomUploader' $false
    Set-JsonValue $task 'OverrideScreenshotsFolder' $false
    Set-JsonValue $task 'ScreenshotsFolder' ''
    Set-JsonValue $task 'UseDefaultGeneralSettings' $true
    Set-JsonValue $task 'GeneralSettings' $null
    Set-JsonValue $task 'UseDefaultImageSettings' $true
    Set-JsonValue $task 'ImageSettings' $null
    Set-JsonValue $task 'UseDefaultCaptureSettings' $true
    Set-JsonValue $task 'CaptureSettings' $null
    Set-JsonValue $task 'UseDefaultUploadSettings' $true
    Set-JsonValue $task 'UploadSettings' $null
    Set-JsonValue $task 'UseDefaultActions' $true
    Set-JsonValue $task 'ExternalPrograms' $null
    Set-JsonValue $task 'UseDefaultToolsSettings' $true
    Set-JsonValue $task 'ToolsSettings' $null
    Set-JsonValue $task 'UseDefaultAdvancedSettings' $true
    Set-JsonValue $task 'AdvancedSettings' $null
    Set-JsonValue $task 'WatchFolderEnabled' $false
    Set-JsonValue $task 'WatchFolderList' @()

    return $hotkeys
}

function Write-TestConfigs {
    param(
        [string]$AfterCaptureJob,
        [bool]$EditorAutoCopy,
        [string]$HotkeyMode = 'none',
        [string]$HotkeyAfterCaptureJob = '',
        [string]$HotkeyDescription = ''
    )

    $appConfig = $script:OriginalAppConfigText | ConvertFrom-Json

    Set-TestDefaultTaskSettings $appConfig $AfterCaptureJob $EditorAutoCopy

    $hotkeysConfig = New-TestHotkeysConfig $HotkeyMode $HotkeyAfterCaptureJob $HotkeyDescription

    Write-JsonFile $script:AppConfigPath $appConfig
    Write-JsonFile $script:HotkeysConfigPath $hotkeysConfig

    $null = Read-JsonFile $script:AppConfigPath
    $null = Read-JsonFile $script:HotkeysConfigPath

    Add-Result 'setup' 'test config written' 'PASS' $AfterCaptureJob `
        "editorAutoCopy=$EditorAutoCopy hotkeyMode=$HotkeyMode" `
        "appSha256=$(Get-FileSha256 $script:AppConfigPath) hotkeysSha256=$(Get-FileSha256 $script:HotkeysConfigPath)"
}

function Test-FlagString {
    param(
        [string]$Flags,
        [string]$Flag
    )

    if ($null -eq $Flags) {
        return $false
    }

    $flagValues = @{
        ShowQuickTaskMenu = 1
        ShowAfterCaptureWindow = 2
        BeautifyImage = 4
        AddImageEffects = 8
        AnnotateImage = 16
        OpenInPhotoEditor = 32
        CopyImageToClipboard = 64
        PinToScreen = 128
        SendImageToPrinter = 256
        SaveImageToFile = 512
        SaveImageToFileWithDialog = 1024
        SaveThumbnailImageToFile = 2048
        PerformActions = 4096
        CopyFileToClipboard = 8192
        CopyFilePathToClipboard = 16384
        CopyFolderPathToClipboard = 32768
        ShowInExplorer = 65536
        AnalyzeImage = 131072
        ScanQRCode = 262144
        DoOCR = 524288
        ShowBeforeUploadWindow = 1048576
        UploadImageToHost = 2097152
        DeleteFile = 4194304
    }

    $trimmed = $Flags.Trim()
    if ($trimmed -match '^\d+$') {
        $numeric = [long]$trimmed
        if ($flagValues.ContainsKey($Flag)) {
            return (($numeric -band [long]$flagValues[$Flag]) -ne 0)
        }
        return $false
    }

    $parts = @($Flags -split ',' | ForEach-Object { $_.Trim() })
    return ($parts -contains $Flag)
}

function Get-ConfigAfterCaptureJob {
    $config = Read-JsonFile $script:AppConfigPath
    return [string]$config.DefaultTaskSettings.AfterCaptureJob
}

function Wait-ConfigFlag {
    param(
        [string]$Flag,
        [bool]$Expected,
        [int]$Timeout = 5
    )

    $deadline = (Get-Date).AddSeconds($Timeout)

    while ((Get-Date) -lt $deadline) {
        try {
            $job = Get-ConfigAfterCaptureJob
            if ((Test-FlagString $job $Flag) -eq $Expected) {
                return $true
            }
        } catch {
        }

        Start-Sleep -Milliseconds 250
    }

    return $false
}

# ---------------------------------------------------------------------------
# UI check helpers
# ---------------------------------------------------------------------------

function Get-ElementLabel {
    param($Element)

    $label = Get-UiaName $Element

    try {
        foreach ($text in @(Get-UiaDescendantsByType $Element 'Text')) {
            $textName = Get-UiaName $text
            if ($textName) {
                $label += ' ' + $textName
            }
        }
    } catch {
    }

    return $label.Trim()
}

function Get-NormalizedLabel {
    param([string]$Text)

    if ([string]::IsNullOrEmpty($Text)) {
        return ''
    }

    # Strip diacritics first so English labels with spaces and Vietnamese
    # labels both normalize to a stable ASCII skeleton.
    $decomposed = $Text.Normalize([System.Text.NormalizationForm]::FormD)
    $builder = New-Object System.Text.StringBuilder

    foreach ($character in $decomposed.ToCharArray()) {
        if ([System.Globalization.CharUnicodeInfo]::GetUnicodeCategory($character) -ne
            [System.Globalization.UnicodeCategory]::NonSpacingMark) {
            [void]$builder.Append($character)
        }
    }

    return ($builder.ToString() -replace '[^A-Za-z0-9]', '').ToLowerInvariant()
}

function Get-AfterCaptureTaskAliases {
    param([string]$Task)

    switch ($Task) {
        'CopyImageToClipboard' {
            return @('copyimagetoclipboard', 'saochephinhanhvaobonhotam', 'saochepanh')
        }
        'SaveImageToFile' {
            return @('saveimagetofile', 'luuhinhanhvaotep', 'luuanh')
        }
        'AnnotateImage' {
            return @(
                'openinimageeditor',
                'annotateimage',
                'motrongtrinhchinhsuaanh',
                'motrongtrinhchinhsuahinhanh',
                'mobangtrinhchinhsuaanh',
                'chuthichhinhanh',
                'chuthichanh'
            )
        }
        default {
            return @((Get-NormalizedLabel $Task))
        }
    }
}

function Test-AfterCaptureTaskLabel {
    param(
        [string]$Label,
        [string]$Task
    )

    $normalized = Get-NormalizedLabel $Label
    if (-not $normalized) {
        return $false
    }

    foreach ($alias in @(Get-AfterCaptureTaskAliases $Task)) {
        if ($alias -and $normalized -eq $alias) {
            return $true
        }
    }

    return $false
}

function Find-CheckBoxByLabel {
    param(
        $Root,
        [string]$Text
    )

    if (-not $Root) {
        return $null
    }

    $aliases = @(Get-AfterCaptureTaskAliases $Text)
    $normalizedText = Get-NormalizedLabel $Text
    if ($normalizedText -and -not ($aliases -contains $normalizedText)) {
        $aliases += $normalizedText
    }

    foreach ($checkBox in @(Get-UiaDescendantsByType $Root 'CheckBox')) {
        $label = Get-NormalizedLabel (Get-ElementLabel $checkBox)

        foreach ($alias in $aliases) {
            if ($alias -and $label -eq $alias) {
                return $checkBox
            }
        }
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
        $buttons = @(Get-UiaDescendantsByType $MainElement 'Button')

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

            if ($rect.Left -lt ($MainRect.Left + 2)) {
                continue
            }

            if ($rect.Right -gt $middleX) {
                continue
            }

            if ($rect.Top -lt ($MainRect.Top + 20)) {
                continue
            }

            if ($rect.Bottom -gt ($MainRect.Top + $MainRect.Height * 0.90)) {
                continue
            }

            $candidates += [pscustomobject]@{
                Element = $button
                Rect = $rect
                Label = Get-ElementLabel $button
                Point = [pscustomobject]@{
                    X = [int](($rect.Left + $rect.Right) / 2)
                    Y = [int](($rect.Top + $rect.Bottom) / 2)
                }
            }
        }

        return @($candidates | Sort-Object { $_.Rect.Top }, { $_.Rect.Left })
    } catch {
        return @()
    }
}

function Find-NavButton {
    param(
        [string]$NameContains,
        [int]$FallbackIndex
    )

    $main = $script:MainWindowElement
    $mainRect = $script:MainWindowRect

    if (-not $main -or -not $mainRect) {
        return $null
    }

    $candidates = @(Get-NavButtonCandidates $main $mainRect)
    $needle = Get-NormalizedLabel $NameContains

    foreach ($candidate in $candidates) {
        if ($needle -and (Get-NormalizedLabel $candidate.Label).Contains($needle)) {
            return $candidate
        }
    }

    if ($FallbackIndex -ge 0 -and $FallbackIndex -lt $candidates.Count) {
        return $candidates[$FallbackIndex]
    }

    return $null
}

function Get-AllUiaElements {
    param([int]$ProcessId)

    try {
        $condition = New-Object Windows.Automation.PropertyCondition(
            [Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)

        return @([Windows.Automation.AutomationElement]::RootElement.FindAll(
            [Windows.Automation.TreeScope]::Descendants, $condition))
    } catch {
        return @()
    }
}

function Get-AfterCaptureMenuItems {
    param([int]$ProcessId)

    $roots = @()

    if ($script:MainWindowElement) {
        $roots += $script:MainWindowElement
    }

    foreach ($window in @(Get-UiaWindows $ProcessId)) {
        $roots += $window
    }

    foreach ($nativeWindow in @(Get-NativeWindows $ProcessId)) {
        if ($nativeWindow.Visible -and $nativeWindow.ClassName -match '^Avalonia-') {
            try {
                $roots += [Windows.Automation.AutomationElement]::FromHandle($nativeWindow.Handle)
            } catch {
            }
        }
    }

    $items = @()

    foreach ($root in $roots) {
        try {
            $items += @(Get-UiaDescendantsByType $root 'MenuItem')
        } catch {
        }
    }

    if ($items.Count -eq 0) {
        foreach ($element in @(Get-AllUiaElements $ProcessId)) {
            try {
                if ($element.Current.ControlType.ProgrammaticName -eq 'ControlType.MenuItem') {
                    $items += $element
                }
            } catch {
            }
        }
    }

    $unique = @{}
    $result = @()

    foreach ($item in $items) {
        $name = Get-UiaName $item
        $rect = Get-UiaRect $item
        $key = $name + '|' + $(if ($rect) { "$($rect.Left),$($rect.Top),$($rect.Width),$($rect.Height)" } else { '' })

        if (-not $unique.ContainsKey($key)) {
            $unique[$key] = $true
            $result += $item
        }
    }

    return $result
}

function Get-VisibleAfterCaptureMenuItems {
    param([int]$ProcessId)

    $items = @(Get-AfterCaptureMenuItems $ProcessId)
    $result = @()

    foreach ($item in $items) {
        try {
            if ($item.Current.IsOffscreen) {
                continue
            }
        } catch {
        }

        $itemRect = Get-UiaRect $item
        if (-not $itemRect -or $itemRect.Width -le 0 -or $itemRect.Height -le 0 -or
            $itemRect.Right -lt 0 -or $itemRect.Bottom -lt 0) {
            continue
        }

        $result += $item
    }

    return $result
}

function Open-AfterCaptureMenu {
    $button = Find-NavButton 'After capture' 1

    if (-not $button) {
        return $false
    }

    Focus-MainWindow
    Start-Sleep -Milliseconds 300

    # The main window uses a custom Avalonia ContextMenu. InvokePattern on the
    # navigation button does not open it on all builds, so prefer a real mouse
    # click on the button rectangle, exactly like simplified-ui-smoke.ps1.
    if ($button.Rect) {
        # Pace repeated nav-button clicks so they cannot become a double-click
        # that opens and immediately closes the custom menu.
        $now = Get-Date
        $elapsed = ($now - $script:LastNavButtonClick).TotalMilliseconds
        if ($elapsed -lt 700) {
            Start-Sleep -Milliseconds ([int](700 - $elapsed))
        }

        [void](Invoke-RealMouseClick $button.Rect)
        $script:LastNavButtonClick = Get-Date
    } else {
        [void](Invoke-UiaElement $button.Element)
    }

    $deadline = (Get-Date).AddSeconds(5)

    while ((Get-Date) -lt $deadline) {
        if (@(Get-VisibleAfterCaptureMenuItems $script:Process.Id).Count -gt 0) {
            return $true
        }

        Start-Sleep -Milliseconds 250
    }

    # Keep InvokePattern as a fallback for builds that do expose it.
    if ($button.Element) {
        [void](Invoke-UiaElement $button.Element)
        Start-Sleep -Milliseconds 700

        if (@(Get-VisibleAfterCaptureMenuItems $script:Process.Id).Count -gt 0) {
            return $true
        }
    }

    Close-ActiveMenu
    return $false
}

function Invoke-NeutralMenuDismissClick {
    param(
        $MainRect,
        [int]$OffsetX = 100
    )

    if (-not $MainRect -or $MainRect.Width -le 40 -or $MainRect.Height -le 40) {
        return $false
    }

    # The after-capture context menu opens below the left navigation and can be
    # tall enough to cover the bottom of the nav column. The title bar is never
    # covered by that menu. Guard the title-bar click against a double-click
    # (which would maximize/restore the window).
    $now = Get-Date
    $elapsed = ($now - $script:LastMenuDismissClick).TotalMilliseconds
    if ($elapsed -lt 700) {
        Start-Sleep -Milliseconds ([int](700 - $elapsed))
    }

    $x = $MainRect.Left + $OffsetX
    $y = $MainRect.Top + 12
    [void](Invoke-RealMouseClick $null $x $y)
    $script:LastMenuDismissClick = Get-Date
    Start-Sleep -Milliseconds 300
    return $true
}

function Close-ActiveMenu {
    # Do not send Escape twice: MainWindow closes on Escape when no menu is open.
    # Click a neutral title-bar point to dismiss the custom context menu, then
    # use at most one Escape only if the menu is still present.
    if (-not $script:Process) {
        return
    }

    $mainRect = $script:MainWindowRect

    if ($mainRect) {
        Focus-MainWindow
        Start-Sleep -Milliseconds 200
        [void](Invoke-NeutralMenuDismissClick $mainRect 100)
    }

    $items = @(Get-VisibleAfterCaptureMenuItems $script:Process.Id)

    if ($items.Count -gt 0) {
        # Send Escape only to a Stohs window that is not the main window (the
        # menu popup). Never send Escape to the main window when the menu is
        # already gone; MainWindow closes on Escape.
        $foreground = [AfterCaptureRegressionNative]::GetForegroundWindow()
        $foregroundProcessId = [uint32]0
        [void][AfterCaptureRegressionNative]::GetWindowThreadProcessId(
            $foreground, [ref]$foregroundProcessId)

        $mainHandle = [IntPtr]::Zero
        if ($script:MainWindowNative) {
            $mainHandle = $script:MainWindowNative.Handle
        }

        if ($foreground -ne [IntPtr]::Zero -and
            $mainHandle -ne [IntPtr]::Zero -and
            $foreground -ne $mainHandle -and
            $script:Process -and
            $foregroundProcessId -eq [uint32]$script:Process.Id) {
            [AfterCaptureRegressionNative]::keybd_event(
                [AfterCaptureRegressionNative]::VK_ESCAPE, 0, 0, [UIntPtr]::Zero)
            Start-Sleep -Milliseconds 80
            [AfterCaptureRegressionNative]::keybd_event(
                [AfterCaptureRegressionNative]::VK_ESCAPE, 0,
                [AfterCaptureRegressionNative]::KEYEVENTF_KEYUP, [UIntPtr]::Zero)
            Start-Sleep -Milliseconds 300
        } elseif ($mainRect) {
            # The menu is still present but the main window is foreground.
            # Dismiss it with a second neutral click instead of Escape.
            [void](Invoke-NeutralMenuDismissClick $mainRect 150)
        }
    }
}

function Get-AfterCaptureMenuState {
    if (-not (Open-AfterCaptureMenu)) {
        return $null
    }

    Start-Sleep -Milliseconds 200

    try {
        $items = @(Get-VisibleAfterCaptureMenuItems $script:Process.Id)
        $state = @{}

        foreach ($item in $items) {
            $label = Get-ElementLabel $item

            foreach ($task in @('CopyImageToClipboard', 'SaveImageToFile', 'AnnotateImage')) {
                # Exact normalized-label matching avoids the "Save image to
                # file as..." item overwriting "Save image to file", and keeps
                # the first visible exact match for each task.
                if (-not $state.ContainsKey($task) -and
                    (Test-AfterCaptureTaskLabel $label $task)) {
                    $toggle = Get-ToggleState $item
                    if ($toggle) {
                        $state[$task] = $toggle
                    }
                }
            }
        }

        if ($state.Count -gt 0) {
            $mainRect = $script:MainWindowRect
            if ($mainRect) {
                try {
                    [void](Save-ScreenCrop $mainRect (Join-Path $script:OutDir 'ui-after-capture-menu.png'))
                } catch {
                }
            }
        }

        return $state
    } finally {
        Close-ActiveMenu
    }
}

function Verify-DefaultAfterCaptureUi {
    param(
        [string]$CaseId,
        [hashtable]$Expected
    )

    if ($SkipUiChecks) {
        Add-Result $CaseId 'UI after-capture checkboxes' 'SKIP' 'UIA checkbox state' 'skipped' '-SkipUiChecks'
        return
    }

    $state = Get-AfterCaptureMenuState

    if ($null -eq $state -or $state.Count -eq 0) {
        Add-Result $CaseId 'UI after-capture checkboxes' 'WARN' `
            'CopyImageToClipboard/SaveImageToFile toggle state' 'UIA menu items not found' `
            'The custom Avalonia context menu did not expose toggle items; behavior and config checks still apply.'
        return
    }

    foreach ($task in $Expected.Keys) {
        $expectedState = [string]$Expected[$task]
        $actualState = $null

        if ($state.ContainsKey($task)) {
            $actualState = [string]$state[$task]
        }

        if ($null -eq $actualState) {
            Add-Result $CaseId "UI $task" 'WARN' $expectedState 'not exposed' `
                'The menu opened, but this item was not exposed through UI Automation.'
        } else {
            [void](Add-Check $CaseId "UI $task" ($actualState -eq $expectedState) $expectedState $actualState)
        }
    }
}

function Toggle-AfterCaptureMenuTask {
    param([string]$TaskName)

    if (-not (Open-AfterCaptureMenu)) {
        return $null
    }

    Start-Sleep -Milliseconds 400

    try {
        $items = @(Get-VisibleAfterCaptureMenuItems $script:Process.Id)
        $target = $null

        foreach ($item in $items) {
            if (Test-AfterCaptureTaskLabel (Get-ElementLabel $item) $TaskName) {
                $target = $item
                break
            }
        }

        if (-not $target) {
            return $null
        }

        $toggled = $false

        try {
            $pattern = $target.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
            $pattern.Invoke()
            $toggled = $true
        } catch {
        }

        if (-not $toggled) {
            try {
                $pattern = $target.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
                $pattern.Toggle()
                $toggled = $true
            } catch {
            }
        }

        if (-not $toggled) {
            $toggled = Invoke-UiaElement $target
        }

        Start-Sleep -Milliseconds 800
        return $toggled
    } finally {
        Close-ActiveMenu
    }
}

function Invoke-AfterCaptureMenuToggle {
    param(
        [string]$TaskName,
        [ValidateSet('TogglePattern', 'InvokeOrMouse')]
        [string]$Method
    )

    if (-not (Open-AfterCaptureMenu)) {
        return [pscustomobject]@{
            Success = $false
            FoundItem = $false
            UsedMethod = $Method
            Reason = 'The After capture tasks menu did not open.'
        }
    }

    Start-Sleep -Milliseconds 400

    try {
        $items = @(Get-VisibleAfterCaptureMenuItems $script:Process.Id)
        $target = $null

        foreach ($item in $items) {
            if (Test-AfterCaptureTaskLabel (Get-ElementLabel $item) $TaskName) {
                $target = $item
                break
            }
        }

        if (-not $target) {
            return [pscustomobject]@{
                Success = $false
                FoundItem = $false
                UsedMethod = $Method
                Reason = "The menu item '$TaskName' was not found."
            }
        }

        if ($Method -eq 'TogglePattern') {
            try {
                $pattern = $target.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
                $pattern.Toggle()
                Start-Sleep -Milliseconds 800
                return [pscustomobject]@{
                    Success = $true
                    FoundItem = $true
                    UsedMethod = 'TogglePattern'
                    Reason = ''
                }
            } catch {
                return [pscustomobject]@{
                    Success = $false
                    FoundItem = $true
                    UsedMethod = 'TogglePattern'
                    Reason = $_.Exception.Message
                }
            }
        }

        $invokePattern = $null
        try {
            $invokePattern = $target.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
        } catch {
        }

        if ($invokePattern) {
            try {
                $invokePattern.Invoke()
                Start-Sleep -Milliseconds 800
                return [pscustomobject]@{
                    Success = $true
                    FoundItem = $true
                    UsedMethod = 'InvokePattern'
                    Reason = ''
                }
            } catch {
                return [pscustomobject]@{
                    Success = $false
                    FoundItem = $true
                    UsedMethod = 'InvokePattern'
                    Reason = $_.Exception.Message
                }
            }
        }

        $rect = Get-UiaRect $target
        if (-not $rect) {
            return [pscustomobject]@{
                Success = $false
                FoundItem = $true
                UsedMethod = 'Mouse'
                Reason = 'The menu item has no bounding rectangle for a mouse click.'
            }
        }

        $x = [int](($rect.Left + $rect.Right) / 2)
        $y = [int](($rect.Top + $rect.Bottom) / 2)
        [AfterCaptureRegressionNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 150
        [AfterCaptureRegressionNative]::mouse_event(
            [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 70
        [AfterCaptureRegressionNative]::mouse_event(
            [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 800

        return [pscustomobject]@{
            Success = $true
            FoundItem = $true
            UsedMethod = 'Mouse'
            Reason = ''
        }
    } finally {
        Close-ActiveMenu
    }
}

function Wait-TaskSettingsWindow {
    param([int]$Timeout = 20)

    $deadline = (Get-Date).AddSeconds($Timeout)

    while ((Get-Date) -lt $deadline) {
        foreach ($window in @(Get-UiaWindows $script:Process.Id)) {
            $name = Get-UiaName $window
            $className = Get-UiaClassName $window
            $rect = Get-UiaRect $window

            if ($rect -and $rect.Width -ge 600 -and $rect.Height -ge 400 -and
                ($name -match '(?i)task settings' -or $className -match 'TaskSettings')) {
                return $window
            }
        }

        Start-Sleep -Milliseconds 250
    }

    return $null
}

function Close-WindowElement {
    param($Element)

    if (-not $Element) {
        return $false
    }

    if (Close-UiaWindow $Element) {
        Start-Sleep -Milliseconds 700
        return $true
    }

    try {
        $handle = [IntPtr]$Element.Current.NativeWindowHandle
        if ($handle -ne [IntPtr]::Zero) {
            [void][AfterCaptureRegressionNative]::PostMessage(
                $handle, [AfterCaptureRegressionNative]::WM_CLOSE,
                [UIntPtr]::Zero, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 700
            return $true
        }
    } catch {
    }

    return $false
}

function Verify-EditorAutoCopyUi {
    param(
        [string]$CaseId,
        [string]$Expected
    )

    if ($SkipUiChecks) {
        Add-Result $CaseId 'UI ImageEditorOptions.AutoCopyImageToClipboard' 'SKIP' $Expected 'skipped' '-SkipUiChecks'
        return
    }

    $button = Find-NavButton 'Task settings' 6
    if (-not $button) {
        Add-Result $CaseId 'UI ImageEditorOptions.AutoCopyImageToClipboard' 'WARN' $Expected `
            'Task settings nav button not found' 'The main navigation is custom Avalonia UI.'
        return
    }

    Close-ActiveMenu
    Start-Sleep -Milliseconds 200
    Focus-MainWindow
    Start-Sleep -Milliseconds 300

    # The main navigation is a custom Avalonia control. Prefer a real mouse
    # click; InvokePattern on the nav button is not reliable on all builds.
    if ($button.Rect) {
        [void](Invoke-RealMouseClick $button.Rect)
    } else {
        [void](Invoke-UiaElement $button.Element)
    }

    $window = Wait-TaskSettingsWindow 10

    if (-not $window) {
        [void](Invoke-UiaElement $button.Element)
        $window = Wait-TaskSettingsWindow 15
    }

    if (-not $window) {
        Add-Result $CaseId 'UI ImageEditorOptions.AutoCopyImageToClipboard' 'WARN' $Expected `
            'Task settings window not found' 'The window may not have opened or UIA did not expose it.'
        return
    }

    try {
        $tools = Find-UiaByNameContains $window 'Tools' 'TreeItem'
        if (-not $tools) {
            $tools = Find-UiaByNameContains $window 'Tools'
        }

        if ($tools) {
            [void](Invoke-UiaElement $tools)
            Start-Sleep -Milliseconds 400
        }

        $imageEditor = Find-UiaByNameContains $window 'Image editor' 'TreeItem'
        if (-not $imageEditor) {
            $imageEditor = Find-UiaByNameContains $window 'Image editor'
        }

        if ($imageEditor) {
            [void](Invoke-UiaElement $imageEditor)
            Start-Sleep -Milliseconds 600
        }

        $checkBox = Find-CheckBoxByLabel $window 'Auto copy image to clipboard'
        if (-not $checkBox) {
            $checkBox = Find-UiaByNameContains $window 'Auto copy image to clipboard' 'CheckBox'
        }

        if (-not $checkBox) {
            $checkBox = Find-UiaByNameContains $window 'Auto copy image to clipboard'
        }

        if (-not $checkBox) {
            Add-Result $CaseId 'UI ImageEditorOptions.AutoCopyImageToClipboard' 'WARN' $Expected `
                'checkbox not found' 'The settings navigation or checkbox was not exposed through UIA.'
            return
        }

        $actual = Get-ToggleState $checkBox
        if ($null -eq $actual) {
            Add-Result $CaseId 'UI ImageEditorOptions.AutoCopyImageToClipboard' 'WARN' $Expected `
                'toggle state not exposed' 'The checkbox exists but TogglePattern is unavailable.'
        } else {
            [void](Add-Check $CaseId 'UI ImageEditorOptions.AutoCopyImageToClipboard' `
                ($actual -eq $Expected) $Expected $actual)
        }
    } finally {
        [void](Close-WindowElement $window)
        Start-Sleep -Milliseconds 500
        Focus-MainWindow
    }
}

# ---------------------------------------------------------------------------
# Region capture helpers
# ---------------------------------------------------------------------------

function Get-RegionCaptureWindows {
    param([int]$ProcessId)

    $mainHandle = [IntPtr]::Zero
    if ($script:MainWindowNative) {
        $mainHandle = $script:MainWindowNative.Handle
    }

    $screens = @([System.Windows.Forms.Screen]::AllScreens)
    $uiaClasses = @{}

    foreach ($window in @(Get-UiaWindows $ProcessId)) {
        try {
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            if ($handle -ne [IntPtr]::Zero) {
                $uiaClasses[$handle.ToInt64()] = Get-UiaClassName $window
            }
        } catch {
        }
    }

    $result = @()

    foreach ($window in @(Get-NativeWindows $ProcessId)) {
        if (-not $window.Visible) {
            continue
        }

        if ($mainHandle -ne [IntPtr]::Zero -and $window.Handle -eq $mainHandle) {
            continue
        }

        if ($window.Title -match '^Stohs' -or $window.Title -match '^Stohs\s*-\s') {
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

        if ($window.Title -match '(?i)welcome|start screen|hotkey|warning') {
            continue
        }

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

        if (-not $coversScreen -and $window.Title -match '(?i)region capture|capture region') {
            $coversScreen = $true
        }

        if ($coversScreen) {
            $result += $window
        }
    }

    return $result
}

function Wait-RegionWindow {
    param(
        [int]$ProcessId,
        $TargetRect,
        [int]$Timeout = 20
    )

    $deadline = (Get-Date).AddSeconds($Timeout)
    $centerX = [int](($TargetRect.Left + $TargetRect.Right) / 2)
    $centerY = [int](($TargetRect.Top + $TargetRect.Bottom) / 2)

    while ((Get-Date) -lt $deadline) {
        $windows = @(Get-RegionCaptureWindows $ProcessId)

        if ($windows.Count -gt 0) {
            $match = $windows | Where-Object {
                $_.Left -le $centerX -and $_.Right -ge $centerX -and
                $_.Top -le $centerY -and $_.Bottom -ge $centerY
            } | Select-Object -First 1

            if (-not $match) {
                $match = $windows |
                    Sort-Object { $_.Width * $_.Height } -Descending |
                    Select-Object -First 1
            }

            return $match
        }

        Start-Sleep -Milliseconds 250
    }

    return $null
}

function Wait-RegionClosed {
    param(
        [int]$ProcessId,
        [int]$Timeout = 10
    )

    $deadline = (Get-Date).AddSeconds($Timeout)

    while ((Get-Date) -lt $deadline) {
        if (@(Get-RegionCaptureWindows $ProcessId).Count -eq 0) {
            return $true
        }

        Start-Sleep -Milliseconds 250
    }

    return $false
}

function Invoke-LeftDrag {
    param(
        [int]$StartX,
        [int]$StartY,
        [int]$EndX,
        [int]$EndY
    )

    [AfterCaptureRegressionNative]::SetCursorPos($StartX, $StartY) | Out-Null
    Start-Sleep -Milliseconds 250

    [AfterCaptureRegressionNative]::mouse_event(
        [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150

    $steps = 12
    for ($i = 1; $i -le $steps; $i++) {
        $x = [int][Math]::Round($StartX + (($EndX - $StartX) * $i / $steps))
        $y = [int][Math]::Round($StartY + (($EndY - $StartY) * $i / $steps))
        [AfterCaptureRegressionNative]::SetCursorPos($x, $y) | Out-Null
        Start-Sleep -Milliseconds 35
    }

    Start-Sleep -Milliseconds 250

    [AfterCaptureRegressionNative]::mouse_event(
        [AfterCaptureRegressionNative]::MOUSEEVENTF_LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
}

function Invoke-Forwarder {
    param([string[]]$Arguments)

    $forwarder = Start-Process -FilePath $script:Exe -ArgumentList $Arguments `
        -WorkingDirectory $script:ExeDir -PassThru

    if (-not $forwarder) {
        throw 'Could not start the Stohs CLI forwarder.'
    }

    if (-not $forwarder.WaitForExit(15000)) {
        Stop-Process -Id $forwarder.Id -Force -ErrorAction SilentlyContinue
        throw "The Stohs CLI forwarder (PID $($forwarder.Id)) did not exit within 15 seconds."
    }

    Start-Sleep -Milliseconds 500

    $processes = @(Get-StohsProcesses)
    if ($processes.Count -ne 1) {
        throw "Expected one Stohs process after the CLI forwarder, found $($processes.Count). Single-instance forwarding may have failed."
    }

    return $forwarder.ExitCode
}

# ---------------------------------------------------------------------------
# Editor helpers
# ---------------------------------------------------------------------------

function Wait-EditorWindow {
    param([int]$Timeout = 20)

    $deadline = (Get-Date).AddSeconds($Timeout)

    while ((Get-Date) -lt $deadline) {
        foreach ($window in @(Get-UiaWindows $script:Process.Id)) {
            $name = Get-UiaName $window
            $className = Get-UiaClassName $window
            $rect = Get-UiaRect $window

            if ($rect -and $rect.Width -ge 500 -and $rect.Height -ge 400 -and
                ($name -match '(?i)image editor' -or $className -match 'EditorWindow')) {
                $handle = [IntPtr]::Zero
                try {
                    $handle = [IntPtr]$window.Current.NativeWindowHandle
                } catch {
                }

                $native = $null
                if ($handle -ne [IntPtr]::Zero) {
                    $native = Get-NativeWindowByHandle $script:Process.Id $handle
                }

                return [pscustomobject]@{
                    Element = $window
                    Native = $native
                    Name = $name
                    ClassName = $className
                    Rect = $rect
                }
            }
        }

        Start-Sleep -Milliseconds 250
    }

    return $null
}

function Wait-AfterCaptureWindow {
    param([int]$Timeout = 20)

    $deadline = (Get-Date).AddSeconds($Timeout)

    while ((Get-Date) -lt $deadline) {
        foreach ($window in @(Get-UiaWindows $script:Process.Id)) {
            $name = Get-UiaName $window
            $className = Get-UiaClassName $window
            $rect = Get-UiaRect $window

            if ($rect -and $rect.Width -ge 600 -and $rect.Height -ge 500 -and
                ($name -match '(?i)after capture' -or $className -match 'AfterCaptureWindow')) {
                $handle = [IntPtr]::Zero
                try {
                    $handle = [IntPtr]$window.Current.NativeWindowHandle
                } catch {
                }

                $native = $null
                if ($handle -ne [IntPtr]::Zero) {
                    $native = Get-NativeWindowByHandle $script:Process.Id $handle
                }

                return [pscustomobject]@{
                    Element = $window
                    Native = $native
                    Name = $name
                    ClassName = $className
                    Rect = $rect
                }
            }
        }

        Start-Sleep -Milliseconds 250
    }

    return $null
}

function Set-UiaCheckBoxState {
    param(
        $Element,
        [bool]$Checked,
        [string]$Method = 'TogglePattern'
    )

    $current = Get-ToggleState $Element
    $expected = if ($Checked) { 'On' } else { 'Off' }

    if ($current -eq $expected) {
        return [pscustomobject]@{ Success = $true; Method = 'already'; State = $current }
    }

    if ($Method -eq 'TogglePattern') {
        try {
            $pattern = $Element.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
            $pattern.Toggle()
            return [pscustomobject]@{ Success = $true; Method = 'TogglePattern'; State = (Get-ToggleState $Element) }
        } catch {
            return [pscustomobject]@{ Success = $false; Method = 'TogglePattern'; State = $current }
        }
    }

    try {
        $pattern = $Element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
        $pattern.Invoke()
        return [pscustomobject]@{ Success = $true; Method = 'InvokePattern'; State = (Get-ToggleState $Element) }
    } catch {
    }

    [void](Invoke-UiaElement $Element)
    return [pscustomobject]@{ Success = $true; Method = 'Mouse'; State = (Get-ToggleState $Element) }
}

function Continue-AfterCaptureWindow {
    param($Window)

    if (-not $Window) {
        return $false
    }

    $continueButton = Find-UiaByNameContains $Window.Element 'Continue' 'Button'
    if (-not $continueButton) {
        $continueButton = Find-UiaByNameContains $Window.Element 'Continue'
    }

    $invoked = $false

    if ($continueButton) {
        $invoked = Invoke-UiaElement $continueButton
    }

    if (-not $invoked -and $Window.Native) {
        Send-KeyToWindow $Window.Native ([AfterCaptureRegressionNative]::VK_RETURN)
        $invoked = $true
    }

    if (-not $invoked) {
        return $false
    }

    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        try {
            $handle = [IntPtr]$Window.Element.Current.NativeWindowHandle
            if ($handle -ne [IntPtr]::Zero) {
                $native = Get-NativeWindowByHandle $script:Process.Id $handle
                if (-not $native -or -not $native.Visible) {
                    Start-Sleep -Milliseconds 500
                    return $true
                }
            } else {
                $found = $false
                foreach ($uiaWindow in @(Get-UiaWindows $script:Process.Id)) {
                    if ((Get-UiaName $uiaWindow) -match '(?i)after capture') {
                        $found = $true
                        break
                    }
                }
                if (-not $found) {
                    Start-Sleep -Milliseconds 500
                    return $true
                }
            }
        } catch {
            Start-Sleep -Milliseconds 500
            return $true
        }

        Start-Sleep -Milliseconds 250
    }

    return $false
}

function Close-EditorWindow {
    param($Editor)

    if (-not $Editor) {
        return $true
    }

    $continueButton = $null
    try {
        foreach ($button in @(Get-UiaDescendantsByType $Editor.Element 'Button')) {
            $name = Get-UiaName $button
            if ($name -like '*Continue*') {
                $continueButton = $button
                break
            }
        }
    } catch {
    }

    $invoked = $false

    if ($continueButton) {
        $invoked = Invoke-UiaElement $continueButton
    }

    if (-not $invoked -and $Editor.Native) {
        Send-KeyToWindow $Editor.Native ([AfterCaptureRegressionNative]::VK_RETURN)
        $invoked = $true
    }

    if (-not $invoked -and $script:MainWindowNative) {
        Send-KeyToWindow $script:MainWindowNative ([AfterCaptureRegressionNative]::VK_RETURN)
        $invoked = $true
    }

    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        $stillOpen = $false

        try {
            $handle = [IntPtr]$Editor.Element.Current.NativeWindowHandle
            if ($handle -ne [IntPtr]::Zero) {
                $native = Get-NativeWindowByHandle $script:Process.Id $handle
                if ($native -and $native.Visible) {
                    $stillOpen = $true
                }
            } else {
                foreach ($window in @(Get-UiaWindows $script:Process.Id)) {
                    if ((Get-UiaName $window) -match '(?i)image editor') {
                        $stillOpen = $true
                        break
                    }
                }
            }
        } catch {
            $stillOpen = $false
        }

        if (-not $stillOpen) {
            Start-Sleep -Milliseconds 500
            return $true
        }

        Start-Sleep -Milliseconds 250
    }

    if ($Editor.Native) {
        Send-KeyToWindow $Editor.Native ([AfterCaptureRegressionNative]::VK_ESCAPE)
        Start-Sleep -Milliseconds 800
    }

    if ($Editor.Native) {
        [void][AfterCaptureRegressionNative]::PostMessage(
            $Editor.Native.Handle, [AfterCaptureRegressionNative]::WM_CLOSE,
            [UIntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 800
    }

    return $false
}

# ---------------------------------------------------------------------------
# Scenario runner
# ---------------------------------------------------------------------------

function Run-CaptureScenario {
    param(
        [string]$CaseId,
        [string]$CaseName,
        [bool]$ExpectPng,
        [bool]$ExpectClipboardNew,
        [string]$EditorMode = 'none',
        [string]$AfterCaptureWindowMode = 'none',
        [string]$Trigger = 'rectangle',
        [string]$WorkflowToken = '',
        [int]$Timeout = 20
    )

    $evidence = [ordered]@{
        Case = $CaseId
        Name = $CaseName
        ExpectPng = $ExpectPng
        ExpectClipboardNew = $ExpectClipboardNew
        EditorMode = $EditorMode
        AfterCaptureWindowMode = $AfterCaptureWindowMode
        Trigger = $Trigger
        WorkflowToken = $WorkflowToken
        Started = (Get-Date).ToString('o')
        Sentinel = $null
        Target = $null
        Reference = $null
        Png = $null
        ClipboardDuringEditor = $null
        ClipboardAfterEditor = $null
        ClipboardFinal = $null
        UnexpectedPngs = @()
        Result = 'FAIL'
    }

    try {
        Assert-MainWindowForeground

        $target = Get-CaptureTargetRect
        $script:CaptureRect = $target
        $evidence.Target = $target

        # Park the cursor on the title bar so a thumbnail hover effect cannot
        # change the target pixels between the reference crop and the capture.
        [AfterCaptureRegressionNative]::SetCursorPos(
            ($script:MainWindowRect.Left + 20), ($script:MainWindowRect.Top + 10)) | Out-Null
        Start-Sleep -Milliseconds 300

        # The capture selection uses inclusive screen coordinates, so a drag to
        # Right/Bottom normally produces a (Width+1)x(Height+1) image. Crop the
        # reference one pixel larger as well; if the build produces exactly
        # Width x Height instead, the hash comparison below is a WARN when the
        # dimensions differ by one pixel.
        $referenceRect = [pscustomobject]@{
            Left = $target.Left
            Top = $target.Top
            Right = $target.Right + 1
            Bottom = $target.Bottom + 1
            Width = $target.Width + 1
            Height = $target.Height + 1
        }

        $workingArea = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        if ($referenceRect.Right -gt $workingArea.Right) {
            $referenceRect.Right = $workingArea.Right
            $referenceRect.Width = $referenceRect.Right - $referenceRect.Left
        }
        if ($referenceRect.Bottom -gt $workingArea.Bottom) {
            $referenceRect.Bottom = $workingArea.Bottom
            $referenceRect.Height = $referenceRect.Bottom - $referenceRect.Top
        }

        $referenceBitmap = Get-ScreenCrop $referenceRect
        try {
            $referenceInfo = Get-ImageInfo $referenceBitmap
            $referencePath = Join-Path $script:OutDir ("{0}-reference.png" -f $CaseId)
            Save-BitmapPng $referenceBitmap $referencePath
        } finally {
            $referenceBitmap.Dispose()
        }

        # Also keep a crop at the exact requested drag size. Depending on the
        # build, the capture is either Width x Height or (Width+1)x(Height+1);
        # choose the matching reference before comparing pixels.
        $referenceBaseBitmap = Get-ScreenCrop $target
        try {
            $referenceBaseInfo = Get-ImageInfo $referenceBaseBitmap
            $referenceBasePath = Join-Path $script:OutDir ("{0}-reference-base.png" -f $CaseId)
            Save-BitmapPng $referenceBaseBitmap $referenceBasePath
        } finally {
            $referenceBaseBitmap.Dispose()
        }

        $evidence.Reference = [pscustomobject]@{
            Path = $referencePath
            Width = $referenceInfo.Width
            Height = $referenceInfo.Height
            Hash = $referenceInfo.Hash
        }

        $sentinel = Set-ClipboardSentinel
        $script:Sentinel = $sentinel
        $evidence.Sentinel = $sentinel

        Add-Result $CaseId 'sentinel clipboard' 'PASS' `
            "dims=$($sentinel.Width)x$($sentinel.Height) hash=$($sentinel.Hash)" `
            "seq=$($sentinel.Seq)" 'Clipboard set to a known 64x48 sentinel image.'

        $testBefore = Get-PngSnapshot $script:TestScreenshotsFolder
        $rootBefore = Get-PngSnapshot $script:ScreenshotsRoot

        $arguments = @('-portable', '-NoHotkeys')
        if ($Trigger -eq 'workflow') {
            $arguments += @('-workflow', $WorkflowToken)
        } else {
            $arguments += '-RectangleRegion'
        }

        $exitCode = Invoke-Forwarder $arguments
        if ($exitCode -ne 0) {
            Add-Result $CaseId 'CLI forwarder' 'WARN' 'exit code 0' "exit code $exitCode" `
                'The single-instance forwarder returned a non-zero exit code.'
        }

        $region = Wait-RegionWindow $script:Process.Id $target 20
        if (-not $region) {
            Add-Result $CaseId 'region capture window' 'FAIL' 'overlay appears' 'not found' `
                'The region capture overlay did not appear within 20 seconds.'
            return
        }

        Start-Sleep -Milliseconds 500
        Invoke-LeftDrag $target.Left $target.Top $target.Right $target.Bottom

        if (-not (Wait-RegionClosed $script:Process.Id 10)) {
            $regionAgain = @(Get-RegionCaptureWindows $script:Process.Id) | Select-Object -First 1
            if ($regionAgain) {
                Send-KeyToWindow $regionAgain ([AfterCaptureRegressionNative]::VK_RETURN)
                Start-Sleep -Milliseconds 600
            }

            if (-not (Wait-RegionClosed $script:Process.Id 5)) {
                Add-Result $CaseId 'region capture completion' 'FAIL' 'overlay closes' 'still open' `
                    'The drag did not complete the capture and Enter did not close the overlay.'
                return
            }
        }

        $png = $null

        if ($AfterCaptureWindowMode -eq 'uncheck-copy') {
            $afterWindow = Wait-AfterCaptureWindow 20
            if (-not $afterWindow) {
                Add-Result $CaseId 'after capture window' 'FAIL' 'window opens' 'not found' `
                    'ShowAfterCaptureWindow was enabled, but the window did not appear.'
                return
            }

            try {
                [void](Save-ScreenCrop $afterWindow.Rect (Join-Path $script:OutDir ("{0}-after-capture-window.png" -f $CaseId)))
            } catch {
            }

            # Exact normalized-label matching: "Save image to file as..." must
            # not be mistaken for "Save image to file".
            $copyBox = Find-CheckBoxByLabel $afterWindow.Element 'CopyImageToClipboard'
            $saveBox = Find-CheckBoxByLabel $afterWindow.Element 'SaveImageToFile'

            if (-not $copyBox) {
                Add-Result $CaseId 'after capture window Copy checkbox' 'FAIL' 'CopyImageToClipboard checkbox' 'not found' `
                    'The after-capture window did not expose the Copy checkbox through UI Automation.'
                return
            }

            $copyBefore = Get-ToggleState $copyBox
            [void](Add-Check $CaseId 'after capture window Copy initially checked' ($copyBefore -eq 'On') 'On' $copyBefore)

            $toggleResult = Set-UiaCheckBoxState $copyBox $false 'TogglePattern'
            if (-not $toggleResult.Success) {
                $toggleResult = Set-UiaCheckBoxState $copyBox $false 'InvokeOrMouse'
            }
            Start-Sleep -Milliseconds 300
            $copyAfter = Get-ToggleState $copyBox
            [void](Add-Check $CaseId 'after capture window Copy unchecked' `
                ($toggleResult.Success -and $copyAfter -eq 'Off') 'Off' $copyAfter `
                "method=$($toggleResult.Method)")

            if ($saveBox) {
                $saveState = Get-ToggleState $saveBox
                [void](Add-Check $CaseId 'after capture window Save remains checked' ($saveState -eq 'On') 'On' $saveState)
            }

            $continued = Continue-AfterCaptureWindow $afterWindow
            [void](Add-Check $CaseId 'after capture window Continue closes window' $continued 'window closes' `
                $(if ($continued) { 'closed' } else { 'still open' }))
        }

        if ($EditorMode -ne 'none') {
            $editor = Wait-EditorWindow 25
            if (-not $editor) {
                Add-Result $CaseId 'image editor' 'FAIL' 'editor window opens' 'not found' `
                    'AnnotateImage was requested, but the image editor did not open.'
                return
            }

            try {
                [void](Save-ScreenCrop $editor.Rect (Join-Path $script:OutDir ("{0}-editor.png" -f $CaseId)))
            } catch {
            }

            if ($EditorMode -eq 'editor-auto-copy') {
                $during = Wait-NewClipboardImage $sentinel $referenceInfo.Width $referenceInfo.Height 12 250

                $evidence.ClipboardDuringEditor = $during

                $duringOk = $during -and $during.Seq -ne $sentinel.Seq -and $during.HasImage -and
                    ([Math]::Abs($during.Width - $referenceInfo.Width) -le 2) -and
                    ([Math]::Abs($during.Height - $referenceInfo.Height) -le 2) -and
                    ($during.Hash -ne $sentinel.Hash)
                [void](Add-Check $CaseId 'editor auto-copy while open' $duringOk `
                    "new clipboard image (seq != $($sentinel.Seq))" (Format-ClipboardState $during) `
                    'AutoCopyImageToClipboard was explicitly enabled for the editor.')

                if ($duringOk) {
                    $dimsOk = ([Math]::Abs($during.Width - $referenceInfo.Width) -le 2) -and
                        ([Math]::Abs($during.Height - $referenceInfo.Height) -le 2)
                    [void](Add-Check $CaseId 'editor auto-copy dimensions' $dimsOk `
                        "$($referenceInfo.Width)x$($referenceInfo.Height)" "$($during.Width)x$($during.Height)")

                    $changedFromSentinel = $during.Hash -ne $sentinel.Hash
                    [void](Add-Check $CaseId 'editor auto-copy differs from sentinel' $changedFromSentinel `
                        "hash != $($sentinel.Hash)" $during.Hash)

                    if ($during.Hash -ne $referenceInfo.Hash) {
                        Add-Result $CaseId 'editor auto-copy matches reference pixels' 'WARN' `
                            $referenceInfo.Hash $during.Hash `
                            'The editor may re-encode or composite the image; dimensions and sentinel-difference checks still apply.'
                    } else {
                        Add-Result $CaseId 'editor auto-copy matches reference pixels' 'PASS' `
                            $referenceInfo.Hash $during.Hash
                    }
                }
            } else {
                $during = Test-ClipboardSentinel $sentinel 4 1000
                $evidence.ClipboardDuringEditor = $during.State

                [void](Add-Check $CaseId 'editor does not copy while open' $during.Ok `
                    "seq=$($sentinel.Seq) dims=$($sentinel.Width)x$($sentinel.Height) hash=$($sentinel.Hash)" `
                    (Format-ClipboardState $during.State) `
                    "Expected no task-mode auto-copy while after-capture Copy is OFF; failure sample $($during.Sample).")
            }

            $closed = Close-EditorWindow $editor
            if (-not $closed) {
                Add-Result $CaseId 'close image editor' 'FAIL' 'editor closes after Continue/Enter' 'still open' `
                    'The editor did not close; later checks may be invalid.'
            } else {
                Add-Result $CaseId 'close image editor' 'PASS' 'editor closes after Continue/Enter' 'closed'
            }

            Start-Sleep -Milliseconds 1000

            $afterEditor = Get-ClipboardState
            $evidence.ClipboardAfterEditor = $afterEditor

            if ($EditorMode -eq 'editor-auto-copy') {
                $afterOk = $afterEditor.Seq -ne $sentinel.Seq -and $afterEditor.HasImage -and
                    $afterEditor.Hash -ne $sentinel.Hash
                [void](Add-Check $CaseId 'editor auto-copy remains after close' $afterOk `
                    "new image != $($sentinel.Hash)" (Format-ClipboardState $afterEditor))
            } else {
                $afterCheck = Test-ClipboardSentinel $sentinel 3 800
                [void](Add-Check $CaseId 'editor did not copy after close' $afterCheck.Ok `
                    "seq=$($sentinel.Seq) dims=$($sentinel.Width)x$($sentinel.Height) hash=$($sentinel.Hash)" `
                    (Format-ClipboardState $afterCheck.State) `
                    "Failure sample $($afterCheck.Sample).")
            }

            Start-Sleep -Milliseconds 1000
            $newPngs = @(Get-NewPngs $script:TestScreenshotsFolder $testBefore)
            [void](Add-Check $CaseId 'no PNG saved for editor-only case' ($newPngs.Count -eq 0) `
                'no new PNG' (($newPngs | ForEach-Object { $_.FullName }) -join '; '))
        } else {
            if ($ExpectPng) {
                try {
                    $png = Wait-NewPng $script:TestScreenshotsFolder $testBefore $Timeout
                } catch {
                    Add-Result $CaseId 'saved PNG' 'FAIL' 'new PNG appears' 'not found' $_.Exception.Message
                    return
                }

                $evidence.Png = $png
                $pngArtifact = Join-Path $script:OutDir ("{0}-capture.png" -f $CaseId)
                Copy-Item -LiteralPath $png.Path -Destination $pngArtifact -Force
                [void](Add-Artifact $pngArtifact)
                $evidence.PngArtifact = $pngArtifact

                $dimsOk = ([Math]::Abs($png.Width - $target.Width) -le 2) -and
                    ([Math]::Abs($png.Height - $target.Height) -le 2)
                [void](Add-Check $CaseId 'saved PNG dimensions' $dimsOk `
                    "$($target.Width)x$($target.Height)" "$($png.Width)x$($png.Height)" `
                    "PNG: $($png.Path)")

                Add-Result $CaseId 'saved PNG' 'PASS' 'new PNG appears' $png.Path `
                    "dims=$($png.Width)x$($png.Height) hash=$($png.Hash)"
            } else {
                Start-Sleep -Milliseconds 3000
                $newPngs = @(Get-NewPngs $script:TestScreenshotsFolder $testBefore)
                [void](Add-Check $CaseId 'no PNG saved' ($newPngs.Count -eq 0) `
                    'no new PNG' (($newPngs | ForEach-Object { $_.FullName }) -join '; '))
            }

            if ($ExpectClipboardNew) {
                $final = Wait-NewClipboardImage $sentinel $target.Width $target.Height $Timeout 250

                $evidence.ClipboardFinal = $final

                $changed = $final -and $final.Seq -ne $sentinel.Seq -and $final.HasImage -and
                    ([Math]::Abs($final.Width - $target.Width) -le 2) -and
                    ([Math]::Abs($final.Height - $target.Height) -le 2) -and
                    ($final.Hash -ne $sentinel.Hash)
                [void](Add-Check $CaseId 'clipboard changed' $changed `
                    "new clipboard image (seq != $($sentinel.Seq))" (Format-ClipboardState $final))

                if ($changed) {
                    $dimsOk = ([Math]::Abs($final.Width - $target.Width) -le 2) -and
                        ([Math]::Abs($final.Height - $target.Height) -le 2)
                    [void](Add-Check $CaseId 'clipboard dimensions' $dimsOk `
                        "$($target.Width)x$($target.Height)" "$($final.Width)x$($final.Height)")

                    $notSentinel = $final.Hash -ne $sentinel.Hash
                    [void](Add-Check $CaseId 'clipboard differs from sentinel' $notSentinel `
                        "hash != $($sentinel.Hash)" $final.Hash)

                    if ($png) {
                        $hashOk = $final.Hash -eq $png.Hash
                        if ($hashOk -or -not $RelaxClipboardHash) {
                            [void](Add-Check $CaseId 'clipboard matches saved PNG hash' $hashOk `
                                $png.Hash $final.Hash "PNG: $($png.Path)")
                        } else {
                            Add-Result $CaseId 'clipboard matches saved PNG hash' 'WARN' `
                                $png.Hash $final.Hash `
                                '-RelaxClipboardHash was specified; dimensions and sentinel-difference checks still apply.'
                        }
                    } else {
                        $selectedReferenceInfo = $referenceInfo
                        $selectedReferencePath = $referencePath

                        if (($final.Width -eq $referenceBaseInfo.Width) -and
                            ($final.Height -eq $referenceBaseInfo.Height) -and
                            -not (($final.Width -eq $referenceInfo.Width) -and
                                  ($final.Height -eq $referenceInfo.Height))) {
                            $selectedReferenceInfo = $referenceBaseInfo
                            $selectedReferencePath = $referenceBasePath
                        }

                        $evidence.Reference = [pscustomobject]@{
                            Path = $selectedReferencePath
                            Width = $selectedReferenceInfo.Width
                            Height = $selectedReferenceInfo.Height
                            Hash = $selectedReferenceInfo.Hash
                        }

                        $referenceHashOk = $final.Hash -eq $selectedReferenceInfo.Hash
                        $referenceDimsEqual = ($final.Width -eq $selectedReferenceInfo.Width) -and
                            ($final.Height -eq $selectedReferenceInfo.Height)

                        if ($referenceHashOk) {
                            Add-Result $CaseId 'clipboard matches reference pixels' 'PASS' `
                                $selectedReferenceInfo.Hash $final.Hash `
                                'No saved PNG was requested; the clipboard image matches the matching pre-capture reference crop.'
                        } elseif ($referenceDimsEqual -and -not $RelaxClipboardHash) {
                            [void](Add-Check $CaseId 'clipboard matches reference pixels' $false `
                                $selectedReferenceInfo.Hash $final.Hash `
                                'No saved PNG was requested; dimensions match the reference, but the pixels differ.')
                        } else {
                            $reason = if (-not $referenceDimsEqual) {
                                "Reference dimensions are $($selectedReferenceInfo.Width)x$($selectedReferenceInfo.Height) but the clipboard is $($final.Width)x$($final.Height); an exact hash comparison is not meaningful."
                            } else {
                                '-RelaxClipboardHash was specified; dimensions and sentinel-difference checks still apply.'
                            }

                            Add-Result $CaseId 'clipboard matches reference pixels' 'WARN' `
                                $selectedReferenceInfo.Hash $final.Hash $reason
                        }
                    }
                }
            } else {
                $finalCheck = Test-ClipboardSentinel $sentinel 4 1200
                $evidence.ClipboardFinal = $finalCheck.State

                [void](Add-Check $CaseId 'clipboard remains sentinel' $finalCheck.Ok `
                    "seq=$($sentinel.Seq) dims=$($sentinel.Width)x$($sentinel.Height) hash=$($sentinel.Hash)" `
                    (Format-ClipboardState $finalCheck.State) `
                    "Failure sample $($finalCheck.Sample).")
            }
        }

        $rootNew = @(Get-NewPngs $script:ScreenshotsRoot $rootBefore | Where-Object {
            $_.FullName -notlike ($script:TestScreenshotsFolder + '*')
        })

        if ($rootNew.Count -gt 0) {
            $evidence.UnexpectedPngs = @($rootNew | ForEach-Object { $_.FullName })
            Add-Result $CaseId 'no unexpected PNG outside test folder' 'FAIL' 'no new PNG outside test folder' `
                (($rootNew | ForEach-Object { $_.FullName }) -join '; ') `
                'These files were not deleted because they may not be test artifacts.'
        } else {
            Add-Result $CaseId 'no unexpected PNG outside test folder' 'PASS' 'no new PNG outside test folder' 'none'
        }

        $finalClipboard = Get-ClipboardState
        if (-not $evidence.ClipboardFinal) {
            $evidence.ClipboardFinal = $finalClipboard
        }

        $clipboardArtifact = Save-ClipboardEvidence $CaseId 'clipboard-final'
        if ($clipboardArtifact) {
            $evidence.ClipboardArtifact = $clipboardArtifact
        }

        $caseFailures = @($script:Results | Where-Object {
            $_.Case -eq $CaseId -and $_.Status -eq 'FAIL'
        }).Count

        if ($caseFailures -gt 0) {
            $evidence.Result = "FAIL ($caseFailures checks)"
        } else {
            $evidence.Result = 'COMPLETED'
        }
    } catch {
        Add-Result $CaseId 'scenario' 'FAIL' 'scenario completes' 'exception' $_.Exception.Message
    } finally {
        Add-CaseEvidence $evidence
    }
}

function Run-ConfigScenario {
    param(
        [string]$Id,
        [string]$Name,
        [string]$AfterCaptureJob,
        [bool]$EditorAutoCopy,
        [string]$HotkeyMode = 'none',
        [string]$HotkeyAfterCaptureJob = '',
        [string]$HotkeyDescription = '',
        [string]$Trigger = 'rectangle',
        [string]$WorkflowToken = '',
        [bool]$ExpectPng,
        [bool]$ExpectClipboardNew,
        [string]$EditorMode = 'none',
        [string]$AfterCaptureWindowMode = 'none',
        [hashtable]$UiExpected = $null,
        [string]$EditorUiExpected = '',
        [int]$Timeout = 20
    )

    Add-Result $Id 'scenario' 'PASS' $Name '' 'Starting.'

    try {
        Write-TestConfigs $AfterCaptureJob $EditorAutoCopy $HotkeyMode $HotkeyAfterCaptureJob $HotkeyDescription
        Start-Stohs

        if ($UiExpected -and -not $SkipUiChecks) {
            Verify-DefaultAfterCaptureUi $Id $UiExpected
        }

        if ($EditorUiExpected -and -not $SkipUiChecks) {
            Verify-EditorAutoCopyUi $Id $EditorUiExpected
        }

        Run-CaptureScenario -CaseId $Id -CaseName $Name -ExpectPng $ExpectPng `
            -ExpectClipboardNew $ExpectClipboardNew -EditorMode $EditorMode `
            -AfterCaptureWindowMode $AfterCaptureWindowMode -Trigger $Trigger `
            -WorkflowToken $WorkflowToken -Timeout $Timeout
    } catch {
        Add-Result $Id 'scenario setup' 'FAIL' 'scenario setup completes' 'exception' $_.Exception.Message
    } finally {
        Stop-Stohs
    }
}

function Run-RestartScenario {
    param(
        [string]$Id,
        [string]$Name,
        [string]$ExpectedAfterCaptureJob,
        [bool]$ExpectPng,
        [bool]$ExpectClipboardNew,
        [hashtable]$UiExpected
    )

    Add-Result $Id 'scenario' 'PASS' $Name '' 'Starting without rewriting config.'

    try {
        $configJob = Get-ConfigAfterCaptureJob
        $expectedContainsCopy = Test-FlagString $ExpectedAfterCaptureJob 'CopyImageToClipboard'
        $actualContainsCopy = Test-FlagString $configJob 'CopyImageToClipboard'
        $expectedContainsSave = Test-FlagString $ExpectedAfterCaptureJob 'SaveImageToFile'
        $actualContainsSave = Test-FlagString $configJob 'SaveImageToFile'

        [void](Add-Check $Id 'persisted CopyImageToClipboard flag' ($expectedContainsCopy -eq $actualContainsCopy) `
            $expectedContainsCopy $actualContainsCopy "Config AfterCaptureJob: $configJob")
        [void](Add-Check $Id 'persisted SaveImageToFile flag' ($expectedContainsSave -eq $actualContainsSave) `
            $expectedContainsSave $actualContainsSave "Config AfterCaptureJob: $configJob")

        Start-Stohs

        if ($UiExpected -and -not $SkipUiChecks) {
            Verify-DefaultAfterCaptureUi $Id $UiExpected
        }

        Run-CaptureScenario -CaseId $Id -CaseName $Name -ExpectPng $ExpectPng `
            -ExpectClipboardNew $ExpectClipboardNew -EditorMode 'none' `
            -AfterCaptureWindowMode 'none' -Trigger 'rectangle' -Timeout 20
    } catch {
        Add-Result $Id 'restart scenario setup' 'FAIL' 'restart scenario completes' 'exception' $_.Exception.Message
    } finally {
        Stop-Stohs
    }
}

function Run-UiToggleMethodScenario {
    param(
        [string]$Id,
        [string]$Name,
        [ValidateSet('TogglePattern', 'InvokeOrMouse')]
        [string]$Method
    )

    Add-Result $Id 'scenario' 'PASS' $Name '' "method=$Method"

    try {
        Write-TestConfigs 'SaveImageToFile' $false
        Start-Stohs

        Verify-DefaultAfterCaptureUi $Id @{
            CopyImageToClipboard = 'Off'
            SaveImageToFile = 'On'
        }

        $toggle = Invoke-AfterCaptureMenuToggle 'CopyImageToClipboard' $Method

        if (-not $toggle.Success) {
            if (-not $toggle.FoundItem) {
                Add-Result $Id "UI toggle via $Method" 'WARN' 'toggle item found' 'not found' $toggle.Reason
                return $false
            }

            Add-Result $Id "UI toggle via $Method" 'FAIL' 'toggle succeeds' 'failed' $toggle.Reason
            return $false
        }

        Add-Result $Id "UI toggle via $Method" 'PASS' $Method $toggle.UsedMethod

        Verify-DefaultAfterCaptureUi $Id @{
            CopyImageToClipboard = 'On'
            SaveImageToFile = 'On'
        }

        $configCopyOn = Wait-ConfigFlag 'CopyImageToClipboard' $true 5
        [void](Add-Check $Id 'UI toggle persisted CopyImageToClipboard in config' $configCopyOn `
            'CopyImageToClipboard=true' "AfterCaptureJob=$(Get-ConfigAfterCaptureJob)")

        $configSaveOn = Wait-ConfigFlag 'SaveImageToFile' $true 5
        [void](Add-Check $Id 'UI toggle kept SaveImageToFile in config' $configSaveOn `
            'SaveImageToFile=true' "AfterCaptureJob=$(Get-ConfigAfterCaptureJob)")

        Run-CaptureScenario -CaseId $Id -CaseName "$Name - next capture" -ExpectPng $true `
            -ExpectClipboardNew $true -EditorMode 'none' `
            -AfterCaptureWindowMode 'none' -Trigger 'rectangle' -Timeout 20

        Stop-Stohs

        Start-Stohs

        Verify-DefaultAfterCaptureUi $Id @{
            CopyImageToClipboard = 'On'
            SaveImageToFile = 'On'
        }

        $configJob = Get-ConfigAfterCaptureJob
        [void](Add-Check $Id 'UI toggle persisted across restart' `
            (Test-FlagString $configJob 'CopyImageToClipboard') 'CopyImageToClipboard=true' `
            "AfterCaptureJob=$configJob")

        Run-CaptureScenario -CaseId $Id -CaseName "$Name - after restart" -ExpectPng $true `
            -ExpectClipboardNew $true -EditorMode 'none' `
            -AfterCaptureWindowMode 'none' -Trigger 'rectangle' -Timeout 20

        return $true
    } catch {
        Add-Result $Id 'UI toggle scenario setup' 'FAIL' 'UI toggle scenario completes' 'exception' $_.Exception.Message
        return $false
    } finally {
        Stop-Stohs
    }
}

# ---------------------------------------------------------------------------
# Summary / cleanup
# ---------------------------------------------------------------------------

function Remove-TestScreenshots {
    if (-not $script:TestScreenshotsFolder) {
        return
    }

    if (-not (Test-Path -LiteralPath $script:TestScreenshotsFolder)) {
        Add-Result 'cleanup' 'test screenshots folder' 'PASS' 'remove test-only folder' 'not present'
        return
    }

    $leaf = Split-Path -Leaf $script:TestScreenshotsFolder

    if ($leaf -notlike 'after-capture-copy-regression-*') {
        Add-Result 'cleanup' 'test screenshots folder' 'FAIL' 'test-only folder name' $leaf `
            'Refusing to delete a folder that does not match the test prefix.'
        return
    }

    try {
        $preserveDir = Join-Path $script:OutDir 'test-screenshots'
        New-Item -ItemType Directory -Force -Path $preserveDir | Out-Null

        foreach ($file in @(Get-ChildItem -LiteralPath $script:TestScreenshotsFolder -Filter '*.png' `
            -Recurse -File -ErrorAction SilentlyContinue)) {
            $safeName = $file.FullName.Substring($script:TestScreenshotsFolder.Length).TrimStart([char[]]@('\', '/'))
            $safeName = $safeName -replace '[\\/:*?"<>|]', '_'
            $destination = Join-Path $preserveDir $safeName
            Copy-Item -LiteralPath $file.FullName -Destination $destination -Force
            [void](Add-Artifact $destination)
        }

        Remove-Item -LiteralPath $script:TestScreenshotsFolder -Recurse -Force
        Add-Result 'cleanup' 'test screenshots folder' 'PASS' 'remove test-only folder' $script:TestScreenshotsFolder
    } catch {
        Add-Result 'cleanup' 'test screenshots folder' 'WARN' 'remove test-only folder' 'delete failed' `
            $_.Exception.Message
    }
}

function Write-Summary {
    $overall = Get-OverallStatus
    $failed = @($script:Results | Where-Object { $_.Status -eq 'FAIL' }).Count
    $warned = @($script:Results | Where-Object { $_.Status -eq 'WARN' }).Count
    $passed = @($script:Results | Where-Object { $_.Status -eq 'PASS' }).Count
    $skipped = @($script:Results | Where-Object { $_.Status -eq 'SKIP' }).Count

    $summaryPath = Join-Path $script:OutDir 'summary.txt'
    $jsonPath = Join-Path $script:OutDir 'summary.json'
    $clipboardPath = Join-Path $script:OutDir 'clipboard-evidence.txt'

    $lines = New-Object System.Collections.ArrayList
    [void]$lines.Add('Stohs after-capture copy regression')
    [void]$lines.Add('====================================')
    [void]$lines.Add("Started: $($script:ScriptStart.ToString('o'))")
    [void]$lines.Add("Finished: $((Get-Date).ToString('o'))")
    [void]$lines.Add("Exe: $($script:Exe)")
    [void]$lines.Add("Data folder: $($script:DataDir)")
    [void]$lines.Add("Screenshots root: $($script:ScreenshotsRoot)")
    [void]$lines.Add("Test screenshots folder: $($script:TestScreenshotsFolder)")
    [void]$lines.Add("UI language forced for test: $($script:UiLanguage)")
    [void]$lines.Add("Capture rect: $(if ($script:CaptureRect) { "$($script:CaptureRect.Width)x$($script:CaptureRect.Height) at $($script:CaptureRect.Left),$($script:CaptureRect.Top)" } else { 'n/a' })")
    [void]$lines.Add("Config backup: $($script:TempBackupDir)")
    [void]$lines.Add("Overall: $overall")
    [void]$lines.Add("Counts: PASS=$passed FAIL=$failed WARN=$warned SKIP=$skipped")
    [void]$lines.Add('')
    [void]$lines.Add('Results')
    [void]$lines.Add('-------')

    foreach ($result in $script:Results) {
        $line = "[$($result.Status)] $($result.Case) / $($result.Check)"
        if ($result.Expected) { $line += " | expected: $($result.Expected)" }
        if ($result.Actual) { $line += " | actual: $($result.Actual)" }
        if ($result.Detail) { $line += " | $($result.Detail)" }
        [void]$lines.Add($line)
    }

    [void]$lines.Add('')
    [void]$lines.Add('Case evidence')
    [void]$lines.Add('-------------')

    foreach ($evidence in $script:Evidence) {
        [void]$lines.Add("Case $($evidence.Case): $($evidence.Name)")
        [void]$lines.Add("  result: $($evidence.Result)")
        if ($evidence.Sentinel) {
            [void]$lines.Add("  sentinel: seq=$($evidence.Sentinel.Seq) dims=$($evidence.Sentinel.Width)x$($evidence.Sentinel.Height) hash=$($evidence.Sentinel.Hash)")
        }
        if ($evidence.Reference) {
            [void]$lines.Add("  reference: $($evidence.Reference.Path) dims=$($evidence.Reference.Width)x$($evidence.Reference.Height) hash=$($evidence.Reference.Hash)")
        }
        if ($evidence.Png) {
            [void]$lines.Add("  png: $($evidence.Png.Path) dims=$($evidence.Png.Width)x$($evidence.Png.Height) hash=$($evidence.Png.Hash)")
            if ($evidence.PngArtifact) {
                [void]$lines.Add("  png artifact: $($evidence.PngArtifact)")
            }
        }
        if ($evidence.ClipboardDuringEditor) {
            [void]$lines.Add("  clipboard while editor open: $(Format-ClipboardState $evidence.ClipboardDuringEditor)")
        }
        if ($evidence.ClipboardAfterEditor) {
            [void]$lines.Add("  clipboard after editor close: $(Format-ClipboardState $evidence.ClipboardAfterEditor)")
        }
        if ($evidence.ClipboardFinal) {
            [void]$lines.Add("  clipboard final: $(Format-ClipboardState $evidence.ClipboardFinal)")
        }
        if ($evidence.UnexpectedPngs -and $evidence.UnexpectedPngs.Count -gt 0) {
            [void]$lines.Add("  unexpected PNGs: $($evidence.UnexpectedPngs -join '; ')")
        }
        [void]$lines.Add('')
    }

    [void]$lines.Add('Artifacts')
    [void]$lines.Add('---------')
    foreach ($artifact in $script:Artifacts) {
        [void]$lines.Add("  $artifact")
    }

    [System.IO.File]::WriteAllLines($summaryPath, [string[]]$lines.ToArray(), (New-Object System.Text.UTF8Encoding($false)))

    $clipboardLines = New-Object System.Collections.ArrayList
    [void]$clipboardLines.Add('Clipboard evidence')
    [void]$clipboardLines.Add('==================')

    foreach ($evidence in $script:Evidence) {
        [void]$clipboardLines.Add("Case $($evidence.Case): $($evidence.Name)")
        if ($evidence.Sentinel) {
            [void]$clipboardLines.Add("  sentinel: seq=$($evidence.Sentinel.Seq) dims=$($evidence.Sentinel.Width)x$($evidence.Sentinel.Height) hash=$($evidence.Sentinel.Hash)")
        }
        if ($evidence.Reference) {
            [void]$clipboardLines.Add("  reference: dims=$($evidence.Reference.Width)x$($evidence.Reference.Height) hash=$($evidence.Reference.Hash)")
        }
        if ($evidence.Png) {
            [void]$clipboardLines.Add("  png: dims=$($evidence.Png.Width)x$($evidence.Png.Height) hash=$($evidence.Png.Hash) path=$($evidence.Png.Path)")
            if ($evidence.PngArtifact) {
                [void]$clipboardLines.Add("  png artifact: $($evidence.PngArtifact)")
            }
        }
        if ($evidence.ClipboardDuringEditor) {
            [void]$clipboardLines.Add("  while editor open: $(Format-ClipboardState $evidence.ClipboardDuringEditor)")
        }
        if ($evidence.ClipboardAfterEditor) {
            [void]$clipboardLines.Add("  after editor close: $(Format-ClipboardState $evidence.ClipboardAfterEditor)")
        }
        if ($evidence.ClipboardFinal) {
            [void]$clipboardLines.Add("  final: $(Format-ClipboardState $evidence.ClipboardFinal)")
        }
        [void]$clipboardLines.Add('')
    }

    [System.IO.File]::WriteAllLines($clipboardPath, [string[]]$clipboardLines.ToArray(), (New-Object System.Text.UTF8Encoding($false)))

    $json = [pscustomobject]@{
        Started = $script:ScriptStart.ToString('o')
        Finished = (Get-Date).ToString('o')
        Exe = $script:Exe
        DataFolder = $script:DataDir
        ScreenshotsRoot = $script:ScreenshotsRoot
        TestScreenshotsFolder = $script:TestScreenshotsFolder
        UiLanguage = $script:UiLanguage
        CaptureRect = $script:CaptureRect
        ConfigBackup = $script:TempBackupDir
        ConfigRestored = $script:ConfigRestored
        Overall = $overall
        Counts = [pscustomobject]@{
            Pass = $passed
            Fail = $failed
            Warn = $warned
            Skip = $skipped
        }
        Results = $script:Results
        Evidence = $script:Evidence
        Artifacts = $script:Artifacts
    }

    Write-JsonFile $jsonPath $json

    Write-Host ''
    Write-Host "Overall: $overall (PASS=$passed FAIL=$failed WARN=$warned SKIP=$skipped)" `
        -ForegroundColor $(if ($failed -gt 0) { 'Red' } elseif ($warned -gt 0) { 'Yellow' } else { 'Green' })
    Write-Host "Summary: $summaryPath"
    Write-Host "JSON: $jsonPath"
    Write-Host "Clipboard evidence: $clipboardPath"
    Write-Host "Config backup: $($script:TempBackupDir)"

    if ($failed -gt 0) {
        return 1
    }

    return 0
}

# ---------------------------------------------------------------------------
# Main flow
# ---------------------------------------------------------------------------

$exitCode = 1
$fatalError = $null

try {
    Backup-Configs

    # If an instance is already running, let it save its current state before we
    # take the restore baseline. This avoids reverting the user's latest settings.
    Exit-ExistingStohs
    Backup-Configs

    New-Item -ItemType Directory -Force -Path $script:TestScreenshotsFolder | Out-Null

    # Case 1 and restart persistence phase A: Copy OFF + Save ON.
    Run-ConfigScenario -Id '1' -Name 'Copy OFF + Save ON (default task)' `
        -AfterCaptureJob 'SaveImageToFile' -EditorAutoCopy $false `
        -ExpectPng $true -ExpectClipboardNew $false `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'On' } `
        -Timeout $TimeoutSeconds

    # Restart phase B: do not rewrite config; prove the values and behavior survive.
    Run-RestartScenario -Id '7b' -Name 'Restart persistence (Copy OFF + Save ON)' `
        -ExpectedAfterCaptureJob 'SaveImageToFile' `
        -ExpectPng $true -ExpectClipboardNew $false `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'On' }

    # UI toggle phase C/D: the fix must support both TogglePattern and
    # InvokePattern/mouse on the after-capture menu item. Each method gets its
    # own visual-state, config-file and next-capture check.
    [void](Run-UiToggleMethodScenario -Id '7c' -Name 'UI toggle via TogglePattern' -Method 'TogglePattern')
    [void](Run-UiToggleMethodScenario -Id '7d' -Name 'UI toggle via InvokePattern or mouse' -Method 'InvokeOrMouse')

    # Case 2: Copy ON + Save OFF.
    Run-ConfigScenario -Id '2' -Name 'Copy ON + Save OFF (default task)' `
        -AfterCaptureJob 'CopyImageToClipboard' -EditorAutoCopy $false `
        -ExpectPng $false -ExpectClipboardNew $true `
        -UiExpected @{ CopyImageToClipboard = 'On'; SaveImageToFile = 'Off' } `
        -Timeout $TimeoutSeconds

    # Case 3: Copy OFF + Save OFF.
    Run-ConfigScenario -Id '3' -Name 'Copy OFF + Save OFF (default task)' `
        -AfterCaptureJob 'None' -EditorAutoCopy $false `
        -ExpectPng $false -ExpectClipboardNew $false `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'Off' } `
        -Timeout $TimeoutSeconds

    # Case 4: Copy ON + Save ON.
    Run-ConfigScenario -Id '4' -Name 'Copy ON + Save ON (default task)' `
        -AfterCaptureJob 'CopyImageToClipboard, SaveImageToFile' -EditorAutoCopy $false `
        -ExpectPng $true -ExpectClipboardNew $true `
        -UiExpected @{ CopyImageToClipboard = 'On'; SaveImageToFile = 'On' } `
        -Timeout $TimeoutSeconds

    # Case 10: AfterCaptureWindow enabled. The window starts with Copy checked;
    # uncheck it there, press Continue, and prove the window's choice is used
    # (no copy) and not discarded in favor of the original config.
    Run-ConfigScenario -Id '10' -Name 'AfterCaptureWindow: uncheck Copy, Continue' `
        -AfterCaptureJob 'CopyImageToClipboard, SaveImageToFile, ShowAfterCaptureWindow' `
        -EditorAutoCopy $false `
        -ExpectPng $true -ExpectClipboardNew $false `
        -AfterCaptureWindowMode 'uncheck-copy' `
        -UiExpected @{ CopyImageToClipboard = 'On'; SaveImageToFile = 'On' } `
        -Timeout $TimeoutSeconds

    # Case 5: Annotate ON + Copy OFF; editor auto-copy OFF.
    Run-ConfigScenario -Id '5' -Name 'Annotate ON + Copy OFF (editor auto-copy OFF)' `
        -AfterCaptureJob 'AnnotateImage' -EditorAutoCopy $false `
        -ExpectPng $false -ExpectClipboardNew $false -EditorMode 'editor-no-copy' `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'Off'; AnnotateImage = 'On' } `
        -EditorUiExpected 'Off' -Timeout $TimeoutSeconds

    # Case 6a: Editor AutoCopyImageToClipboard ON + after-capture Copy OFF.
    # Product rule: task-mode editor auto-copy is suppressed while the
    # after-capture CopyImageToClipboard flag is off, even though the editor
    # option itself is enabled. Standalone editor auto-copy is separate.
    Run-ConfigScenario -Id '6a' -Name 'Editor AutoCopy ON + after-capture Copy OFF (suppressed)' `
        -AfterCaptureJob 'AnnotateImage' -EditorAutoCopy $true `
        -ExpectPng $false -ExpectClipboardNew $false -EditorMode 'editor-no-copy' `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'Off'; AnnotateImage = 'On' } `
        -EditorUiExpected 'On' -Timeout $TimeoutSeconds

    # Case 6b: Editor AutoCopyImageToClipboard OFF + after-capture Copy OFF.
    Run-ConfigScenario -Id '6b' -Name 'Editor AutoCopy OFF + after-capture Copy OFF' `
        -AfterCaptureJob 'AnnotateImage' -EditorAutoCopy $false `
        -ExpectPng $false -ExpectClipboardNew $false -EditorMode 'editor-no-copy' `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'Off'; AnnotateImage = 'On' } `
        -EditorUiExpected 'Off' -Timeout $TimeoutSeconds

    # Case 8: Hotkey task inherits default. Its persisted AfterCaptureJob is
    # deliberately conflicting, so a bug that reads the stale task value fails.
    Run-ConfigScenario -Id '8' -Name 'Hotkey inherits default Copy OFF; stale Copy|Save ignored' `
        -AfterCaptureJob 'SaveImageToFile' -EditorAutoCopy $false `
        -HotkeyMode 'inherit' -HotkeyAfterCaptureJob 'CopyImageToClipboard, SaveImageToFile' `
        -HotkeyDescription 'AfterCaptureRegressionInherit' `
        -Trigger 'workflow' -WorkflowToken 'AfterCaptureRegressionInherit' `
        -ExpectPng $true -ExpectClipboardNew $false `
        -UiExpected @{ CopyImageToClipboard = 'Off'; SaveImageToFile = 'On' } `
        -Timeout $TimeoutSeconds

    # Case 9: Hotkey task overrides default. Default has Copy ON + Save ON;
    # the task has Copy OFF + Save ON. A bug that ignores the override fails.
    Run-ConfigScenario -Id '9' -Name 'Hotkey task overrides default (Copy OFF + Save ON)' `
        -AfterCaptureJob 'CopyImageToClipboard, SaveImageToFile' -EditorAutoCopy $false `
        -HotkeyMode 'override' -HotkeyAfterCaptureJob 'SaveImageToFile' `
        -HotkeyDescription 'AfterCaptureRegressionOverride' `
        -Trigger 'workflow' -WorkflowToken 'AfterCaptureRegressionOverride' `
        -ExpectPng $true -ExpectClipboardNew $false `
        -UiExpected @{ CopyImageToClipboard = 'On'; SaveImageToFile = 'On' } `
        -Timeout $TimeoutSeconds
} catch {
    $fatalError = $_
    Add-Result 'harness' 'fatal error' 'FAIL' 'test completes' 'exception' $_.Exception.Message
} finally {
    try {
        Stop-Stohs
    } catch {
        Add-Result 'cleanup' 'stop Stohs' 'FAIL' 'Stohs stopped' 'exception' $_.Exception.Message
    }

    try {
        Restore-Configs
    } catch {
        Add-Result 'cleanup' 'config restore' 'FAIL' 'restore original configs' 'exception' $_.Exception.Message
    }

    try {
        Remove-TestScreenshots
    } catch {
        Add-Result 'cleanup' 'test screenshots folder' 'FAIL' 'remove test-only folder' 'exception' $_.Exception.Message
    }

    try {
        $exitCode = Write-Summary
    } catch {
        Write-Host "Failed to write summary: $($_.Exception.Message)" -ForegroundColor Red
        $exitCode = 1
    }

    if ($fatalError) {
        Write-Host "Fatal: $($fatalError.Exception.Message)" -ForegroundColor Red
    }
}

exit $exitCode
