param(
    [string]$ProcessName = 'Stohs',
    [int]$ProcessId = 0,
    [string]$TitleLike = '',
    [string]$ClassName = '',
    [string]$OutputPath = '',
    [switch]$List
)

$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public static class StohsWindowCapture {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern int GetClassName(IntPtr hWnd, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

    public static List<WindowInfo> ListWindows(uint target) {
        List<WindowInfo> result = new List<WindowInfo>();
        EnumWindows((h, l) => {
            uint pid; GetWindowThreadProcessId(h, out pid);
            if (pid == target) {
                StringBuilder title = new StringBuilder(1024); GetWindowText(h, title, 1024);
                StringBuilder cls = new StringBuilder(512); GetClassName(h, cls, 512);
                result.Add(new WindowInfo { Handle = h, Visible = IsWindowVisible(h), Title = title.ToString(), ClassName = cls.ToString() });
            }
            return true;
        }, IntPtr.Zero);
        return result;
    }

    public class WindowInfo {
        public IntPtr Handle;
        public bool Visible;
        public string Title;
        public string ClassName;
    }
}
'@

[StohsWindowCapture]::SetProcessDPIAware() | Out-Null

if ($ProcessId -eq 0) {
    $proc = Get-Process -Name $ProcessName -ErrorAction Stop | Select-Object -First 1
    $ProcessId = $proc.Id
}

$windows = [StohsWindowCapture]::ListWindows([uint32]$ProcessId)
if ($List -or (-not $TitleLike -and -not $ClassName)) {
    $windows | ForEach-Object {
        [pscustomobject]@{
            Handle = $_.Handle.ToInt64()
            Visible = $_.Visible
            ClassName = $_.ClassName
            Title = $_.Title
        }
    } | Format-Table -AutoSize
    if (-not $OutputPath) { return }
}

$target = $windows | Where-Object {
    ($TitleLike -eq '' -or $_.Title -like $TitleLike) -and
    ($ClassName -eq '' -or $_.ClassName -like $ClassName)
} | Select-Object -First 1

if (-not $target) {
    throw "No window matched TitleLike='$TitleLike' ClassName='$ClassName' in process $ProcessId"
}

if (-not $OutputPath) {
    $OutputPath = Join-Path (Get-Location) ("stohs-window-" + $target.Handle.ToInt64() + '.png')
}

if ([StohsWindowCapture]::IsIconic($target.Handle)) {
    [StohsWindowCapture]::ShowWindow($target.Handle, 9) | Out-Null
    Start-Sleep -Milliseconds 500
}

$rect = New-Object StohsWindowCapture+RECT
[StohsWindowCapture]::GetWindowRect($target.Handle, [ref]$rect) | Out-Null
$width = $rect.Right - $rect.Left
$height = $rect.Bottom - $rect.Top
if ($width -le 0 -or $height -le 0) { throw 'Window has no visible rectangle.' }

Add-Type -AssemblyName System.Drawing
$bitmap = New-Object System.Drawing.Bitmap $width, $height
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$hdc = $graphics.GetHdc()
$printed = [StohsWindowCapture]::PrintWindow($target.Handle, $hdc, 2)
$graphics.ReleaseHdc($hdc)
$graphics.Dispose()

$dir = Split-Path -Parent $OutputPath
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$bitmap.Save($OutputPath, [System.Drawing.Imaging.ImageFormat]::Png)
$bitmap.Dispose()

[pscustomobject]@{
    ProcessId = $ProcessId
    Handle = $target.Handle.ToInt64()
    Title = $target.Title
    ClassName = $target.ClassName
    Width = $width
    Height = $height
    PrintWindow = $printed
    OutputPath = (Resolve-Path $OutputPath).Path
} | Format-List
