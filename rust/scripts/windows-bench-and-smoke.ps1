#requires -Version 5.1
<#
.SYNOPSIS
    Real Windows desktop UIA, functional regression, after-capture matrix, and performance benchmark harness for Rust Stohs.exe.
.DESCRIPTION
    Must run in PowerShell STA mode (`powershell.exe -Sta -NoProfile -ExecutionPolicy Bypass -File ...`).
    Stages a disposable portable folder containing Stohs.exe + empty `Portable` marker file and verifies:
      - Release binary footprint
      - Cold startup latency to visible HWND and first AccessKit/UIA elements
      - Full UIA descendants dump & validation (all 9 expected nav items; removed features absent)
      - UIA navigation to Task settings and About + PrintWindow visual screenshots (`main-window.png`, `task-settings.png`, `about.png`)
      - Idle memory (WorkingSet64, PrivateMemorySize64), handles, GDI/USER objects, idle CPU%
      - Mouse release to first readable 301x201 clipboard image (CopyColdMs, CopyWarm2Ms, CopyWarm3Ms)
      - Region capture overlay latency (cold, Escape cancel + 2 warm reuse cycles) + `region-overlay.png`
      - Real mouse drag capture -> clipboard bitmap verification + PNG file output verification
      - Post-cycle-3 idle memory/handle settle
      - Clean `-ExitStohs` shutdown + warm startup latency measurement (`StartupWarmHwndMs`, `StartupWarmUiaMs`)
      - After-Capture Copy/Save/Restart E2E matrix using sentinel clipboard image + sequence number + disk PNG delta
      - Stohs log verification (startup timing breakdown + hotkey registration lines)
#>
param(
    [string]$Exe = '',
    [string]$WorkRoot = '',
    [string]$OutDir = '',
    [switch]$UseExtractedPackage,
    [switch]$RunSoak,
    [switch]$FailOnUiaMissing,
    [switch]$AllowMissingPlaybackDevice,
    [int]$SoakClientPid,
    [int]$SoakElapsedOffset
)

$ErrorActionPreference = 'Stop'

if ([System.Threading.Thread]::CurrentThread.GetApartmentState() -ne [System.Threading.ApartmentState]::STA) {
    throw "windows-bench-and-smoke.ps1 must run in STA mode (powershell.exe -Sta ...)."
}

if ($SoakClientPid -and ($env:GITHUB_ACTIONS -ne 'true' -or -not $UseExtractedPackage)) {
    throw 'The soak client requires a running portable fixture on the disposable Windows CI desktop.'
}

if (-not $Exe) {
    $Exe = Join-Path $PSScriptRoot '..\target\release\Stohs.exe'
}
$Exe = (Resolve-Path $Exe).Path

if (-not $WorkRoot) {
    $WorkRoot = Join-Path $env:TEMP ('stohs-rust-portable-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
}
if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\..\artifacts\tests\rust-windows-verify'
}

New-Item -ItemType Directory -Force -Path $WorkRoot | Out-Null
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

$stagedExe = Join-Path $WorkRoot 'Stohs.exe'
if ($UseExtractedPackage) {
    $stagedExe = (Resolve-Path -LiteralPath $stagedExe).Path
    if ($stagedExe -ne $Exe -or -not (Test-Path -LiteralPath (Join-Path $WorkRoot 'Portable') -PathType Leaf)) {
        throw 'The extracted package must supply its own executable and portable marker'
    }
    if (-not $SoakClientPid -and (Test-Path -LiteralPath (Join-Path $WorkRoot 'Stohs-Rust'))) {
        throw 'The extracted portable package already has a profile'
    }
} else {
    Copy-Item -Path $Exe -Destination $stagedExe -Force
    New-Item -ItemType File -Force -Path (Join-Path $WorkRoot 'Portable') | Out-Null
}

$executable = Get-Item -LiteralPath $stagedExe
$exeBytes = $executable.Length
$mainTitle = "Stohs $($executable.VersionInfo.ProductVersion)"
$exeMiB = [Math]::Round($exeBytes / 1MB, 2)
Write-Host ("Staged portable Stohs.exe: {0} bytes ({1} MiB) at {2}" -f $exeBytes, $exeMiB, $WorkRoot)

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type -ReferencedAssemblies System.Drawing,System.Windows.Forms -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

public static class StohsVerifyNative {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT point);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] public static extern bool CloseClipboard();
    [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X, Y; }

    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string windowClass, string title);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumWindowCallback callback, IntPtr extra);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int capacity);
    [DllImport("shell32.dll")] private static extern int Shell_NotifyIconGetRect(ref NOTIFYICONIDENTIFIER id, out RECT rect);
    private delegate bool EnumWindowCallback(IntPtr hwnd, IntPtr extra);

    [StructLayout(LayoutKind.Sequential)]
    private struct NOTIFYICONIDENTIFIER { public uint Size; public IntPtr Window; public uint Id; public Guid Guid; }

    public static IntPtr FindProcessWindow(uint process, string expectedTitle) {
        IntPtr match = IntPtr.Zero;
        var title = new StringBuilder(128);
        EnumWindows(delegate(IntPtr current, IntPtr _) {
            uint owner;
            GetWindowThreadProcessId(current, out owner);
            if (owner != process) return true;
            title.Length = 0;
            GetWindowText(current, title, title.Capacity);
            if (title.ToString() != expectedTitle) return true;
            match = current;
            return false;
        }, IntPtr.Zero);
        return match;
    }

    public static bool FindTrayIcon(IntPtr controller, out RECT bounds) {
        var id = new NOTIFYICONIDENTIFIER {
            Size = (uint)Marshal.SizeOf(typeof(NOTIFYICONIDENTIFIER)), Window = controller, Id = 1
        };
        return Shell_NotifyIconGetRect(ref id, out bounds) >= 0;
    }

    public const uint PW_RENDERFULLCONTENT = 2;
    public const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
    public const uint MOUSEEVENTF_LEFTUP   = 0x0004;
    public const uint KEYEVENTF_KEYUP      = 0x0002;
    public const byte VK_ESCAPE            = 0x1B;

    public static bool SaveWindowPng(IntPtr hwnd, string outPath) {
        RECT r;
        if (!GetWindowRect(hwnd, out r)) return false;
        int w = r.Right - r.Left;
        int h = r.Bottom - r.Top;
        if (w <= 0 || h <= 0) return false;
        using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                IntPtr hdc = g.GetHdc();
                try {
                    if (!PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT) && !PrintWindow(hwnd, hdc, 0)) return false;
                } finally {
                    g.ReleaseHdc(hdc);
                }
            }
            bmp.Save(outPath, ImageFormat.Png);
            return true;
        }
    }

    public static void DragRegion(int x1, int y1, int x2, int y2) {
        DragRegion(x1, y1, x2, y2, IntPtr.Zero);
    }

    public static void DragRegion(int x1, int y1, int x2, int y2, IntPtr cancelWindow) {
        SetCursorPos(x1, y1);
        Thread.Sleep(40);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
        try {
            Thread.Sleep(50);
            int steps = 10;
            for (int i = 1; i <= steps; i++) {
                int cx = x1 + ((x2 - x1) * i) / steps;
                int cy = y1 + ((y2 - y1) * i) / steps;
                SetCursorPos(cx, cy);
                Thread.Sleep(15);
            }
            Thread.Sleep(40);
            if (cancelWindow != IntPtr.Zero) {
                const uint WM_CANCELMODE = 0x001f;
                const uint SMTO_ABORTIFHUNG = 2;
                UIntPtr result;
                if (SendMessageTimeout(cancelWindow, WM_CANCELMODE, IntPtr.Zero, IntPtr.Zero,
                    SMTO_ABORTIFHUNG, 2000, out result) == IntPtr.Zero) {
                    throw new InvalidOperationException("Could not cancel the active overlay drag");
                }
            }
        } finally {
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
        }
    }

    public static bool ClickOwned(IntPtr hwnd, int x, int y) {
        POINT point = new POINT { X = x, Y = y };
        if (GetAncestor(WindowFromPoint(point), 2) != hwnd || !SetCursorPos(x, y)) return false;
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(45);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
        return true;
    }

    public static bool CtrlClickOwned(IntPtr hwnd, int x, int y) {
        keybd_event(0x11, 0, 0, UIntPtr.Zero);
        try { return ClickOwned(hwnd, x, y); }
        finally { keybd_event(0x11, 0, 2, UIntPtr.Zero); }
    }

    public static bool RightClickOwned(IntPtr hwnd, int x, int y) {
        POINT point = new POINT { X = x, Y = y };
        if (GetAncestor(WindowFromPoint(point), 2) != hwnd || !SetCursorPos(x, y)) return false;
        mouse_event(0x0008, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(45);
        mouse_event(0x0010, 0, 0, 0, UIntPtr.Zero);
        return true;
    }

    [DllImport("winmm.dll")] public static extern uint waveOutGetNumDevs();

    public static void WriteLoopbackTone(string path) {
        const int rate = 48000, seconds = 2, bytes = rate * seconds * 2;
        using (var output = new System.IO.BinaryWriter(System.IO.File.Create(path))) {
            output.Write(System.Text.Encoding.ASCII.GetBytes("RIFF"));
            output.Write(36 + bytes);
            output.Write(System.Text.Encoding.ASCII.GetBytes("WAVEfmt "));
            output.Write(16);
            output.Write((short)1);
            output.Write((short)1);
            output.Write(rate);
            output.Write(rate * 2);
            output.Write((short)2);
            output.Write((short)16);
            output.Write(System.Text.Encoding.ASCII.GetBytes("data"));
            output.Write(bytes);
            for (int i = 0; i < seconds * rate; i++) {
                output.Write((short)(8192.0 * Math.Sin(2.0 * Math.PI * 937.0 * i / rate)));
            }
        }
    }

    public static void SendEscape() {
        keybd_event(VK_ESCAPE, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(30);
        keybd_event(VK_ESCAPE, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    }

    public static void SendShortcut(byte key, bool ctrl, bool shift, bool alt) {
        if (ctrl) keybd_event(0x11, 0, 0, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, 0, UIntPtr.Zero);
        if (alt) keybd_event(0x12, 0, 0, UIntPtr.Zero);
        uint flags = key == 0x2c || (key >= 0x25 && key <= 0x28) ? 1u : 0u;
        keybd_event(key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(45);
        keybd_event(key, 0, flags | KEYEVENTF_KEYUP, UIntPtr.Zero);
        if (alt) keybd_event(0x12, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
        if (ctrl) keybd_event(0x11, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    }
}

public sealed class StohsVerifyViewport : Form {
    public const int DocumentHeight = 1200;
    public Rectangle Viewport { get; private set; }
    public IntPtr ViewportHwnd { get; private set; }
    public int WheelEvents { get; private set; }
    private int offset;
    private int tick;
    private readonly bool animate;
    private readonly bool sticky;
    private readonly bool stationary;

    private StohsVerifyViewport(bool animate, bool sticky, bool stationary) {
        this.animate = animate;
        this.sticky = sticky;
        this.stationary = stationary;
        Text = animate ? "Synthetic recording viewport" : "Synthetic scrolling viewport";
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        ClientSize = new Size(440, 300);
        DoubleBuffered = true;
        if (animate) {
            var timer = new System.Windows.Forms.Timer();
            timer.Interval = 140;
            timer.Tick += delegate { tick += 1; Invalidate(); };
            FormClosed += delegate { timer.Dispose(); };
            timer.Start();
        }
    }

    public static StohsVerifyViewport Launch(bool animate) {
        return Launch(animate, false, false);
    }

    public static StohsVerifyViewport Launch(bool animate, bool sticky, bool stationary) {
        StohsVerifyViewport form = null;
        var ready = new ManualResetEventSlim(false);
        var thread = new Thread(delegate() {
            form = new StohsVerifyViewport(animate, sticky, stationary);
            form.Shown += delegate {
                form.Viewport = form.RectangleToScreen(form.ClientRectangle);
                form.ViewportHwnd = form.Handle;
                ready.Set();
            };
            Application.Run(form);
        });
        thread.IsBackground = true;
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        if (!ready.Wait(4000)) throw new InvalidOperationException("Fixture viewport did not open");
        return form;
    }

    public void CloseFixture() {
        if (!IsDisposed) BeginInvoke((MethodInvoker)Close);
    }

    protected override void OnPaint(PaintEventArgs e) {
        if (animate) {
            e.Graphics.Clear(tick % 2 == 0 ? Color.DarkSlateBlue : Color.LightSeaGreen);
            e.Graphics.FillRectangle(Brushes.Gold, 45 + ((tick * 25) % 280), 66, 32, 32);
            return;
        }
        for (int row = offset / 24; row * 24 < offset + ClientSize.Height; row++) {
            int y = row * 24 - offset;
            using (var brush = new SolidBrush(Color.FromArgb(29 + row * 61 % 199, 37 + row * 81 % 177, 51 + row * 41 % 151))) {
                e.Graphics.FillRectangle(brush, 0, y, ClientSize.Width, 24);
            }
            e.Graphics.DrawString(row.ToString(), Font, Brushes.White, 120, y + 2);
        }
        if (sticky) {
            e.Graphics.FillRectangle(Brushes.Maroon, 0, 0, ClientSize.Width, 30);
            e.Graphics.FillRectangle(Brushes.Navy, 0, ClientSize.Height - 30, ClientSize.Width, 30);
        }
    }

    protected override void OnMouseWheel(MouseEventArgs e) {
        WheelEvents++;
        if (stationary) return;
        offset = Math.Max(0, Math.Min(DocumentHeight - ClientSize.Height, offset + (e.Delta < 0 ? 75 : -75)));
        Invalidate();
    }
}
'@

[StohsVerifyNative]::SetProcessDPIAware() | Out-Null

$checks = New-Object System.Collections.ArrayList
function Add-Check([string]$Name, [string]$Status, [string]$Detail) {
    [void]$checks.Add([pscustomobject]@{ Name = $Name; Status = $Status; Detail = $Detail })
    Write-Host ("[{0}] {1}: {2}" -f $Status, $Name, $Detail)
}

function Find-WindowByPidAndTitle([int]$TargetPid, [string]$TitleSubstring, [int]$TimeoutMs) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $cond = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $TargetPid
    )
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        try {
            $wins = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
            foreach ($w in $wins) {
                $name = [string]$w.Current.Name
                $hwnd = [IntPtr]$w.Current.NativeWindowHandle
                if ($hwnd -ne [IntPtr]::Zero -and $name -like "*$TitleSubstring*") {
                    return $w
                }
            }
        } catch {}
        Start-Sleep -Milliseconds 25
    }
    return $null
}

function Dump-UiaDescendants($MainWin, [string]$Path) {
    $lines = New-Object 'System.Collections.Generic.List[string]'
    try {
        $c = $MainWin.Current
        $r = $c.BoundingRectangle
        $lines.Add(("Window [{0}] Name='{1}' Rect=({2},{3},{4}x{5})" -f $c.ControlType.ProgrammaticName, $c.Name, [int]$r.X, [int]$r.Y, [int]$r.Width, [int]$r.Height))
    } catch {}
    $all = $MainWin.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($el in $all) {
        try {
            $c = $el.Current
            $r = $c.BoundingRectangle
            $lines.Add(("  - [{0}] Name='{1}' AutoId='{2}' Rect=({3},{4},{5}x{6})" -f $c.ControlType.ProgrammaticName, $c.Name, $c.AutomationId, [int]$r.X, [int]$r.Y, [int]$r.Width, [int]$r.Height))
        } catch {}
    }
    $lines | Out-File -FilePath $Path -Encoding utf8
}

function Invoke-UiaByName($MainWin, [string]$TargetName) {
    $all = $MainWin.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($el in $all) {
        try {
            if ([string]$el.Current.Name -eq $TargetName) {
                $inv = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
                if ($null -ne $inv) {
                    $inv.Invoke()
                    return $true
                }
            }
        } catch {}
    }
    return $false
}

function Show-UiaScrollItem($Node) {
    $scroll = $null
    if ($Node.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
        $scroll.ScrollIntoView()
        Start-Sleep -Milliseconds 160
    }
}

function Click-OwnedUiaControl($Window, [string]$Name, [System.Windows.Automation.ControlType]$ControlType) {
    $byName = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $condition = if ($ControlType) {
        $byType = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $ControlType)
        [System.Windows.Automation.AndCondition]::new($byName, $byType)
    } else { $byName }
    $node = $Window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    if (-not $node -or -not $node.Current.IsEnabled) { return $false }
    Show-UiaScrollItem $node
    $rect = $node.Current.BoundingRectangle
    if ($rect.IsEmpty) { return $false }
    $hwnd = [IntPtr]$Window.Current.NativeWindowHandle
    [StohsVerifyNative]::SetForegroundWindow($hwnd) | Out-Null
    $x = [int]($rect.Left + $rect.Width * 0.5)
    $y = [int]($rect.Top + $rect.Height * 0.5)
    return [StohsVerifyNative]::ClickOwned($hwnd, $x, $y)
}

function Click-PhotoAdjustment($Window, [string]$Name) {
    if (-not (Click-OwnedUiaControl $Window 'Adjustments')) { return $false }
    for ($attempt = 0; $attempt -lt 12; $attempt++) {
        if (Click-OwnedUiaControl $Window $Name) { return $true }
        Start-Sleep -Milliseconds 50
    }
    return $false
}

function Set-SentinelClipboard([int]$Width = 64, [int]$Height = 48) {
    $bmp = New-Object System.Drawing.Bitmap $Width, $Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $g.Clear([System.Drawing.Color]::FromArgb(255, 17, 99, 201))
        $g.FillRectangle([System.Drawing.Brushes]::Gold, 8, 8, 24, 24)
    } finally {
        $g.Dispose()
    }
    for ($attempt = 0; $attempt -lt 8; $attempt++) {
        try {
            [System.Windows.Forms.Clipboard]::SetImage($bmp)
            $bmp.Dispose()
            return [StohsVerifyNative]::GetClipboardSequenceNumber()
        } catch {
            Start-Sleep -Milliseconds 100
        }
    }
    $bmp.Dispose()
    throw "Failed to set sentinel clipboard image."
}

function Wait-ViewportBackground($Fixture, [switch]$Animated) {
    $expected = if ($Animated) {
        @([Drawing.Color]::DarkSlateBlue.ToArgb(), [Drawing.Color]::LightSeaGreen.ToArgb())
    } else { @([Drawing.Color]::FromArgb(29, 37, 51).ToArgb()) }
    $sample = [Drawing.Bitmap]::new(1, 1)
    $graphics = [Drawing.Graphics]::FromImage($sample)
    try {
        for ($attempt = 0; $attempt -lt 30; $attempt++) {
            $graphics.CopyFromScreen($Fixture.Viewport.Left + 25, $Fixture.Viewport.Top + 5, 0, 0, $sample.Size)
            if ([StohsVerifyNative]::GetForegroundWindow() -eq $Fixture.ViewportHwnd -and
                $sample.GetPixel(0, 0).ToArgb() -in $expected) { return $true }
            Start-Sleep -Milliseconds 100
        }
        return $false
    } finally {
        $graphics.Dispose()
        $sample.Dispose()
    }
}

function Get-MetricsSnapshot($Proc) {
    $Proc.Refresh()
    $gdi = [StohsVerifyNative]::GetGuiResources($Proc.Handle, 0)
    $usr = [StohsVerifyNative]::GetGuiResources($Proc.Handle, 1)
    [pscustomobject]@{
        WorkingSetMB = [Math]::Round($Proc.WorkingSet64 / 1MB, 2)
        PrivateMB    = [Math]::Round($Proc.PrivateMemorySize64 / 1MB, 2)
        Handles      = $Proc.HandleCount
        GdiObjects   = $gdi
        UserObjects  = $usr
        CpuTotalMs   = [Math]::Round($Proc.TotalProcessorTime.TotalMilliseconds, 1)
    }
}

function Launch-StohsAndWaitReady([string[]]$ExtraArgs) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    if ($ExtraArgs -and $ExtraArgs.Count -gt 0) {
        $p = Start-Process -FilePath $stagedExe -ArgumentList $ExtraArgs -WorkingDirectory $WorkRoot -PassThru
    } else {
        $p = Start-Process -FilePath $stagedExe -WorkingDirectory $WorkRoot -PassThru
    }
    $win = Find-WindowByPidAndTitle -TargetPid $p.Id -TitleSubstring $mainTitle -TimeoutMs 15000
    if ($null -eq $win) {
        throw "Timed out waiting for Stohs main window after 15000 ms."
    }
    $hwndMs = [int]$sw.ElapsedMilliseconds
    $hwnd = [IntPtr]$win.Current.NativeWindowHandle
    [StohsVerifyNative]::ShowWindow($hwnd, 9) | Out-Null
    [StohsVerifyNative]::SetForegroundWindow($hwnd) | Out-Null

    $uiaDeadline = $sw.ElapsedMilliseconds + 5000
    $uiaMs = -1
    $descendants = @()
    while ($sw.ElapsedMilliseconds -lt $uiaDeadline) {
        $all = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        if ($all.Count -ge 8) {
            $uiaMs = [int]$sw.ElapsedMilliseconds
            $descendants = $all
            break
        }
        Start-Sleep -Milliseconds 30
    }
    if ($uiaMs -lt 0) {
        $uiaMs = [int]$sw.ElapsedMilliseconds
        $descendants = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    }

    return [pscustomobject]@{
        Process     = $p
        Window      = $win
        Hwnd        = $hwnd
        HwndMs      = $hwndMs
        UiaMs       = $uiaMs
        Descendants = $descendants
    }
}

function Stop-StohsInstance($TargetProc) {
    if ($null -eq $TargetProc -or $TargetProc.HasExited) { return $true }
    $exitProc = Start-Process -FilePath $stagedExe -ArgumentList '-ExitStohs' -WorkingDirectory $WorkRoot -PassThru
    $null = $exitProc.WaitForExit(5000)
    return $TargetProc.WaitForExit(8000)
}

function Get-ClipboardImageSize {
    $image = [System.Windows.Forms.Clipboard]::GetImage()
    if ($null -eq $image) { return '' }
    try { return "{0}x{1}" -f $image.Width, $image.Height }
    finally { $image.Dispose() }
}

function Test-CopySample($Sample, [int]$Cycle, [string]$Phase) {
    $ok = $Sample.Closed -and $Sample.ClipboardChanged -and $Sample.ImgSize -eq '301x201' -and $Sample.CopyMs -ge 0
    $status = if ($ok) { 'PASS' } else { 'FAIL' }
    Add-Check "RegionCaptureCycle$Cycle" $status ("{0} overlay {1} ms, copy {2} ms, image {3}, closed={4}, changed={5}" -f
        $Phase, $Sample.OverlayMs, $Sample.CopyMs, $Sample.ImgSize, $Sample.Closed, $Sample.ClipboardChanged)
}

function Invoke-RegionCaptureCycle(
    [int]$MainPid, [string]$Label, [bool]$CaptureOverlayPng, [bool]$CancelWithEsc,
    [string]$FixtureExe = $stagedExe, [string]$FixtureRoot = $WorkRoot,
    [switch]$MeasureCopy
) {
    $seqBefore = [StohsVerifyNative]::GetClipboardSequenceNumber()
    $swOv = [Diagnostics.Stopwatch]::StartNew()
    $ipcProc = Start-Process -FilePath $FixtureExe -ArgumentList '-RectangleRegion' -WorkingDirectory $FixtureRoot -PassThru
    $ovWin = Find-WindowByPidAndTitle -TargetPid $MainPid -TitleSubstring 'Region capture' -TimeoutMs 10000
    if ($null -eq $ovWin) {
        throw "[$Label] Region capture overlay window did not appear within 10000 ms."
    }
    $ovMs = [int]$swOv.ElapsedMilliseconds
    $ovHwnd = [IntPtr]$ovWin.Current.NativeWindowHandle
    $null = $ipcProc.WaitForExit(3000)

    if ($CaptureOverlayPng) {
        Start-Sleep -Milliseconds 120
        $ovPng = Join-Path $OutDir 'region-overlay.png'
        [StohsVerifyNative]::SaveWindowPng($ovHwnd, $ovPng) | Out-Null
    }

    if ($CancelWithEsc) {
        [StohsVerifyNative]::SendEscape()
        $closed = $false
        for ($i = 0; $i -lt 60; $i++) {
            if (-not [StohsVerifyNative]::IsWindowVisible($ovHwnd)) { $closed = $true; break }
            Start-Sleep -Milliseconds 30
        }
        $seqAfter = [StohsVerifyNative]::GetClipboardSequenceNumber()
        return [pscustomobject]@{
            OverlayMs = $ovMs
            Closed = $closed
            ClipboardChanged = ($seqAfter -ne $seqBefore)
            ImgSize = ''
        }
    } else {
        $screenW = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize.Width
        $screenH = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize.Height
        $x1 = [Math]::Max(80, [int]($screenW / 4))
        $y1 = [Math]::Max(80, [int]($screenH / 4))
        $x2 = $x1 + 300
        $y2 = $y1 + 200
        $copyMs = -1
        $imgSizeStr = ''
        if ($MeasureCopy) { $seqBefore = [StohsVerifyNative]::GetClipboardSequenceNumber() }
        [StohsVerifyNative]::DragRegion($x1, $y1, $x2, $y2)
        if ($MeasureCopy) {
            # DragRegion returns immediately after mouse-up. Time through GetImage,
            # before any explicit wait for the overlay to close or the PNG to save.
            $timer = [Diagnostics.Stopwatch]::StartNew()
            do {
                if ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $seqBefore) {
                    try { $imgSizeStr = Get-ClipboardImageSize }
                    catch [System.Runtime.InteropServices.ExternalException] {
                        # Clipboard may still be open for writing.
                    }
                    if ($imgSizeStr -eq '301x201') {
                        $copyMs = $timer.ElapsedMilliseconds
                        break
                    }
                }
                Start-Sleep -Milliseconds 10
            } while ($timer.ElapsedMilliseconds -lt 3000)
        }

        $closed = $false
        for ($i = 0; $i -lt 80; $i++) {
            if (-not [StohsVerifyNative]::IsWindowVisible($ovHwnd)) {
                $closed = $true
                break
            }
            Start-Sleep -Milliseconds 50
        }
        # Other cases include intentionally disabled or blocked clipboard writes.
        if (!$MeasureCopy) { Start-Sleep -Milliseconds 250 }
        $seqChanged = ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $seqBefore)
        if ($seqChanged -and !$MeasureCopy) { $imgSizeStr = Get-ClipboardImageSize }
        return [pscustomobject]@{
            OverlayMs = $ovMs
            Closed = $closed
            ClipboardChanged = $seqChanged
            ImgSize = $imgSizeStr
            CopyMs = $copyMs
        }
    }
}

function Test-RegionMarkup([int]$MainPid, [char]$FillKey = 'F', [string]$Tag = 'region-markup', [switch]$DrawFirst) {
    $screen = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize
    $x = [int]($screen.Width / 4)
    $y = [int]($screen.Height / 4)
    $fixture = New-Object System.Windows.Forms.Form
    $hwnd = [IntPtr]::Zero
    try {
        $fixture.FormBorderStyle = 'None'
        $fixture.StartPosition = 'Manual'
        $fixture.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $fixture.ShowInTaskbar = $false
        $fixture.TopMost = $true
        $fixture.BackColor = [Drawing.Color]::FromArgb(64,72,87)
        $fixture.Show()
        [System.Windows.Forms.Application]::DoEvents()
        $fixture.Refresh()
        [void][StohsVerifyNative]::SetCursorPos($x, $y)
        $before = [StohsVerifyNative]::GetClipboardSequenceNumber()
        $request = Start-Process -FilePath $stagedExe -ArgumentList '-RectangleRegion' -WorkingDirectory $WorkRoot -PassThru
        $overlay = Find-WindowByPidAndTitle -TargetPid $MainPid -TitleSubstring 'Region capture' -TimeoutMs 10000
        $null = $request.WaitForExit(3000)
        if (-not $overlay) { throw 'Region drawing overlay did not open' }
        $hwnd = [IntPtr]$overlay.Current.NativeWindowHandle
        $checkHud = {
            param($Name, $CursorX, $CursorY)
            [void][StohsVerifyNative]::SetCursorPos($CursorX, $CursorY)
            Start-Sleep -Milliseconds 150
            $path = Join-Path $OutDir $Name
            if (-not [StohsVerifyNative]::SaveWindowPng($hwnd, $path)) { throw 'Could not photograph the magnifier' }
            $bitmap = [Drawing.Bitmap]::new($path)
            try {
                if ($bitmap.GetPixel(($CursorX + 12), ($CursorY + 12)).ToArgb() -ne
                    $bitmap.GetPixel(($CursorX + 5), ($CursorY + 12)).ToArgb()) {
                    throw 'Magnifier painted across the old square corner position'
                }
            } finally { $bitmap.Dispose() }
        }
        if ($Tag -eq 'region-markup') {
            & $checkHud 'region-magnifier-clean-corners.png' $x $y
        }
        $scale = [StohsVerifyNative]::GetDpiForWindow($hwnd) / 96.0
        $inset = [int][Math]::Round(12 * $scale)
        $padding = [int][Math]::Round(6 * $scale)
        $unit = [int][Math]::Round(44 * $scale)
        $columns = [Math]::Max(1, [Math]::Min(16, [int][Math]::Floor(($screen.Width - 2 * ($inset + $padding)) / $unit)))
        $left = [Math]::Floor(($screen.Width - $columns * $unit) / 2)
        $clickButton = {
            param($Index)
            $row = 0
            $column = 0
            for ($i = 0; $i -le $Index; $i++) {
                $span = if ($i -eq 1) { [Math]::Min(2, $columns) } else { 1 }
                if (($column + $span) -gt $columns) { $column = 0; $row++ }
                if ($i -ne $Index) { $column += $span }
            }
            $bx = [int]($left + ($column + $span / 2.0) * $unit)
            $by = [int]($inset + $padding + ($row + 0.5) * $unit)
            if (-not [StohsVerifyNative]::ClickOwned($hwnd, $bx, $by)) { throw "Could not click region toolbar button $Index" }
            Start-Sleep -Milliseconds 80
        }
        & $clickButton 1 # Hold selection until returning from drawing.
        if (-not $DrawFirst) {
            [StohsVerifyNative]::DragRegion($x, $y, ($x+240), ($y+156))
            if (-not [StohsVerifyNative]::IsWindowVisible($hwnd)) { throw 'Edit mode did not keep the selected region open' }
            [StohsVerifyNative]::DragRegion(($x+7), ($y+14), ($x+110), ($y+90), $hwnd)
            & $checkHud 'region-magnifier-outside-selection.png' ($x+120) ($y+78)
        }
        [StohsVerifyNative]::SendShortcut([byte][char]'P', $false, $false, $false)
        [StohsVerifyNative]::DragRegion(($x+32), ($y+16), ($x+74), ($y+16))
        & $clickButton 3 # Box
        & $clickButton 10 # Blue
        [StohsVerifyNative]::DragRegion(($x+26), ($y+32), ($x+105), ($y+94))
        [StohsVerifyNative]::SendShortcut([byte]$FillKey, $false, $false, $false)
        [StohsVerifyNative]::DragRegion(($x+194), ($y+49), ($x+220), ($y+76))
        [StohsVerifyNative]::SendShortcut([byte][char]'N', $false, $false, $false)
        if (-not [StohsVerifyNative]::ClickOwned($hwnd, ($x+159), ($y+65))) { throw 'Could not place a number on the overlay' }
        & $clickButton 13 # Undo
        & $clickButton 14 # Redo
        if (-not $DrawFirst) {
            [StohsVerifyNative]::SendShortcut([byte][char]'P', $false, $false, $false)
            [StohsVerifyNative]::DragRegion(($x+32), ($y+110), ($x+74), ($y+110), $hwnd)
            [StohsVerifyNative]::SendShortcut(0x27, $false, $false, $true) # Alt+Right
            [StohsVerifyNative]::SendShortcut(0x28, $false, $false, $true) # Alt+Down
        }
        [void][StohsVerifyNative]::SaveWindowPng($hwnd, (Join-Path $OutDir "$Tag-overlay.png"))
        [StohsVerifyNative]::SendShortcut([byte][char]'R', $false, $false, $false)
        if ($DrawFirst) {
            if (-not [StohsVerifyNative]::IsWindowVisible($hwnd)) { throw 'R closed the overlay before a region was chosen' }
            [StohsVerifyNative]::DragRegion($x, $y, ($x+240), ($y+156))
        }
        for ($i = 0; $i -lt 60 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before; $i++) { Start-Sleep -Milliseconds 50 }
        if ([StohsVerifyNative]::IsWindowVisible($hwnd)) { throw 'The overlay stayed open after the final capture action' }
        $image = [System.Windows.Forms.Clipboard]::GetImage()
        if (-not $image -or [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before) { throw 'Annotated capture did not reach the clipboard' }
        try {
            $expectedWidth = if ($DrawFirst) { 241 } else { 242 }
            $expectedHeight = if ($DrawFirst) { 157 } else { 158 }
            if ($image.Width -ne $expectedWidth -or $image.Height -ne $expectedHeight) {
                throw "Expected ${expectedWidth}x${expectedHeight} after region shortcuts, got $($image.Width)x$($image.Height)"
            }
            if (-not $DrawFirst -and $image.GetPixel(52,110).ToArgb() -ne $fixture.BackColor.ToArgb()) {
                throw 'Interrupted pen stroke was included in the capture'
            }
            $blue = [Drawing.Color]::FromArgb(46,155,255).ToArgb()
            $pen = $image.GetPixel(52,16).ToArgb() -eq [Drawing.Color]::FromArgb(242,60,60).ToArgb()
            $box = $image.GetPixel(50,32).ToArgb() -eq $blue
            $number = $image.GetPixel(166,65).ToArgb() -eq $blue
            $paint = $image.GetPixel(204,60)
            $filled = [Math]::Abs($paint.R - 58) -le 2 -and
                [Math]::Abs($paint.G - 99) -le 2 -and [Math]::Abs($paint.B - 142) -le 2
            $image.Save((Join-Path $OutDir "$Tag-capture.png"))
            if (-not $pen -or -not $box -or -not $number -or -not $filled) {
                throw "Capture lost annotations. Pen=$pen Rectangle=$box NumberMarker=$number FillKey=$FillKey Fill=$paint"
            }
        } finally { $image.Dispose() }
    } finally {
        if ($hwnd -ne [IntPtr]::Zero -and [StohsVerifyNative]::IsWindowVisible($hwnd)) {
            [void][StohsVerifyNative]::PostMessage($hwnd, 0x100, [IntPtr]0x1B, [IntPtr]::Zero)
        }
        $fixture.Dispose()
    }
}

function Test-RegionShortcutSettings($mainWin) {
    $combo = [System.Windows.Automation.ControlType]::ComboBox
    foreach ($target in @('Task settings', 'Region capture', 'Drawing shortcuts', 'Fill', 'D', 'Done')) {
        $controlType = if ($target -eq 'Fill') { $combo } else { $null }
        $clicked = $false
        for ($attempt = 0; $attempt -lt 28 -and -not $clicked; $attempt++) {
            $clicked = Click-OwnedUiaControl $mainWin $target $controlType
            if (-not $clicked) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $clicked) {
            Dump-UiaDescendants $mainWin (Join-Path $OutDir 'region-shortcut-settings-uia.txt')
            throw "Could not activate drawing shortcut control $target"
        }
        if ($target -eq 'D') {
            Start-Sleep -Milliseconds 150
            [void][StohsVerifyNative]::SaveWindowPng(
                [IntPtr]$mainWin.Current.NativeWindowHandle, (Join-Path $OutDir 'region-shortcut-settings.png'))
        }
    }
    $path = Join-Path $WorkRoot 'Stohs-Rust/ApplicationConfig.json'
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        $config = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json
        if ($config.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.DrawingShortcuts.Fill -eq 'D') { return }
        Start-Sleep -Milliseconds 100
    }
    throw 'The reassigned Fill shortcut was not saved to the portable profile'
}

function Read-EditorClipboardImage($Editor, [switch]$ExpectPng) {
    $sequence = Set-SentinelClipboard 23 17
    if (-not (Invoke-UiaByName $Editor 'Copy image')) { throw 'Editor Copy image was unavailable' }
    for ($attempt = 0; $attempt -lt 40; $attempt++) {
        if ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $sequence) {
            if ($ExpectPng) {
                $data = [System.Windows.Forms.Clipboard]::GetData('PNG')
                if ($data -is [IO.Stream]) {
                    try {
                        $png = [Drawing.Bitmap]::new($data)
                        try { return $png.Clone() } finally { $png.Dispose() }
                    } finally { $data.Dispose() }
                }
                throw 'The clipboard did not expose the required PNG with alpha'
            }
            $image = [System.Windows.Forms.Clipboard]::GetImage()
            if ($image) { return $image }
        }
        Start-Sleep -Milliseconds 100
    }
    throw 'Editor did not write an image to the clipboard'
}

function Undo-EditorEditAndClose($Editor) {
    $undo = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, 'Undo')
    $tree = [System.Windows.Automation.TreeScope]::Descendants
    if (-not (Invoke-UiaByName $Editor 'Undo')) { throw 'The editor did not offer Undo' }
    $settled = $false
    for ($attempt = 0; $attempt -lt 30 -and -not $settled; $attempt++) {
        $control = $Editor.FindFirst($tree, $undo)
        $settled = $control -and -not $control.Current.IsEnabled
        if (-not $settled) { Start-Sleep -Milliseconds 100 }
    }
    if (-not $settled) { throw 'Undo did not clear the pending edit' }
    $handle = [IntPtr]$Editor.Current.NativeWindowHandle
    if (-not [StohsVerifyNative]::PostMessage($handle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'The editor rejected Close' }
    for ($attempt = 0; $attempt -lt 50 -and [StohsVerifyNative]::IsWindowVisible($handle); $attempt++) {
        Start-Sleep -Milliseconds 100
    }
    if ([StohsVerifyNative]::IsWindowVisible($handle)) { throw 'The editor stayed open after Undo and Close' }
}

function Write-SoakSample($Proc, [string]$Phase, [int]$Elapsed, [int]$Cycle, [string]$Path) {
    $m = Get-MetricsSnapshot $Proc
    [pscustomobject]@{
        Phase = $Phase
        TimeUtc = [DateTime]::UtcNow.ToString('o')
        ElapsedSeconds = $Elapsed
        Cycle = $Cycle
        WorkingSetMB = $m.WorkingSetMB
        PrivateMB = $m.PrivateMB
        Handles = $m.Handles
        GdiObjects = $m.GdiObjects
        UserObjects = $m.UserObjects
        CpuTotalMs = $m.CpuTotalMs
    } | Export-Csv -LiteralPath $Path -Append -NoTypeInformation -Encoding UTF8
}

function Invoke-DesktopSoakLoad([int]$ClientPid, [int]$ElapsedOffset) {
    $process = Get-Process -Id $ClientPid
    if ($process.Path -ne $stagedExe) { throw 'The live soak process does not match the staged executable.' }
    $source = Join-Path $WorkRoot 'selected image.png'
    $path = Join-Path $OutDir 'desktop-soak.csv'
    $load = [Diagnostics.Stopwatch]::StartNew()
    for ($cycle = 1; $cycle -le 200; $cycle++) {
        $due = 36 * ($cycle - 1)
        while ($load.Elapsed.TotalSeconds -lt $due) {
            Start-Sleep -Milliseconds ([int][Math]::Max(0, [Math]::Ceiling([Math]::Min(60000, 1000 * ($due - $load.Elapsed.TotalSeconds)))))
        }
        $capture = Invoke-RegionCaptureCycle $process.Id "SoakCapture$cycle" $false $false
        if (-not $capture.Closed -or -not $capture.ClipboardChanged -or $capture.ImgSize -ne '301x201') {
            throw "Soak capture $cycle did not return the requested region"
        }
        $cancel = Invoke-RegionCaptureCycle $process.Id "SoakCancel$cycle" $false $true
        if (-not $cancel.Closed -or $cancel.ClipboardChanged) { throw "Soak cancel $cycle did not preserve the clipboard" }
        $request = Start-Process -FilePath $stagedExe -WorkingDirectory $WorkRoot -ArgumentList '-ImageEditor',('"' + $source + '"') -PassThru
        $null = $request.WaitForExit(4000)
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 8000
        if (-not $editor) { throw "Soak editor $cycle did not open" }
        $adjusted = $false
        for ($i = 0; $i -lt 20 -and -not $adjusted; $i++) {
            $adjusted = Click-OwnedUiaControl $editor 'Beautify'
            if (-not $adjusted) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $adjusted) { throw "Soak editor $cycle could not toggle Beautify" }
        $edited = Read-EditorClipboardImage $editor
        try {
            if ($edited.Width -ne 144 -or $edited.Height -ne 128) { throw "Soak editor $cycle did not produce an edited image" }
        } finally { $edited.Dispose() }
        try { Undo-EditorEditAndClose $editor }
        catch { throw "Soak editor $cycle could not undo and close. $($_.Exception.Message)" }
        Write-SoakSample $process 'CaptureEditCancel' ($ElapsedOffset + [int]$load.Elapsed.TotalSeconds) $cycle $path
        if ($cycle % 20 -eq 0) { Write-Host "Soak completed $cycle/200 cycles" }
    }
    while ($load.Elapsed.TotalSeconds -lt 7200) {
        Start-Sleep -Milliseconds ([int][Math]::Max(0, [Math]::Ceiling([Math]::Min(60000, 1000 * (7200 - $load.Elapsed.TotalSeconds)))))
    }
    $load.Stop()
    $main = Find-WindowByPidAndTitle -TargetPid $ClientPid -TitleSubstring $mainTitle -TimeoutMs 8000
    if (-not $main -or -not (Click-OwnedUiaControl $main 'Clear session')) { throw 'Could not release gallery previews after soak' }
    Write-SoakSample $process 'BeforeClientExit' ($ElapsedOffset + [int]$load.Elapsed.TotalSeconds) 200 $path
    [int]$load.Elapsed.TotalSeconds | Set-Content -LiteralPath (Join-Path $WorkRoot 'desktop-soak-load-seconds.txt')
}

if ($SoakClientPid) {
    Invoke-DesktopSoakLoad $SoakClientPid $SoakElapsedOffset
    exit 0
}

$proc = $null
$startupColdHwndMs = -1
$startupColdLogMs = $null
$startupColdUiaMs = -1
$startupWarmHwndMs = -1
$startupWarmUiaMs = -1
$overlayColdMs = -1
$copy1Ms = $copy2Ms = $copy3Ms = -1
$overlayCancelMs = -1
$overlayWarm2Ms = -1
$overlayWarm3Ms = -1
$idleMetrics = $null
$idleCpuPct = 0.0
$cycle3Metrics = $null
$capture1Size = ""
$capture2Size = ""
$capture3Size = ""

try {
    # 1. Cold Startup Measurement
    $cold = Launch-StohsAndWaitReady @()
    $proc = $cold.Process
    $mainWin = $cold.Window
    $mainHwnd = $cold.Hwnd
    $startupColdHwndMs = $cold.HwndMs
    $startupColdUiaMs = $cold.UiaMs

    Add-Check "ColdStartup" "PASS" ("HWND ready in {0} ms; UIA ready in {1} ms ({2} descendants)" -f $startupColdHwndMs, $startupColdUiaMs, $cold.Descendants.Count)
    if ($UseExtractedPackage) {
        $actualExe = (Get-Item -LiteralPath $proc.MainModule.FileName).FullName
        $freshProfile = Test-Path -LiteralPath (Join-Path $WorkRoot 'Stohs-Rust/ApplicationConfig.json') -PathType Leaf
        $matches = $actualExe -eq $stagedExe -and $freshProfile
        Add-Check 'ExtractedPortableFirstLaunch' $(if ($matches) { 'PASS' } else { 'FAIL' }) "Executable=$actualExe, CreatedPortableProfile=$freshProfile"
    }

    # 2. Render & Capture Main Window + UIA Navigation Views (`Task settings`, `About`)
    Start-Sleep -Milliseconds 300
    $mainPng = Join-Path $OutDir 'main-window.png'
    $savedMain = [StohsVerifyNative]::SaveWindowPng($mainHwnd, $mainPng)
    Add-Check "MainWindowScreenshot" ($(if ($savedMain) { "PASS" } else { "WARN" })) $mainPng

    $treePath = Join-Path $OutDir 'uia-tree.txt'
    Dump-UiaDescendants $mainWin $treePath

    $allNames = @()
    foreach ($el in $cold.Descendants) {
        try {
            $n = [string]$el.Current.Name
            if ($n) { $allNames += $n }
        } catch {}
    }

    $expectedNav = @(
        'Capture',
        'After capture tasks',
        'Tools',
        'History',
        'Screenshots folder',
        'Application settings',
        'Task settings',
        'Hotkey settings',
        'About'
    )
    $missingNav = @()
    foreach ($nav in $expectedNav) {
        if (-not ($allNames -contains $nav)) { $missingNav += $nav }
    }
    if ($missingNav.Count -eq 0) {
        Add-Check "UiaNavItems" "PASS" "All 9 expected navigation items found via UIA"
    } else {
        $st = if ($FailOnUiaMissing) { "FAIL" } else { "WARN" }
        Add-Check "UiaNavItems" $st ("Missing UIA names: {0} (found {1} named nodes)" -f ($missingNav -join ', '), $allNames.Count)
    }

    $forbiddenNames = @('Fullscreen', 'Active window', 'Capture fullscreen', 'Capture active window', 'Destination settings')
    $foundForbidden = @()
    foreach ($fb in $forbiddenNames) {
        if ($allNames -contains $fb) { $foundForbidden += $fb }
    }
    if ($foundForbidden.Count -eq 0) {
        Add-Check "UiaRemovedItemsAbsent" "PASS" "No removed capture/upload nav items present in UIA"
    } else {
        Add-Check "UiaRemovedItemsAbsent" "FAIL" ("Unexpected removed UIA names: {0}" -f ($foundForbidden -join ', '))
    }

    $invTask = Invoke-UiaByName $mainWin 'Task settings'
    Start-Sleep -Milliseconds 300
    $taskPng = Join-Path $OutDir 'task-settings.png'
    $savedTask = [StohsVerifyNative]::SaveWindowPng($mainHwnd, $taskPng)
    Add-Check "UiaNavigateTaskSettings" ($(if ($invTask -and $savedTask) { "PASS" } else { "FAIL" })) ("Invoked={0}, Screenshot={1}" -f $invTask, $savedTask)

    $invAbout = Invoke-UiaByName $mainWin 'About'
    Start-Sleep -Milliseconds 300
    $aboutPng = Join-Path $OutDir 'about.png'
    $savedAbout = [StohsVerifyNative]::SaveWindowPng($mainHwnd, $aboutPng)
    Add-Check "UiaNavigateAbout" ($(if ($invAbout -and $savedAbout) { "PASS" } else { "FAIL" })) ("Invoked={0}, Screenshot={1}" -f $invAbout, $savedAbout)

    [void](Invoke-UiaByName $mainWin 'Capture')
    Start-Sleep -Milliseconds 250

    # 3. Idle Footprint (3s settle + 2s CPU window)
    Start-Sleep -Seconds 3
    $m1 = Get-MetricsSnapshot $proc
    $cpuSw = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds 2
    $idleMetrics = Get-MetricsSnapshot $proc
    $wallMs = [Math]::Max(1.0, $cpuSw.Elapsed.TotalMilliseconds)
    $cpuDeltaMs = [Math]::Max(0.0, ($idleMetrics.CpuTotalMs - $m1.CpuTotalMs))
    $idleCpuPct = [Math]::Round(($cpuDeltaMs / ($wallMs * [Environment]::ProcessorCount)) * 100.0, 2)
    Add-Check "IdleFootprint" "PASS" ("WS={0}MB Priv={1}MB Handles={2} GDI={3} USER={4} IdleCPU={5}%" -f $idleMetrics.WorkingSetMB, $idleMetrics.PrivateMB, $idleMetrics.Handles, $idleMetrics.GdiObjects, $idleMetrics.UserObjects, $idleCpuPct)

    # 4. Region Capture Cold + Cancel + Warm Reuse (3 capture cycles)
    $screenshotsDir = Join-Path $WorkRoot 'Stohs-Rust\Screenshots'
    $initialPngCount = if (Test-Path $screenshotsDir) { (Get-ChildItem $screenshotsDir -Filter '*.png' -Recurse).Count } else { 0 }

    $r1 = Invoke-RegionCaptureCycle -MainPid $proc.Id -Label 'Cycle1-Cold' -CaptureOverlayPng $true -CancelWithEsc $false -MeasureCopy
    $overlayColdMs = $r1.OverlayMs
    $capture1Size = $r1.ImgSize
    $copy1Ms = $r1.CopyMs
    Test-CopySample $r1 1 'Cold'

    Start-Sleep -Milliseconds 250
    $rEsc = Invoke-RegionCaptureCycle -MainPid $proc.Id -Label 'CancelEsc' -CaptureOverlayPng $false -CancelWithEsc $true
    $overlayCancelMs = $rEsc.OverlayMs
    if ($rEsc.Closed -and -not $rEsc.ClipboardChanged) {
        Add-Check "RegionCaptureCancelEsc" "PASS" ("Warm overlay {0} ms, Escape closed overlay cleanly without mutating clipboard" -f $rEsc.OverlayMs)
    } else {
        Add-Check "RegionCaptureCancelEsc" "FAIL" ("Closed={0}, ClipboardChanged={1}" -f $rEsc.Closed, $rEsc.ClipboardChanged)
    }

    Start-Sleep -Milliseconds 250
    $r2 = Invoke-RegionCaptureCycle -MainPid $proc.Id -Label 'Cycle2-Warm' -CaptureOverlayPng $false -CancelWithEsc $false -MeasureCopy
    $overlayWarm2Ms = $r2.OverlayMs
    $capture2Size = $r2.ImgSize
    $copy2Ms = $r2.CopyMs
    Test-CopySample $r2 2 'Warm'

    Start-Sleep -Milliseconds 250
    $r3 = Invoke-RegionCaptureCycle -MainPid $proc.Id -Label 'Cycle3-Warm' -CaptureOverlayPng $false -CancelWithEsc $false -MeasureCopy
    $overlayWarm3Ms = $r3.OverlayMs
    $capture3Size = $r3.ImgSize
    $copy3Ms = $r3.CopyMs
    Test-CopySample $r3 3 'Warm'

    $finalPngCount = 0
    for ($attempt = 0; $attempt -lt 40; $attempt++) {
        $finalPngCount = @(Get-ChildItem -LiteralPath $screenshotsDir -Filter '*.png' -File -Recurse -ErrorAction SilentlyContinue).Count
        if (($finalPngCount - $initialPngCount) -ge 3) { break }
        Start-Sleep -Milliseconds 100
    }
    $deltaPng = $finalPngCount - $initialPngCount
    Add-Check "SavedPngCount" ($(if ($deltaPng -eq 3) { "PASS" } else { "FAIL" })) ("Created {0} PNG file(s) in {1}" -f $deltaPng, $screenshotsDir)

    # 5. Cycle-3 Idle Settle Footprint (3s)
    Start-Sleep -Seconds 3
    $cycle3Metrics = Get-MetricsSnapshot $proc
    Add-Check "Cycle3SettleFootprint" "PASS" ("WS={0}MB Priv={1}MB Handles={2} GDI={3} USER={4}" -f $cycle3Metrics.WorkingSetMB, $cycle3Metrics.PrivateMB, $cycle3Metrics.Handles, $cycle3Metrics.GdiObjects, $cycle3Metrics.UserObjects)

    try {
        Test-RegionMarkup $proc.Id
        Add-Check 'RegionMarkup' 'PASS' 'Interrupted drags preserved the selected region and annotations, Alt+arrows resized it, and R captured it'
    } catch {
        Add-Check 'RegionMarkup' 'FAIL' $_.Exception.Message
    }
    try {
        Test-RegionShortcutSettings $mainWin
        Test-RegionMarkup $proc.Id 'D' 'region-markup-rebound' -DrawFirst
        Add-Check 'RegionMarkupShortcutSettings' 'PASS' 'Fill used the saved D shortcut and a drag captured immediately after drawing and pressing R with Hold enabled'
    } catch {
        Add-Check 'RegionMarkupShortcutSettings' 'FAIL' $_.Exception.Message
    }

    # 6. A sandbox session cannot reach the running portable profile or Documents.
    if ($env:GITHUB_ACTIONS -eq 'true') {
        function Get-IsolationSnapshot {
            $paths = @(
                (Join-Path $WorkRoot 'Stohs'),
                (Join-Path $WorkRoot 'Stohs-Rust'),
                (Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Stohs')
            )
            $entries = foreach ($path in $paths) {
                "Exists=$(Test-Path -LiteralPath $path),Path=$path"
                if (Test-Path -LiteralPath $path) {
                    Get-ChildItem -LiteralPath $path -File -Recurse | Sort-Object FullName | ForEach-Object {
                        $share = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
                        $stream = [IO.File]::Open($_.FullName, [IO.FileMode]::Open, [IO.FileAccess]::Read, $share)
                        try {
                            "{0} {1}" -f $_.FullName, (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
                        } finally {
                            $stream.Dispose()
                        }
                    }
                }
            }
            $key = Get-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
            if ($key) { $entries += 'Run=' + $key.GetValue('Stohs') }
            return $entries -join [Environment]::NewLine
        }

        $legacyProfile = New-Item -ItemType Directory -Path (Join-Path $WorkRoot 'Stohs')
        Set-Content -LiteralPath (Join-Path $legacyProfile.FullName 'ApplicationConfig.json') -Value '{"TestMarker":"CSharp"}'
        $before = Get-IsolationSnapshot
        $sandbox = $null
        $sandboxCheck = 'FAIL'
        $sandboxDetail = 'Sandbox did not launch'
        try {
            $sandbox = Start-Process -FilePath $stagedExe -ArgumentList '-sandbox' -WorkingDirectory $WorkRoot -PassThru
            $sandboxWindow = Find-WindowByPidAndTitle -TargetPid $sandbox.Id -TitleSubstring 'Stohs' -TimeoutMs 8000
            $exitSandbox = Start-Process -FilePath $stagedExe -ArgumentList '-sandbox','-ExitStohs' -WorkingDirectory $WorkRoot -PassThru
            $exitReturned = $exitSandbox.WaitForExit(5000) -and $exitSandbox.ExitCode -eq 0
            $sandboxClosed = $null -ne $sandboxWindow -and $sandbox.CloseMainWindow() -and $sandbox.WaitForExit(5000)
            $unchanged = $before -ceq (Get-IsolationSnapshot)
            $sandboxDetail = "DistinctWindow=$($null -ne $sandboxWindow) SandboxClosed=$sandboxClosed NormalStillRunning=$(-not $proc.HasExited) FingerprintsMatch=$unchanged SandboxExitReturned=$exitReturned"
            if ($sandboxClosed -and $exitReturned -and -not $proc.HasExited -and $unchanged) {
                $sandboxCheck = 'PASS'
            }
        } finally {
            if ($sandbox -and -not $sandbox.HasExited) { $sandbox.Kill() }
            Add-Check 'ProfileSandboxIsolation' $sandboxCheck $sandboxDetail
        }
    }

    # 7. Clean Shutdown via -ExitStohs
    $exitedCold = Stop-StohsInstance $proc
    Add-Check "CleanExit" ($(if ($exitedCold) { "PASS" } else { "FAIL" })) ("WaitForExit={0}" -f $exitedCold)
    $proc = $null

    # 7. After-Capture Copy/Save/Restart E2E Regression Matrix + Warm Startup Benchmark
    $appCfgPath = Join-Path $WorkRoot 'Stohs-Rust\ApplicationConfig.json'
    function Set-AfterCaptureJobConfig([string]$JobStr) {
        $json = Get-Content -Path $appCfgPath -Raw | ConvertFrom-Json
        $json.DefaultTaskSettings.AfterCaptureJob = $JobStr
        $json | ConvertTo-Json -Depth 12 | Out-File -FilePath $appCfgPath -Encoding utf8
    }

    $matrixCases = @(
        @{ Id = 'MatrixCase1_SaveOnly';     Job = 'SaveImageToFile';                        ExpectCopy = $false; ExpectSave = $true; MeasureWarm = $true  },
        @{ Id = 'MatrixCase5_RestartPersists'; Job = $null;                                 ExpectCopy = $false; ExpectSave = $true; MeasureWarm = $false },
        @{ Id = 'MatrixCase2_CopyOnly';     Job = 'CopyImageToClipboard';                   ExpectCopy = $true;  ExpectSave = $false; MeasureWarm = $false },
        @{ Id = 'MatrixCase3_None';         Job = 'None';                                   ExpectCopy = $false; ExpectSave = $false; MeasureWarm = $false },
        @{ Id = 'MatrixCase4_CopyAndSave';  Job = 'CopyImageToClipboard, SaveImageToFile';  ExpectCopy = $true;  ExpectSave = $true; MeasureWarm = $false }
    )

    foreach ($mc in $matrixCases) {
        if ($null -ne $mc.Job) {
            Set-AfterCaptureJobConfig $mc.Job
        }
        $inst = Launch-StohsAndWaitReady @('-NoHotkeys')
        $proc = $inst.Process
        if ($mc.MeasureWarm) {
            $startupWarmHwndMs = $inst.HwndMs
            $startupWarmUiaMs = $inst.UiaMs
            Add-Check "WarmStartup" "PASS" ("HWND ready in {0} ms; UIA ready in {1} ms" -f $startupWarmHwndMs, $startupWarmUiaMs)
        }

        [void](Set-SentinelClipboard)
        $beforeCnt = if (Test-Path $screenshotsDir) { (Get-ChildItem $screenshotsDir -Filter '*.png' -Recurse).Count } else { 0 }
        $mr = Invoke-RegionCaptureCycle -MainPid $proc.Id -Label $mc.Id -CaptureOverlayPng $false -CancelWithEsc $false
        $afterCnt = if (Test-Path $screenshotsDir) { (Get-ChildItem $screenshotsDir -Filter '*.png' -Recurse).Count } else { 0 }
        $pngDelta = $afterCnt - $beforeCnt

        $copyOk = ($mr.ClipboardChanged -eq $mc.ExpectCopy)
        $expectedDelta = if ($mc.ExpectSave) { 1 } else { 0 }
        $saveOk = ($pngDelta -eq $expectedDelta)
        $exitedM = Stop-StohsInstance $proc
        $proc = $null

        $status = if ($mr.Closed -and $copyOk -and $saveOk -and $exitedM) { "PASS" } else { "FAIL" }
        Add-Check $mc.Id $status ("Closed={0} ClipboardChanged={1}(expect {2}) NewPngs={3}(expect {4}) CleanExit={5}" -f $mr.Closed, $mr.ClipboardChanged, $mc.ExpectCopy, $pngDelta, $expectedDelta, $exitedM)
    }
}
catch {
    Add-Check 'DesktopSmoke' 'FAIL' $_.Exception.Message
}
finally {
    if ($null -ne $proc -and -not $proc.HasExited) {
        try { $proc.Kill() } catch {}
    }

    $logSrc = Join-Path $WorkRoot 'Stohs-Rust\Logs'
    $logDst = Join-Path $OutDir 'logs'
    if (Test-Path $logSrc) {
        New-Item -ItemType Directory -Force -Path $logDst | Out-Null
        Copy-Item -Path (Join-Path $logSrc '*') -Destination $logDst -Force -ErrorAction SilentlyContinue
        $logText = (Get-ChildItem $logDst -Filter '*.txt' | ForEach-Object { Get-Content $_.FullName -Raw }) -join "`n"
        # Extracted packages start without a profile. Only the first launch
        # belongs to the cold sample; later launches exercise the copy matrix.
        if ($UseExtractedPackage) {
            $firstLog = Get-ChildItem -LiteralPath $logSrc -Filter 'Stohs-Log-*.txt' |
                Sort-Object Name | Select-Object -First 1
            $timing = if ($firstLog) {
                Select-String -LiteralPath $firstLog.FullName -Pattern 'Startup timing: config\+sqlite=(\d+)ms, window_create=(\d+)ms, shown=(\d+)ms' |
                    Select-Object -First 1
            }
            if ($timing) {
                $values = $timing.Matches[0].Groups
                $startupColdLogMs = [int]$values[3].Value
                Write-Host ("Cold startup from app entry (cumulative ms): config={0}, window={1}, shown={2}" -f $values[1].Value, $values[2].Value, $startupColdLogMs)
            }
        }
        if ($logText -match 'Job: RectangleRegion') {
            Add-Check "LogHotkeyVerify" "PASS" "Log contains hotkey registration evidence (`Job: RectangleRegion`)"
        } else {
            Add-Check "LogHotkeyVerify" "FAIL" "Hotkey registration entry (`Job: RectangleRegion`) missing in log"
        }
    }
}

function Test-ProfileRoundTrip {
    $importRoot = Join-Path $WorkRoot 'legacy-import-fixture'
    $legacyRoot = Join-Path $importRoot 'Stohs'
    New-Item -ItemType Directory -Path $legacyRoot -Force | Out-Null
    $importExe = Join-Path $importRoot 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $importExe
    New-Item -ItemType File -Path (Join-Path $importRoot 'Portable') | Out-Null
    $legacyCfg = Join-Path $legacyRoot 'ApplicationConfig.json'
    Set-Content -LiteralPath $legacyCfg -Encoding UTF8 -Value '{"AutoCheckUpdate":false,"UseCustomScreenshotsPath":true,"CustomScreenshotsPath":"Original","DefaultTaskSettings":{"TaskbarProgressEnabled":false}}'
    $historyJson = Join-Path $legacyRoot 'History.json'
    $records = @('{"Id":7,"FileName":"fake.png","FilePath":"C:/fixtures/fake.png","Tags":{"Favorite":null}}')
    $records += 8..1006 | ForEach-Object {
        '{"Id":' + $_ + ',"FileName":"capture-' + $_ + '.png","FilePath":"C:/fixtures/other.png"}'
    }
    Set-Content -LiteralPath $historyJson -Encoding UTF8 -Value ($records -join (',' + [Environment]::NewLine))
    $originalCfgHash = (Get-FileHash -LiteralPath $legacyCfg).Hash
    $originalHistoryHash = (Get-FileHash -LiteralPath $historyJson).Hash
    $import = Start-Process -FilePath $importExe -ArgumentList '-ImportLegacyProfile' -WorkingDirectory $importRoot -PassThru
    $imported = $import.WaitForExit(15000) -and $import.ExitCode -eq 0
    $targetCfg = Join-Path $importRoot 'Stohs-Rust\ApplicationConfig.json'
    $targetHistory = Join-Path $importRoot 'Stohs-Rust\History.db'
    $verified = $false
    if ($imported -and (Test-Path -LiteralPath $targetCfg) -and (Test-Path -LiteralPath $targetHistory)) {
        $raw = Get-Content -LiteralPath $targetCfg -Raw | ConvertFrom-Json
        $verified = $raw.AutoCheckUpdate -eq $false -and
            $raw.DefaultTaskSettings.TaskbarProgressEnabled -eq $false -and
            $raw.UseCustomScreenshotsPath -eq $false -and
            $originalCfgHash -eq (Get-FileHash -LiteralPath $legacyCfg).Hash -and
            $originalHistoryHash -eq (Get-FileHash -LiteralPath $historyJson).Hash
    }
    if (-not $import.HasExited) { $import.Kill() }
    $status = if ($verified) { 'PASS' } else { 'FAIL' }
    Add-Check 'LegacyProfileFirstImport' $status "ImportExitedSuccessfully=$imported RawFieldsAndSourceVerified=$verified"

    if ($verified) {
        $archive = Join-Path $importRoot 'test backup.sxb'
        $export = Start-Process -FilePath $importExe -ArgumentList '-ExportBackup', ('"' + $archive + '"') -WorkingDirectory $importRoot -PassThru
        $exported = $export.WaitForExit(15000) -and $export.ExitCode -eq 0 -and (Test-Path -LiteralPath $archive)
        if (-not $export.HasExited) { $export.Kill() }
        $restored = $false
        if ($exported) {
            $restoreRoot = Join-Path $WorkRoot 'legacy-backup-restore'
            New-Item -ItemType Directory -Path $restoreRoot | Out-Null
            $restoreExe = Join-Path $restoreRoot 'Stohs.exe'
            Copy-Item -LiteralPath $stagedExe -Destination $restoreExe
            New-Item -ItemType File -Path (Join-Path $restoreRoot 'Portable') | Out-Null
            $restore = Start-Process -FilePath $restoreExe -ArgumentList '-ImportBackup', ('"' + $archive + '"') -WorkingDirectory $restoreRoot -PassThru
            $restored = $restore.WaitForExit(15000) -and $restore.ExitCode -eq 0 -and
                (Test-Path -LiteralPath (Join-Path $restoreRoot 'Stohs-Rust\History.db'))
            if (-not $restore.HasExited) { $restore.Kill() }
        }
        $status = if ($exported -and $restored) { 'PASS' } else { 'FAIL' }
        Add-Check 'SxbBackupRoundTrip' $status "Exported=$exported Restored=$restored"
        if ($restored) {
            Test-ImportedHistorySearch $restoreExe $restoreRoot
        } else {
            Add-Check 'HistorySearchBeyondFirstPage' 'BLOCKED' 'Backup restore setup failed'
        }
    } else {
        Add-Check 'SxbBackupRoundTrip' 'BLOCKED' 'Legacy profile setup failed'
        Add-Check 'HistorySearchBeyondFirstPage' 'BLOCKED' 'Legacy profile setup failed'
    }
}

function Test-LegacySqliteWal {
    $python = Get-Command python.exe -ErrorAction SilentlyContinue
    if (-not $python) {
        Add-Check 'LegacySqliteWal' 'BLOCKED' 'The independent SQLite fixture tool is unavailable'
        return
    }
    $stage = Join-Path $WorkRoot 'LegacySqliteWal'
    $legacy = New-Item -ItemType Directory -Path (Join-Path $stage 'Stohs') -Force
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $source = Join-Path $legacy.FullName 'History.db'
    $live = Join-Path $stage 'writer.db'
    @'
from pathlib import Path
from shutil import copyfile
import sqlite3
import sys

live, source = map(Path, sys.argv[1:])
db = sqlite3.connect(live)
assert db.execute("PRAGMA journal_mode=WAL").fetchone() == ("wal",)
db.execute("PRAGMA wal_autocheckpoint=0")
db.execute("""CREATE TABLE History (
    Id INTEGER PRIMARY KEY AUTOINCREMENT, FileName TEXT, FilePath TEXT,
    DateTime TEXT, Type TEXT, Host TEXT, URL TEXT, ThumbnailURL TEXT,
    DeletionURL TEXT, ShortenedURL TEXT, Tags TEXT
)""")
db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
db.execute("INSERT INTO History (Id, FileName, FilePath, DateTime, Type, Tags) VALUES (?,?,?,?,?,?)",
    (42, "anh-\u1ec7.png", "C:/fixture/anh-\u1ec7.png", "2024-11-03T01:30:00-04:00", "Image", '{"Favorite":null}'))
db.commit()
copyfile(live, source)
copyfile(str(live) + "-wal", str(source) + "-wal")
db.close()
baseline = sqlite3.connect(source.resolve().as_uri() + "?immutable=1", uri=True)
assert baseline.execute("SELECT count(*) FROM History").fetchone() == (0,)
baseline.close()
'@ | & $python.Source - $live $source
    if ($LASTEXITCODE -ne 0) { throw 'The independent SQLite writer could not create a WAL-only record' }
    $before = (Get-FileHash -LiteralPath $source).Hash
    $walBefore = (Get-FileHash -LiteralPath "$source-wal").Hash
    $target = Join-Path $stage 'Stohs-Rust'
    $writer = [IO.File]::Open($source, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::ReadWrite)
    try {
        $import = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ImportLegacyProfile' -PassThru
        $exited = $import.WaitForExit(8000)
        if (-not $exited) { $import.Kill() }
        $rejected = $exited -and $import.ExitCode -ne 0 -and -not (Test-Path -LiteralPath $target)
        Add-Check 'LegacySqliteActiveWriterRejected' $(if ($rejected) { 'PASS' } else { 'FAIL' }) "ImportRejectedWithoutTarget=$rejected"
        if (-not $rejected) { return }
    } finally { $writer.Dispose() }

    $import = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ImportLegacyProfile' -PassThru
    if (-not $import.WaitForExit(10000)) { $import.Kill(); throw 'The WAL fixture import did not complete' }
    $database = Join-Path $target 'History.db'
    if ($import.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $database)) { throw "WAL import exited with $($import.ExitCode)" }
    @'
from pathlib import Path
import json
import sqlite3
import sys

db = sqlite3.connect(Path(sys.argv[1]).resolve().as_uri() + "?mode=ro", uri=True)
assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
rows = db.execute("SELECT Id, FileName, FilePath, DateTime, Type, Tags FROM History").fetchall()
expected = (42, "anh-\u1ec7.png", "C:/fixture/anh-\u1ec7.png", "2024-11-03T01:30:00-04:00", "Image", '{"Favorite":null}')
assert rows == [expected], rows
assert db.execute("SELECT seq FROM sqlite_sequence WHERE name='History'").fetchone() == (42,)
print(json.dumps({"Rows": rows, "Sequence": 42, "Integrity": "ok"}))
'@ | & $python.Source - $database | Set-Content -LiteralPath (Join-Path $OutDir 'legacy-wal-verdict.json') -Encoding Ascii
    $verified = $LASTEXITCODE -eq 0
    $untouched = (Get-FileHash -LiteralPath $source).Hash -eq $before -and
        (Get-FileHash -LiteralPath "$source-wal").Hash -eq $walBefore
    Add-Check 'LegacySqliteWal' $(if ($verified -and $untouched) { 'PASS' } else { 'FAIL' }) "WalOnlyRowAndSequence=$verified, SourceDbAndWalUnchanged=$untouched"
}

function Test-ImportedHistorySearch([string]$RestoreExe, [string]$RestoreRoot) {
    $process = Start-Process -FilePath $RestoreExe -ArgumentList '-NoHotkeys' -WorkingDirectory $RestoreRoot -PassThru
    $status = 'BLOCKED'
    $detail = 'Could not reach the search field in the History panel'
    try {
        $window = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 12000
        if ($window) {
            $handle = [IntPtr]$window.Current.NativeWindowHandle
            [StohsVerifyNative]::SetForegroundWindow($handle) | Out-Null
            $edit = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Edit)
            $row = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty, '* fake.png')
            $tree = [System.Windows.Automation.TreeScope]::Descendants
            $input = $null
            for ($attempt = 0; $attempt -lt 40 -and $null -eq $input; $attempt++) {
                if (Invoke-UiaByName $window 'History') {
                    $input = $window.FindFirst($tree, $edit)
                }
                if (-not $input) { Start-Sleep -Milliseconds 100 }
            }
            if ($input) {
                [object]$valuePattern = $null
                if ($input.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$valuePattern)) {
                    $valuePattern.SetValue('fake.png')
                } else {
                    $input.SetFocus()
                    [System.Windows.Forms.SendKeys]::SendWait('fake.png')
                }
                $status = 'FAIL'
                $detail = 'The oldest row did not appear after searching the 1000-row fixture'
                for ($attempt = 0; $attempt -lt 40; $attempt++) {
                    if ($window.FindFirst($tree, $row)) {
                        $status = 'PASS'
                        $detail = 'The executable displayed the matching oldest favorite'
                        [StohsVerifyNative]::SaveWindowPng($handle, (Join-Path $OutDir 'history-search.png')) | Out-Null
                        break
                    }
                    Start-Sleep -Milliseconds 100
                }
            }
        }
    } finally {
        if (-not $process.HasExited) {
            $exit = Start-Process -FilePath $RestoreExe -ArgumentList '-ExitStohs' -WorkingDirectory $RestoreRoot -PassThru
            $null = $exit.WaitForExit(3000)
            if (-not $process.WaitForExit(5000)) { $process.Kill() }
        }
        Add-Check 'HistorySearchBeyondFirstPage' $status $detail
    }
}

function Test-EditorSource {
    foreach ($format in @('Png', 'Jpeg', 'Missing')) {
        $path = Join-Path $WorkRoot ("selected image." + $format.ToLowerInvariant())
        if ($format -ne 'Missing') {
            $fixture = New-Object System.Drawing.Bitmap 64, 48
            $graphics = [System.Drawing.Graphics]::FromImage($fixture)
            try {
                $graphics.Clear([System.Drawing.Color]::DarkSlateGray)
                $graphics.FillRectangle([System.Drawing.Brushes]::DeepSkyBlue, 8, 8, 30, 20)
                $encoding = if ($format -eq 'Png') { [System.Drawing.Imaging.ImageFormat]::Png } else { [System.Drawing.Imaging.ImageFormat]::Jpeg }
                $fixture.Save($path, $encoding)
            } finally {
                $graphics.Dispose()
                $fixture.Dispose()
            }
        }
        $sentinel = Set-SentinelClipboard 23 17
        $editorArgs = @('-Sandbox', '-ImageEditor', ('"' + $path + '"'))
        $process = Start-Process -FilePath $stagedExe -ArgumentList $editorArgs -WorkingDirectory $WorkRoot -PassThru
        $passed = $false
        $detail = 'Could not verify the editor and clipboard outcome'
        try {
            if ($format -eq 'Missing') {
                $errorWindow = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Could not open image' -TimeoutMs 8000
                $passed = $null -ne $errorWindow -and $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
                $detail = "FileErrorVisible=$($null -ne $errorWindow) SentinelUnchanged=$($sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber())"
            } else {
                $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 8000
                if ($editor) {
                    $handle = [IntPtr]$editor.Current.NativeWindowHandle
                    $bounds = New-Object StohsVerifyNative+RECT
                    $work = [Windows.Forms.Screen]::FromHandle($handle).WorkingArea
                    $insideWorkArea = [StohsVerifyNative]::GetWindowRect($handle, [ref]$bounds) -and
                        $bounds.Left -ge $work.Left -and $bounds.Right -le $work.Right -and
                        $bounds.Top -ge $work.Top -and $bounds.Bottom -le $work.Bottom
                    for ($attempt = 0; $attempt -lt 30 -and $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber(); $attempt++) {
                        $null = Invoke-UiaByName $editor 'Copy image'
                        Start-Sleep -Milliseconds 100
                    }
                    $copied = [System.Windows.Forms.Clipboard]::GetImage()
                    if ($copied) {
                        try {
                            $passed = $insideWorkArea -and $copied.Width -eq 64 -and $copied.Height -eq 48
                            $detail = "Clipboard=$($copied.Width)x$($copied.Height), expected 64x48 with a 23x17 sentinel, InsideWorkArea=$insideWorkArea"
                        } finally { $copied.Dispose() }
                    }
                    [StohsVerifyNative]::SaveWindowPng($handle, (Join-Path $OutDir ("editor-source-$format.png"))) | Out-Null
                    if ($passed -and $format -eq 'Png') {
                        if (-not (Click-OwnedUiaControl $editor 'Beautify')) { throw 'Beautify was unavailable' }
                        $modified = Read-EditorClipboardImage $editor
                        try {
                            if ($modified.Width -ne 144 -or $modified.Height -ne 128) { throw 'Beautify did not apply before Undo' }
                        } finally { $modified.Dispose() }
                        Undo-EditorEditAndClose $editor
                        Add-Check 'EditorUndoThenClose' 'PASS' 'Closed the edited document after Undo left no changes'
                    }
                }
            }
        } finally {
            if (-not $process.HasExited) {
                if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(1500)) { $process.Kill() }
            }
            $status = if ($passed) { 'PASS' } else { 'FAIL' }
            Add-Check "EditorSelectedSource$format" $status $detail
        }
    }
}

function Find-OwnedDialog($OwnerWindow, [int]$OwnerPid, [string]$Title) {
    $window = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Window)
    $titleCondition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Title)
    $owner = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $OwnerPid)
    $conditions = [System.Windows.Automation.Condition[]]@($window, $titleCondition, $owner)
    $condition = [System.Windows.Automation.AndCondition]::new($conditions)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.ElapsedMilliseconds -lt 8000) {
        $dialog = $OwnerWindow.FindFirst([System.Windows.Automation.TreeScope]::Children, $condition)
        if (-not $dialog) {
            $dialog = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
                [System.Windows.Automation.TreeScope]::Children, $condition)
        }
        if ($dialog -and [StohsVerifyNative]::IsWindowVisible([IntPtr]$dialog.Current.NativeWindowHandle)) {
            return $dialog
        }
        Start-Sleep -Milliseconds 50
    }
}

function Test-EditorSaveAs {
    $source = Join-Path $WorkRoot 'selected image.png'
    $target = Join-Path $WorkRoot 'saved from editor.png'
    $inputHash = (Get-FileHash -LiteralPath $source).Hash
    $editorRoot = Join-Path $WorkRoot 'editor-save-fixture'
    New-Item -ItemType Directory -Path $editorRoot | Out-Null
    $editorExe = Join-Path $editorRoot 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $editorExe
    New-Item -ItemType File -Path (Join-Path $editorRoot 'Portable') | Out-Null
    $editorArgs = @('-NoHotkeys', '-ImageEditor', ('"' + $source + '"'))
    $process = Start-Process -FilePath $editorExe -ArgumentList $editorArgs -WorkingDirectory $editorRoot -PassThru
    try {
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 10000
        if (-not $editor) { throw 'The editor could not be opened for Save As' }
        $opened = $false
        for ($attempt = 0; $attempt -lt 30 -and -not $opened; $attempt++) {
            $opened = Invoke-UiaByName $editor 'Save as...'
            if (-not $opened) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $opened) { throw 'Save As could not be invoked through UI Automation' }
        $dialog = Find-OwnedDialog $editor $process.Id 'Save image'
        if (-not $dialog) {
            Dump-UiaDescendants $editor (Join-Path $OutDir 'editor-save-as-unresolved.txt')
            throw 'Save As did not open a file dialog'
        }
        Dump-UiaDescendants $dialog (Join-Path $OutDir 'editor-save-as-dialog.txt')
        $dialogHwnd = [IntPtr]$dialog.Current.NativeWindowHandle
        if (-not (Invoke-UiaByName $dialog 'Cancel')) { throw 'Cancel was unavailable in the native dialog' }
        for ($attempt = 0; $attempt -lt 40 -and [StohsVerifyNative]::IsWindowVisible($dialogHwnd); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $cancelled = -not [StohsVerifyNative]::IsWindowVisible($dialogHwnd) -and
            [StohsVerifyNative]::IsWindowVisible([IntPtr]$editor.Current.NativeWindowHandle) -and
            ((Get-FileHash -LiteralPath $source).Hash -eq $inputHash) -and
            (-not (Test-Path -LiteralPath $target))
        $status = if ($cancelled) { 'PASS' } else { 'FAIL' }
        Add-Check 'EditorSaveAsCancel' $status "EditorAndSourcePreserved=$cancelled"

        if (-not (Invoke-UiaByName $editor 'Save as...')) { throw 'The editor could not reopen Save As' }
        $dialog = Find-OwnedDialog $editor $process.Id 'Save image'
        if (-not $dialog) { throw 'The destination dialog did not return for the save attempt' }
        $editType = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Edit)
        $fileName = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'File name:')
        $node = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.AndCondition]::new($editType, $fileName))
        [object]$value = $null
        if (-not $node -or -not $node.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
            Add-Check 'EditorSaveAsCommit' 'BLOCKED' 'The native file name field was unavailable through UI Automation'
            return
        }
        $dialogHwnd = [IntPtr]$dialog.Current.NativeWindowHandle
        [StohsVerifyNative]::SetForegroundWindow($dialogHwnd) | Out-Null
        $node.SetFocus()
        if ([StohsVerifyNative]::GetForegroundWindow() -ne $dialogHwnd) {
            throw 'The owner-scoped file dialog is not foreground'
        }
        [System.Windows.Forms.SendKeys]::SendWait('^a')
        [System.Windows.Forms.Clipboard]::SetText($target)
        [System.Windows.Forms.SendKeys]::SendWait('^v')
        if ($value.Current.Value -ne $target) { throw 'The native file name did not accept the test path' }
        Dump-UiaDescendants $dialog (Join-Path $OutDir 'editor-save-as-commit-input.txt')
        if (-not (Invoke-UiaByName $dialog 'Save')) { throw 'Save was unavailable in the native dialog' }
        for ($attempt = 0; $attempt -lt 40 -and -not (Test-Path -LiteralPath $target); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $targetExists = Test-Path -LiteralPath $target
        $sizeMatches = $false
        if ($targetExists) {
            $written = [System.Drawing.Image]::FromFile($target)
            try { $sizeMatches = $written.Width -eq 64 -and $written.Height -eq 48 }
            finally { $written.Dispose() }
        }
        $editorOpen = [StohsVerifyNative]::IsWindowVisible([IntPtr]$editor.Current.NativeWindowHandle)
        $dialogOpen = [StohsVerifyNative]::IsWindowVisible($dialogHwnd)
        $sourcePreserved = (Get-FileHash -LiteralPath $source).Hash -eq $inputHash
        $committed = $targetExists -and $sizeMatches -and $editorOpen -and -not $dialogOpen -and $sourcePreserved
        if (-not $committed -and $editorOpen) {
            Dump-UiaDescendants $editor (Join-Path $OutDir 'editor-save-commit-unresolved.txt')
        }
        $status = if ($committed) { 'PASS' } else { 'FAIL' }
        Add-Check 'EditorSaveAsCommit' $status "TargetExists=$targetExists, SizeMatches=$sizeMatches, EditorOpen=$editorOpen, DialogOpen=$dialogOpen, SourcePreserved=$sourcePreserved"
    } finally {
        if (-not $process.HasExited) {
            if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(1500)) { $process.Kill() }
        }
    }
}

function Test-EditorInsertImage {
    $stage = Join-Path $WorkRoot 'EditorInsert'
    New-Item -ItemType Directory -Path $stage | Out-Null
    $exe = Join-Path $stage 'Stohs.exe'
    $source = Join-Path $WorkRoot 'selected image.png'
    $overlay = Join-Path $stage 'overlay with alpha.png'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $bitmap = [Drawing.Bitmap]::new(12, 10)
    try {
        $bitmap.SetPixel(2, 2, [Drawing.Color]::FromArgb(128, 126, 42, 12))
        $bitmap.Save($overlay, [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
    $process = Start-Process -FilePath $exe -ArgumentList '-Silent','-NoHotkeys','-ImageEditor',('"' + $source + '"') -WorkingDirectory $stage -PassThru
    try {
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 10000
        if (-not $editor) { throw 'No editor for bitmap insertion' }
        $picked = $false
        for ($attempt = 0; $attempt -lt 35 -and -not $picked; $attempt++) {
            $picked = Click-OwnedUiaControl $editor 'Image (I)'
            if (-not $picked) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $picked) {
            Dump-UiaDescendants $editor (Join-Path $OutDir 'editor-insert-unresolved.txt')
            throw 'The Image tool could not be selected'
        }
        $dialog = Find-OwnedDialog $editor $process.Id 'Open image'
        if (-not $dialog) { throw 'Image tool did not open the native file picker' }
        if (-not (Invoke-UiaByName $dialog 'Cancel')) { throw 'Open dialog cannot be cancelled' }
        $dh = [IntPtr]$dialog.Current.NativeWindowHandle
        for ($attempt = 0; $attempt -lt 35 -and [StohsVerifyNative]::IsWindowVisible($dh); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $base = Read-EditorClipboardImage $editor
        try { $kept = $base.Width -eq 64 -and $base.Height -eq 48 } finally { $base.Dispose() }
        Add-Check 'EditorInsertCancel' $(if ($kept) { 'PASS' } else { 'FAIL' }) "BaseDimensionsPreserved=$kept"
        if (-not (Click-OwnedUiaControl $editor 'Image (I)')) { throw 'Image tool cannot be reopened' }
        $dialog = Find-OwnedDialog $editor $process.Id 'Open image'
        if (-not $dialog) { throw 'Open image picker did not return' }
        $byLabel = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'File name:')
        $editOnly = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
        $pathNode = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.AndCondition]::new($byLabel, $editOnly))
        if (-not $pathNode) { throw 'Open dialog file name unavailable' }
        $dh = [IntPtr]$dialog.Current.NativeWindowHandle
        [StohsVerifyNative]::SetForegroundWindow($dh) | Out-Null
        $pathNode.SetFocus()
        if ([StohsVerifyNative]::GetForegroundWindow() -ne $dh) { throw 'Open dialog lost focus' }
        [System.Windows.Forms.SendKeys]::SendWait('^a')
        [System.Windows.Forms.Clipboard]::SetText($overlay)
        [System.Windows.Forms.SendKeys]::SendWait('^v')
        $value = $pathNode.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        for ($attempt = 0; $attempt -lt 20 -and $value.Current.Value -ne $overlay; $attempt++) {
            Start-Sleep -Milliseconds 50
        }
        if ($value.Current.Value -ne $overlay) {
            Dump-UiaDescendants $dialog (Join-Path $OutDir 'editor-insert-path-failed.txt')
            throw 'The native Open dialog did not accept the fixture path'
        }
        $nativeOk = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty, '1')
        $buttonType = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
        $ok = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.AndCondition]::new($nativeOk, $buttonType))
        if (-not $ok) {
            $openLabel = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty, 'Open')
            $ok = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.AndCondition]::new($openLabel, $buttonType))
        }
        if (-not $ok -or -not $ok.Current.IsEnabled) {
            Dump-UiaDescendants $dialog (Join-Path $OutDir 'editor-insert-open-button.txt')
            throw 'The native picker OK button is unavailable'
        }
        $okRect = $ok.Current.BoundingRectangle
        if (-not [StohsVerifyNative]::ClickOwned($dh, [int]($okRect.X + $okRect.Width / 2), [int]($okRect.Y + $okRect.Height / 2))) {
            throw 'Open dialog could not select the bitmap'
        }
        for ($attempt = 0; $attempt -lt 40 -and [StohsVerifyNative]::IsWindowVisible($dh); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ([StohsVerifyNative]::IsWindowVisible($dh)) {
            Dump-UiaDescendants $dialog (Join-Path $OutDir 'editor-insert-open-failed.txt')
            throw 'The native Open dialog stayed open after selecting the fixture'
        }
        $placed = $false
        for ($attempt = 0; $attempt -lt 40 -and -not $placed; $attempt++) {
            $placed = Click-OwnedUiaControl $editor 'Right'
            if (-not $placed) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $placed) {
            Dump-UiaDescendants $editor (Join-Path $OutDir 'editor-insert-placement-failed.txt')
            [StohsVerifyNative]::SaveWindowPng([IntPtr]$editor.Current.NativeWindowHandle,
                (Join-Path $OutDir 'editor-insert-placement-failed.png')) | Out-Null
            throw 'No placement controls appeared after selecting the PNG'
        }
        $result = Read-EditorClipboardImage $editor -ExpectPng
        try {
            $colored = $result.GetPixel(66, 2)
            $clear = $result.GetPixel(64, 3)
            $passed = $result.Width -eq 76 -and $result.Height -eq 48 -and $colored.A -eq 128 -and
                [Math]::Abs([int]$colored.R - 126) -le 2 -and $clear.A -eq 0
            Add-Check 'EditorInsertTransparentPng' $(if ($passed) { 'PASS' } else { 'FAIL' }) "Output=$($result.Width)x$($result.Height), sample=$colored, transparent=$clear"
            $result.Save((Join-Path $OutDir 'editor-file-insert.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $result.Dispose() }

        $hwnd = [IntPtr]$editor.Current.NativeWindowHandle
        if (-not (Invoke-UiaByName $editor 'Undo')) { throw 'Could not restore the canvas after inserting on the right' }
        $canvasName = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Image canvas')
        foreach ($placement in @('Center', 'Below')) {
            $stream = [IO.MemoryStream]::new([IO.File]::ReadAllBytes($overlay))
            try {
                $data = [System.Windows.Forms.DataObject]::new()
                $data.SetData('PNG', $false, $stream)
                [System.Windows.Forms.Clipboard]::SetDataObject($data, $true)
            } finally { $stream.Dispose() }
            $formats = [System.Windows.Forms.Clipboard]::GetDataObject().GetFormats($false)
            if ('PNG' -notin $formats -or 'DeviceIndependentBitmap' -in $formats) { throw 'Editor paste fixture is not PNG-only' }
            [StohsVerifyNative]::SetForegroundWindow($hwnd) | Out-Null
            $canvas = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $canvasName)
            if (-not $canvas) { throw 'Could not focus the fixture canvas for paste' }
            $rect = $canvas.Current.BoundingRectangle
            if (-not [StohsVerifyNative]::ClickOwned($hwnd, [int]($rect.Left + $rect.Width / 2), [int]($rect.Top + $rect.Height / 2)) -or
                [StohsVerifyNative]::GetForegroundWindow() -ne $hwnd) {
                throw 'Editor did not acquire fixture keyboard focus for paste'
            }
            [System.Windows.Forms.SendKeys]::SendWait('^v')
            $placed = $false
            for ($attempt = 0; $attempt -lt 35 -and -not $placed; $attempt++) {
                $placed = Click-OwnedUiaControl $editor $placement
                if (-not $placed) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $placed) {
                Dump-UiaDescendants $editor (Join-Path $OutDir "editor-paste-$placement-failed.txt")
                throw "PNG-only clipboard paste did not offer $placement"
            }
            $paste = Read-EditorClipboardImage $editor -ExpectPng:($placement -eq 'Below')
            try {
                if ($placement -eq 'Center') {
                    $sample = $paste.GetPixel(28,21)
                    $same = $paste.Width -eq 64 -and $paste.Height -eq 48 -and
                        [Math]::Abs([int]$sample.R - 63) -le 1 -and [Math]::Abs([int]$sample.G - 116) -le 1 -and
                        [Math]::Abs([int]$sample.B - 133) -le 1 -and $sample.A -eq 255
                } else {
                    $sample = if ($paste.Height -gt 50) { $paste.GetPixel(2,50) } else { [Drawing.Color]::Empty }
                    $same = $paste.Width -eq 64 -and $paste.Height -eq 58 -and $sample.A -eq 128 -and
                        [Math]::Abs([int]$sample.R - 126) -le 2 -and $paste.GetPixel(13,51).A -eq 0
                }
                Add-Check "EditorPastePng$placement" $(if ($same) { 'PASS' } else { 'FAIL' }) "Size=$($paste.Width)x$($paste.Height), Pixel=$sample, PNGOnly=True"
                $paste.Save((Join-Path $OutDir "editor-paste-$placement.png"), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $paste.Dispose() }
            if (-not (Invoke-UiaByName $editor 'Undo')) { throw "Undo unavailable after paste $placement" }
        }
        if (-not (Click-OwnedUiaControl $editor 'Cursor (K)')) { throw 'Cursor tool is unavailable' }
        $canvas = $null
        for ($attempt = 0; $attempt -lt 25 -and -not $canvas; $attempt++) {
            $canvas = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $canvasName)
            if (-not $canvas) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $canvas) { throw 'The editor canvas is unavailable for the cursor fixture' }
        Start-Sleep -Milliseconds 220
        $rect = $canvas.Current.BoundingRectangle
        if (-not [StohsVerifyNative]::ClickOwned($hwnd, [int]($rect.Left + $rect.Width / 2), [int]($rect.Top + $rect.Height / 2))) {
            throw 'Could not click the fixture canvas'
        }
        $cursorImage = Read-EditorClipboardImage $editor
        $unedited = [Drawing.Bitmap]::new($source)
        try {
            $changes = 0
            $outside = 0
            for ($y=0; $y -lt $unedited.Height; $y++) {
                for ($x=0; $x -lt $unedited.Width; $x++) {
                    if ($cursorImage.GetPixel($x,$y).ToArgb() -ne $unedited.GetPixel($x,$y).ToArgb()) {
                        $changes++
                        if ($x -lt 30 -or $y -lt 22) { $outside++ }
                    }
                }
            }
            $passed = $cursorImage.Width -eq 64 -and $cursorImage.Height -eq 48 -and $changes -gt 10 -and $outside -eq 0
            Add-Check 'EditorNativeCursorStamp' $(if ($passed) { 'PASS' } else { 'FAIL' }) "ChangedPixels=$changes, OutsideExpectedArea=$outside"
            $cursorImage.Save((Join-Path $OutDir 'editor-cursor-stamp.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $unedited.Dispose(); $cursorImage.Dispose() }
        if (-not (Invoke-UiaByName $editor 'Undo')) { throw 'Undo unavailable after cursor insertion' }
        [StohsVerifyNative]::PostMessage($hwnd, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        for ($attempt = 0; $attempt -lt 20 -and [StohsVerifyNative]::IsWindowVisible($hwnd); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(3000)) { $process.Kill() }
        }
    }
}

function Test-PhotoEditor {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'PhotoEditor')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    $source = Join-Path $WorkRoot 'selected image.png'
    $original = (Get-FileHash -LiteralPath $source).Hash
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-Silent','-NoHotkeys','-PhotoEditor',('"' + $source + '"') -PassThru
    try {
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Photo editor' -TimeoutMs 10000
        if (-not $editor) { throw 'The Photo Editor entry point did not open the selected file' }
        $clicked = $false
        for ($attempt = 0; $attempt -lt 30 -and -not $clicked; $attempt++) {
            $clicked = Click-PhotoAdjustment $editor 'Invert colors'
            if (-not $clicked) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $clicked) { throw 'The Photo Editor adjustment control is unavailable' }
        $edited = Read-EditorClipboardImage $editor
        try {
            $changed = $edited.Width -eq 64 -and $edited.Height -eq 48 -and
                $edited.GetPixel(20, 16).ToArgb() -eq [Drawing.Color]::FromArgb(255, 64, 0).ToArgb()
            $edited.Save((Join-Path $OutDir 'photo-editor-invert.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $edited.Dispose() }
        $undoButton = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Undo')
        $undoClicked = $false
        for ($attempt = 0; $attempt -lt 25 -and -not $undoClicked; $attempt++) {
            $undo = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $undoButton)
            if ($undo -and $undo.Current.IsEnabled) { $undoClicked = Click-OwnedUiaControl $editor 'Undo' }
            if (-not $undoClicked) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $undoClicked) {
            Dump-UiaDescendants $editor (Join-Path $OutDir 'photo-editor-undo-unavailable.txt')
            throw 'Photo Editor Undo did not expose an enabled click target'
        }
        $undone = Read-EditorClipboardImage $editor
        try { $undid = $undone.GetPixel(20, 16).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb() } finally { $undone.Dispose() }
        $preserved = (Get-FileHash -LiteralPath $source).Hash -eq $original
        $pass = $changed -and $undid -and $preserved
        Add-Check 'PhotoEditorAdjustmentUndo' $(if ($pass) { 'PASS' } else { 'FAIL' }) "InvertedPixel=$changed, UndoRestoredPixel=$undid, SourcePreserved=$preserved"

        $brightness = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Brightness')
        $slider = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Slider)
        foreach ($decision in @('Cancel', 'Apply')) {
            $clipboardBefore = Set-SentinelClipboard 23 17
            if (-not (Click-PhotoAdjustment $editor 'Brightness / Contrast')) { throw 'Photo Editor brightness control was unavailable' }
            $control = $null
            for ($attempt = 0; $attempt -lt 30 -and -not $control; $attempt++) {
                $control = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.AndCondition]::new($brightness, $slider))
                if (-not $control) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $control) { throw 'Brightness / Contrast dialog did not open' }
            $range = $control.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
            $range.SetValue(60)
            for ($attempt = 0; $attempt -lt 20 -and $range.Current.Value -ne 60; $attempt++) {
                Start-Sleep -Milliseconds 100
            }
            if ($range.Current.Value -ne 60 -or -not (Click-OwnedUiaControl $editor 'Use legacy')) {
                throw 'Photo Editor could not set the brightness and legacy mode'
            }
            Start-Sleep -Milliseconds 180
            [StohsVerifyNative]::SaveWindowPng([IntPtr]$editor.Current.NativeWindowHandle,
                (Join-Path $OutDir "photo-editor-brightness-$decision.png")) | Out-Null
            $previewSafe = $clipboardBefore -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
            if (-not (Click-OwnedUiaControl $editor $decision)) { throw "Brightness / Contrast $decision was unavailable" }
            Start-Sleep -Milliseconds 220
            $output = Read-EditorClipboardImage $editor
            try {
                $expected = if ($decision -eq 'Apply') { [Drawing.Color]::FromArgb(51, 242, 255) } else { [Drawing.Color]::DeepSkyBlue }
                $pixel = $output.GetPixel(20, 16)
                $matched = $pixel.ToArgb() -eq $expected.ToArgb() -and $previewSafe -and
                    (Get-FileHash -LiteralPath $source).Hash -eq $original
                Add-Check "PhotoEditorBrightness$decision" $(if ($matched) { 'PASS' } else { 'FAIL' }) "Pixel=$pixel, Expected=$expected, PreviewClipboardUnchanged=$previewSafe"
                $output.Save((Join-Path $OutDir "photo-editor-brightness-$decision-output.png"), [Drawing.Imaging.ImageFormat]::Png)
            } finally {
                $output.Dispose()
            }
        }
        if (-not (Click-OwnedUiaControl $editor 'Undo')) { throw 'Could not restore the fixture after Brightness / Contrast' }
        $toneCases = @(
            @{Name='Exposure'; Label='Exposure stops'; Value=1; Expected=[Drawing.Color]::FromArgb(0,255,255)},
            @{Name='Posterize'; Label='Levels'; Value=4; Expected=[Drawing.Color]::FromArgb(0,170,255)},
            @{Name='Threshold'; Label='Threshold level'; Value=160; Expected=[Drawing.Color]::Black}
            @{Name='Levels'; Label='Input white'; Value=220; Expected=[Drawing.Color]::FromArgb(0,221,255)},
            @{Name='Vibrance'; Label='Saturation'; Value=-100; Expected=[Drawing.Color]::FromArgb(141,141,141)},
            @{Name='Hue / Saturation'; FileTag='hue-saturation'; Label='Hue'; Value=90; Expected=[Drawing.Color]::FromArgb(192,0,255)},
            @{Name='Color Balance'; FileTag='color-balance'; Label='Cyan / Red'; Value=50; Expected=[Drawing.Color]::FromArgb(36,176,240)},
            @{Name='Black & White'; FileTag='black-and-white'; Label='Blues'; Value=40; Expected=[Drawing.Color]::FromArgb(140,140,140)},
            @{Name='Photo Filter'; FileTag='photo-filter'; Label='Density'; Value=50; Expected=[Drawing.Color]::FromArgb(33,192,163)},
            @{Name='Channel Mixer'; FileTag='channel-mixer'; Sliders=[ordered]@{'Red contribution'=0; 'Blue contribution'=50}; Expected=[Drawing.Color]::FromArgb(128,191,255)}
        )
        foreach ($case in $toneCases) {
            $tag = if ($case.FileTag) { $case.FileTag } else { $case.Name }
            $clipboardBefore = Set-SentinelClipboard 23 17
            if (-not (Click-PhotoAdjustment $editor $case.Name)) { throw "Missing adjustment $($case.Name)" }
            $sliders = if ($case.Sliders) { $case.Sliders } else { @{ $case.Label = $case.Value } }
            foreach ($setting in $sliders.GetEnumerator()) {
                $label = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::NameProperty, $setting.Key)
                $condition = [System.Windows.Automation.AndCondition]::new($label, $slider)
                $control = $null
                for ($attempt = 0; $attempt -lt 30 -and -not $control; $attempt++) {
                    $control = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
                    if (-not $control) { Start-Sleep -Milliseconds 100 }
                }
                if (-not $control) { throw "Missing adjustment control $($setting.Key)" }
                $range = $control.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
                $range.SetValue($setting.Value)
                for ($attempt = 0; $attempt -lt 20 -and [Math]::Abs($range.Current.Value - $setting.Value) -gt 0.001; $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                if ([Math]::Abs($range.Current.Value - $setting.Value) -gt 0.001) { throw "Could not set $($setting.Key)" }
            }
            [StohsVerifyNative]::SaveWindowPng([IntPtr]$editor.Current.NativeWindowHandle,
                (Join-Path $OutDir "photo-editor-$tag-preview.png")) | Out-Null
            $previewSafe = $clipboardBefore -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
            if (-not (Click-OwnedUiaControl $editor 'Apply')) { throw "Could not apply $($case.Name)" }
            $output = Read-EditorClipboardImage $editor
            try {
                $pixel = $output.GetPixel(20,16)
                $output.Save((Join-Path $OutDir "photo-editor-$tag-output.png"), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $output.Dispose() }
            if (-not (Click-OwnedUiaControl $editor 'Undo')) { throw "Could not undo $($case.Name)" }
            $undone = Read-EditorClipboardImage $editor
            try { $restored = $undone.GetPixel(20,16).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb() }
            finally { $undone.Dispose() }
            $intact = (Get-FileHash -LiteralPath $source).Hash -eq $original
            $passed = $pixel.ToArgb() -eq $case.Expected.ToArgb() -and $previewSafe -and $restored -and $intact
            Add-Check "PhotoEditor$tag" $(if ($passed) { 'PASS' } else { 'FAIL' }) "Pixel=$pixel, Expected=$($case.Expected), Undo=$restored, PreviewClipboardUnchanged=$previewSafe, SourcePreserved=$intact"
        }
        $hwnd = [IntPtr]$editor.Current.NativeWindowHandle
        $outer = New-Object StohsVerifyNative+RECT
        $client = New-Object StohsVerifyNative+RECT
        if (-not [StohsVerifyNative]::GetWindowRect($hwnd, [ref]$outer) -or
            -not [StohsVerifyNative]::GetClientRect($hwnd, [ref]$client)) { throw 'Editor geometry unavailable' }
        $dpi = [StohsVerifyNative]::GetDpiForWindow($hwnd)
        $width = [int](490 * $dpi / 96) + $outer.Right - $outer.Left - $client.Right
        $height = [int](410 * $dpi / 96) + $outer.Bottom - $outer.Top - $client.Bottom
        if (-not [StohsVerifyNative]::MoveWindow($hwnd, $outer.Left, $outer.Top, $width, $height, $true)) {
            throw 'Could not resize the editor fixture'
        }
        Start-Sleep -Milliseconds 250
        if (-not (Click-PhotoAdjustment $editor 'Levels')) { throw 'Levels is unavailable at a small window size' }
        $applyName = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Apply')
        $apply = $null
        for ($attempt = 0; $attempt -lt 20 -and -not $apply; $attempt++) {
            $apply = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $applyName)
            if (-not $apply) { Start-Sleep -Milliseconds 100 }
        }
        [StohsVerifyNative]::SaveWindowPng($hwnd, (Join-Path $OutDir 'photo-editor-levels-compact.png')) | Out-Null
        $measured = [StohsVerifyNative]::GetWindowRect($hwnd, [ref]$outer)
        $contained = $measured -and $apply -and -not $apply.Current.IsOffscreen -and
            $apply.Current.BoundingRectangle.Bottom -lt $outer.Bottom
        $applied = $contained -and (Click-OwnedUiaControl $editor 'Apply')
        Add-Check 'PhotoEditorLevelsCompact' $(if ($applied) { 'PASS' } else { 'FAIL' }) "Dpi=$dpi, ApplyFullyVisible=$contained, Clicked=$applied"
        [StohsVerifyNative]::PostMessage($hwnd, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(5000)) { $process.Kill() }
        }
    }
}

function Test-PhotoEditorRasterProject([switch]$Masked, [switch]$Grouped) {
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $scenario = if ($Grouped) {'PhotoRasterGroup'} elseif ($Masked) { 'PhotoRasterMask' } else { 'PhotoRasterProject' }
    $tag = if ($Grouped) {'photo-raster-group'} elseif ($Masked) { 'photo-raster-mask' } else { 'photo-raster-project' }
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot $scenario)).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File (Join-Path $stage 'Portable') | Out-Null
    $project = Join-Path $stage 'Raster pair.sxpe'
    $manifest = @{Version=1; Application='Stohs Photo editor'; Width=64; Height=48; Resolution=144; ActiveLayerIndex=1; Layers=@();
        CountGroups=@(@{Name='Count Group 1'; Color='#2E9BFFFF'; MarkerSize=6; LabelSize=12; Visible=$true})}
    $archive = [IO.Compression.ZipFile]::Open($project, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($layer in @(@{Name='Lower cyan'; W=64; H=48; X=0; Y=0; Color=[Drawing.Color]::DeepSkyBlue},
                             @{Name='Upper red'; W=16; H=12; X=6; Y=8; Color=[Drawing.Color]::Red})) {
            $entry = 'layers/{0:0000}.png' -f $manifest.Layers.Count
            $manifest.Layers += @{Kind='Raster'; Name=$layer.Name; Pixels=$entry; OffsetX=$layer.X; OffsetY=$layer.Y;
                Visible=$true; Opacity=1; FillOpacity=1; BlendMode='Normal'; Clipped=$false; LockAll=$false;
                LockTransparency=$false; LockPixels=$false; LockPosition=$false; Background=$false}
            $image = [Drawing.Bitmap]::new($layer.W, $layer.H)
            $graphics = [Drawing.Graphics]::FromImage($image)
            $stream = $archive.CreateEntry($entry).Open()
            try {
                $graphics.Clear($layer.Color)
                $image.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            } finally { $stream.Dispose(); $graphics.Dispose(); $image.Dispose() }
        }
        if ($Masked) {
            $manifest.Layers[1].BlendMode = 'Screen'
            $manifest.Layers[1].Mask = 'masks/top.png'
            $manifest.Layers[1].MaskEnabled = $true
            $mask = [Drawing.Bitmap]::new(64,48)
            $graphics = [Drawing.Graphics]::FromImage($mask)
            $stream = $archive.CreateEntry('masks/top.png').Open()
            try {
                $graphics.Clear([Drawing.Color]::Black)
                $graphics.FillRectangle([Drawing.Brushes]::White,0,0,14,48)
                $mask.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
                $stream.Dispose()
                $manifest.Selection = 'selection/partial.png'
                $stream = $archive.CreateEntry($manifest.Selection).Open()
                $graphics.Clear([Drawing.Color]::Black)
                $graphics.FillRectangle([Drawing.Brushes]::White,0,0,10,48)
                $mask.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            } finally { $stream.Dispose(); $graphics.Dispose(); $mask.Dispose() }
        }
        if ($Grouped) {
            $group = $manifest.Layers[1].Clone()
            $group.Kind = 'Group'
            $group.Name = 'Upper group'
            $group.BlendMode = 'PassThrough'
            $group.Remove('Pixels')
            $group.Children = @($manifest.Layers[1])
            $manifest.Layers[1] = $group
            $manifest.ActiveLayerIndex = 2
        }
        $writer = [IO.StreamWriter]::new($archive.CreateEntry('document.json').Open())
        try { $writer.Write(($manifest | ConvertTo-Json -Depth 6)) } finally { $writer.Dispose() }
    } finally { $archive.Dispose() }
    $original = (Get-FileHash -LiteralPath $project).Hash
    $process = Start-Process -FilePath $exe -ArgumentList '-Silent','-NoHotkeys','-PhotoEditor',('"' + $project + '"') -WorkingDirectory $stage -PassThru
    try {
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Photo editor' -TimeoutMs 10000
        if (-not $editor) { throw 'SXPE was not opened in Photo Editor' }
        $before = Read-EditorClipboardImage $editor
        try {
            $expected = if ($Masked) { [Drawing.Color]::FromArgb(255,191,255) } else { [Drawing.Color]::Red }
            $beforeMatches = $before.GetPixel(8,10).ToArgb() -eq $expected.ToArgb() -and
                $before.GetPixel(1,1).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb()
            if ($Masked) { $beforeMatches = $beforeMatches -and $before.GetPixel(18,10).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb() }
        } finally { $before.Dispose() }
        if (-not (Click-OwnedUiaControl $editor 'Layers')) { throw 'Could not open layer controls' }
        Start-Sleep -Milliseconds 180
        if (-not (Click-OwnedUiaControl $editor 'Visible')) { throw 'Could not hide the active upper layer' }
        $hidden = Read-EditorClipboardImage $editor
        try { $hid = $hidden.GetPixel(8,10).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb() }
        finally { $hidden.Dispose() }
        if (-not (Click-OwnedUiaControl $editor 'Undo')) { throw 'Layer visibility could not be undone' }
        if (-not (Click-PhotoAdjustment $editor 'Invert colors')) { throw 'Layer adjustment was unavailable' }
        $after = Read-EditorClipboardImage $editor
        try {
            $isolated = $after.GetPixel(8,10).ToArgb() -eq [Drawing.Color]::Cyan.ToArgb() -and
                $after.GetPixel(1,1).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb()
            if ($Masked) {
                $isolated = $isolated -and $after.GetPixel(12,10).ToArgb() -eq [Drawing.Color]::FromArgb(255,191,255).ToArgb()
            }
            $after.Save((Join-Path $OutDir "$tag-preview.png"))
        } finally { $after.Dispose() }
        if ((Get-FileHash -LiteralPath $project).Hash -ne $original) { throw 'The source project changed before Save' }
        if (-not (Invoke-UiaByName $editor 'Save')) { throw 'SXPE Save unavailable' }
        for ($attempt = 0; $attempt -lt 35 -and (Get-FileHash -LiteralPath $project).Hash -eq $original; $attempt++) { Start-Sleep -Milliseconds 100 }
        if ((Get-FileHash -LiteralPath $project).Hash -eq $original) {
            Dump-UiaDescendants $editor (Join-Path $OutDir 'photo-raster-save-unresolved.txt')
            throw 'Save did not persist the changed SXPE archive'
        }
        $archive = [IO.Compression.ZipFile]::OpenRead($project)
        try {
            $reader = [IO.StreamReader]::new($archive.GetEntry('document.json').Open())
            try { $saved = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
            $raster = if ($Grouped) { $saved.Layers[1].Children[0] } else { $saved.Layers[1] }
            $stream = $archive.GetEntry($raster.Pixels).Open()
            $top = [Drawing.Bitmap]::new($stream)
            try { $topPx = $top.GetPixel(0,0).ToArgb() -eq [Drawing.Color]::Cyan.ToArgb() }
            finally { $top.Dispose(); $stream.Dispose() }
            $kept = $saved.Layers.Count -eq 2 -and $saved.ActiveLayerIndex -eq $manifest.ActiveLayerIndex -and $saved.Resolution -eq 144 -and
                $saved.CountGroups[0].Name -eq 'Count Group 1' -and
                $raster.Name -eq 'Upper red' -and $raster.OffsetX -eq 6 -and $raster.OffsetY -eq 8 -and $topPx
            if ($Grouped) { $kept = $kept -and $saved.Layers[1].Name -eq 'Upper group' -and $saved.Layers[1].BlendMode -eq 'PassThrough' }
            if ($Masked) {
                $stream = $archive.GetEntry($saved.Layers[1].Mask).Open()
                $mask = [Drawing.Bitmap]::new($stream)
                try {
                    $kept = $kept -and $saved.Layers[1].BlendMode -eq 'Screen' -and $saved.Layers[1].MaskEnabled -and
                        $mask.GetPixel(8,10).R -eq 255 -and $mask.GetPixel(18,10).R -eq 0
                } finally { $mask.Dispose(); $stream.Dispose() }
                $kept = $kept -and $null -ne $archive.GetEntry($saved.Selection)
            }
        } finally { $archive.Dispose() }
        $check = if ($Grouped) {'PhotoRasterGroupRoundTrip'} elseif ($Masked) { 'PhotoRasterMaskRoundTrip' } else { 'PhotoEditorRasterProject' }
        Add-Check $check $(if ($beforeMatches -and $hid -and $isolated -and $kept) {'PASS'} else {'FAIL'}) `
            "OriginalComposite=$beforeMatches, Visibility=$hid, ActiveLayerOnly=$isolated, PreservedLayerMetadata=$kept"
        Copy-Item $project (Join-Path $OutDir "$tag-after.sxpe")
        if ($Masked) {
            try {
                if (-not (Click-OwnedUiaControl $editor 'Selection') -or
                    -not (Click-OwnedUiaControl $editor 'Inverse') -or
                    -not (Click-OwnedUiaControl $editor 'Filters') -or
                    -not (Click-OwnedUiaControl $editor 'Find Edges')) {
                    throw 'Inverse selection or Find Edges controls were unavailable'
                }
                $inverted = Read-EditorClipboardImage $editor
                try {
                    $inverse = $inverted.GetPixel(8,10).ToArgb() -eq [Drawing.Color]::Cyan.ToArgb() -and
                        $inverted.GetPixel(12,10).ToArgb() -eq [Drawing.Color]::White.ToArgb() -and
                        $inverted.GetPixel(18,10).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb()
                    $inverted.Save((Join-Path $OutDir 'photo-inverse-find-edges.png'))
                } finally { $inverted.Dispose() }
                foreach ($control in @('Undo','Undo','Selection',("Feather$([char]0x2026)"),'Apply selection')) {
                    if (-not (Click-OwnedUiaControl $editor $control)) { throw "Could not activate $control" }
                }
                if (-not (Click-PhotoAdjustment $editor 'Invert colors')) { throw 'Could not activate Invert colors' }
                $output = Read-EditorClipboardImage $editor
                try {
                    $edge = $output.GetPixel(10,10)
                    $soft = $edge.R -gt 0 -and $edge.R -lt 255 -and
                        $output.GetPixel(18,10).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb()
                    $output.Save((Join-Path $OutDir 'photo-feather-selection.png'))
                } finally { $output.Dispose() }
                Add-Check 'PhotoAdvancedSelectionAndFilters' $(if ($inverse -and $soft) {'PASS'} else {'FAIL'}) `
                    "InverseAndFindEdges=$inverse, FeatherUsesPartialCoverage=$soft"
            } catch {
                Dump-UiaDescendants $editor (Join-Path $OutDir 'photo-advanced-selection-controls.txt')
                Add-Check 'PhotoAdvancedSelectionAndFilters' 'FAIL' $_.Exception.Message
            }
            try {
                foreach ($control in @('Undo','Undo','Filters',("Emboss$([char]0x2026)"),'Apply filter')) {
                    if (-not (Click-OwnedUiaControl $editor $control)) { throw "Could not activate $control" }
                }
                $embossed = Read-EditorClipboardImage $editor
                try {
                    $emboss = $embossed.GetPixel(6,10).R -eq 128 -and $embossed.GetPixel(12,10).R -eq 255
                    $embossed.Save((Join-Path $OutDir 'photo-emboss-masked.png'))
                } finally { $embossed.Dispose() }
                if (-not (Click-OwnedUiaControl $editor 'Selection') -or -not (Click-OwnedUiaControl $editor 'Single row selection')) {
                    throw 'Single row selection control was unavailable'
                }
                # The selection menu and canvas are processed on different egui frames.
                Start-Sleep -Milliseconds 150
                if (-not (Click-OwnedUiaControl $editor 'Image canvas')) { throw 'Image canvas was unavailable' }
                Start-Sleep -Milliseconds 150
                if (-not (Invoke-UiaByName $editor 'Save')) {
                    throw 'Save control was unavailable'
                }
                $prior = (Get-FileHash (Join-Path $OutDir "$tag-after.sxpe")).Hash
                for ($i=0; $i -lt 35 -and (Get-FileHash $project).Hash -eq $prior; $i++) { Start-Sleep -Milliseconds 100 }
                $archive = [IO.Compression.ZipFile]::OpenRead($project)
                try {
                    $reader = [IO.StreamReader]::new($archive.GetEntry('document.json').Open())
                    try { $rowDoc = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
                    $stream = $archive.GetEntry($rowDoc.Selection).Open()
                    $mask = [Drawing.Bitmap]::new($stream)
                    try {
                        $selected = 0
                        for ($y = 0; $y -lt $mask.Height; $y++) {
                            for ($x = 0; $x -lt $mask.Width; $x++) {
                                $pixel = $mask.GetPixel($x,$y)
                                if ($pixel.R -gt 0 -and $pixel.A -gt 0) { $selected++ }
                            }
                        }
                        $row = $selected -eq $mask.Width
                    } finally { $mask.Dispose(); $stream.Dispose() }
                } finally { $archive.Dispose() }
                Add-Check 'PhotoSingleRowAndEmboss' $(if ($emboss -and $row) {'PASS'} else {'FAIL'}) `
                    "EmbossRespectsSelection=$emboss, SavedSingleRow=$row, SelectedPixels=$selected"
            } catch {
                Dump-UiaDescendants $editor (Join-Path $OutDir 'photo-row-emboss-controls.txt')
                Add-Check 'PhotoSingleRowAndEmboss' 'FAIL' $_.Exception.Message
            }
        }
        if ($Grouped) {
            foreach ($control in @('Groups','Group active layer')) {
                if (-not (Click-OwnedUiaControl $editor $control)) { throw "Could not activate $control" }
            }
            # ClickOwned returns on mouse-up. Wait for the editor to apply Undo before posting WM_CLOSE.
            $redoButton = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty, 'Redo')
            $redo = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $redoButton)
            if ($redo -and $redo.Current.IsEnabled) { throw 'Redo was already enabled before undoing the group' }
            if (-not (Click-OwnedUiaControl $editor 'Undo')) { throw 'Could not activate Undo' }
            $undoTimer = [Diagnostics.Stopwatch]::StartNew()
            do {
                $redo = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $redoButton)
                $undoApplied = $redo -and $redo.Current.IsEnabled
                if ($undoApplied) { break }
                Start-Sleep -Milliseconds 50
            } while ($undoTimer.ElapsedMilliseconds -lt 2500)
            if (-not $undoApplied) { throw 'Redo did not become available after undoing the group' }
        }
        if ($Masked -or $Grouped) {
            [StohsVerifyNative]::PostMessage([IntPtr]$editor.Current.NativeWindowHandle,0x10,[IntPtr]::Zero,[IntPtr]::Zero) | Out-Null
            Start-Sleep -Milliseconds 350
            if ($Grouped) {
                $prompt = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Unsaved changes' -TimeoutMs 700
                $stillOpen = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Photo editor' -TimeoutMs 700
                Add-Check 'PhotoGroupUndoToSavedDoesNotPrompt' $(if (-not $prompt -and -not $stillOpen) {'PASS'} else {'FAIL'}) `
                    "RedoEnabled=$undoApplied, UnsavedPrompt=$([bool]$prompt), EditorStillOpen=$([bool]$stillOpen)"
            }
            return
        }
        if (-not (Click-OwnedUiaControl $editor 'New layer') -or -not (Click-OwnedUiaControl $editor 'Freehand (F)') -or
            -not (Click-OwnedUiaControl $editor 'Stroke color Black')) {
            throw 'Raster layer brush controls were unavailable'
        }
        $canvasName = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Image canvas')
        $canvas = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $canvasName)
        if (-not $canvas) { throw 'Raster layer canvas was unavailable' }
        $bounds = $canvas.Current.BoundingRectangle
        $x = [int]($bounds.Left + $bounds.Width / 2)
        $y = [int]($bounds.Top + $bounds.Height / 2)
        [StohsVerifyNative]::DragRegion(($x-10), $y, ($x+10), $y)
        $stroked = Read-EditorClipboardImage $editor
        try {
            $painted = $stroked.GetPixel(32,24).ToArgb() -eq [Drawing.Color]::Black.ToArgb()
            $stroked.Save((Join-Path $OutDir 'photo-raster-project-painted.png'))
        } finally { $stroked.Dispose() }
        if (-not (Click-OwnedUiaControl $editor 'Duplicate layer') -or -not (Click-OwnedUiaControl $editor 'Undo') -or
            -not (Click-OwnedUiaControl $editor 'Undo')) { throw 'Could not undo layer duplication and brush stroke' }
        $undo = Read-EditorClipboardImage $editor
        try { $undid = $undo.GetPixel(32,24).ToArgb() -eq [Drawing.Color]::DeepSkyBlue.ToArgb() }
        finally { $undo.Dispose() }
        Add-Check 'PhotoEditorRasterBrushUndo' $(if ($painted -and $undid) {'PASS'} else {'FAIL'}) "PaintedOnNewLayer=$painted, UndoRestoredLowerComposite=$undid"
        if (-not (Click-OwnedUiaControl $editor 'Undo')) { throw 'Could not restore the saved raster layer stack' }
        if (-not (Invoke-UiaByName $editor 'Save')) { throw 'Could not checkpoint the restored raster stack' }
        Start-Sleep -Milliseconds 250
        [StohsVerifyNative]::PostMessage([IntPtr]$editor.Current.NativeWindowHandle,0x10,[IntPtr]::Zero,[IntPtr]::Zero) | Out-Null
        Start-Sleep -Milliseconds 350
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(5000)) { $process.Kill() }
        }
    }
}

function Test-LegacyEffectPreset {
    $name = 'LegacyEffectPreset'
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot $name)).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Force -Path (Join-Path $stage 'Portable') | Out-Null
    @'
{"Language":"English","ShowTray":false,"ShowStartScreen":false,"AutoCheckUpdate":false,"DefaultTaskSettings":{
  "AfterCaptureJob":"AddImageEffects, CopyImageToClipboard",
  "ImageSettings":{
    "SelectedImageEffectPreset":1,
    "ImageEffectOnlyRegionCapture":true,
    "ImageEffectPresets":[
      {"Name":"Unselected","Effects":[]},
      {"Name":"Inverse, vertical flip, crop and color matrices","Effects":[
        {"$type":"Stohs.ImageEffectsLib.Inverse, Stohs.ImageEffectsLib"},
        {"$type":"Stohs.ImageEffectsLib.Flip, Stohs.ImageEffectsLib","Vertically":true},
        {"$type":"Stohs.ImageEffectsLib.Crop, Stohs.ImageEffectsLib","Margin":"3, 5, 7, 2"},
        {"$type":"Stohs.ImageEffectsLib.Hue, Stohs.ImageEffectsLib","Angle":90},
        {"$type":"Stohs.ImageEffectsLib.Polaroid, Stohs.ImageEffectsLib"},
        {"$type":"Stohs.ImageEffectsLib.MatrixColor, Stohs.ImageEffectsLib","Rr":0,"Rb":1,"Br":1,"Bb":0},
        {"$type":"Stohs.ImageEffectsLib.Colorize, Stohs.ImageEffectsLib","Color":"128, 20, 40, 60","Value":1.0},
        {"$type":"Stohs.ImageEffectsLib.ReplaceColor, Stohs.ImageEffectsLib","SourceColor":"20, 40, 60","TargetColor":"Orange"},
        {"$type":"Stohs.ImageEffectsLib.SelectiveColor, Stohs.ImageEffectsLib","PaletteSize":4}
      ]}
    ]
  }
}}
'@ | Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding Ascii
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-portable','-NoHotkeys','-silent' -PassThru
    $fixture = [StohsVerifyViewport]::Launch($false)
    try {
        [StohsVerifyNative]::SetForegroundWindow($fixture.ViewportHwnd) | Out-Null
        if (-not (Wait-ViewportBackground $fixture)) { throw 'The synthetic effect fixture was not visibly rendered before capture' }
        $before = Set-SentinelClipboard 23 17
        $request = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-portable','-RectangleRegion' -PassThru
        $overlay = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Region capture' -TimeoutMs 10000
        if (-not $overlay) { throw 'Effect fixture capture did not open' }
        $null = $request.WaitForExit(3000)
        $r = $fixture.Viewport
        [StohsVerifyNative]::DragRegion(($r.Left + 22), ($r.Top + 3), ($r.Left + 82), ($r.Top + 63))
        for ($attempt = 0; $attempt -lt 40 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before; $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $result = [System.Windows.Forms.Clipboard]::GetImage()
        try {
            $new = $result -and $result.Width -eq 51 -and $result.Height -eq 54
            if (-not $new) { throw 'The legacy crop did not produce a new 51x54 image' }
            $top = $result.GetPixel(30, 0)
            $bottom = $result.GetPixel(30, 53)
            $matched = $top.ToArgb() -eq [Drawing.Color]::FromArgb(0, 0, 0).ToArgb() -and
                $bottom.ToArgb() -eq [Drawing.Color]::FromArgb(170, 170, 170).ToArgb()
            Add-Check "${name}Capture" $(if ($matched) { 'PASS' } else { 'FAIL' }) "SelectedPreset=1, Cropped=$($result.Width)x$($result.Height), Top=$top, Bottom=$bottom"
            $result.Save((Join-Path $OutDir 'legacy-effect-preset.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally { if ($result) { $result.Dispose() } }
        $activate = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-OpenMainWindow' -PassThru
        $null = $activate.WaitForExit(3000)
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 5000
        if (-not $main) { throw 'Effect settings could not open the main window' }
        $missedControl = ''
        foreach ($control in @('Task settings', 'Image effects', 'Selected preset', 'Unselected', 'Done')) {
            $type = if ($control -eq 'Selected preset') { [System.Windows.Automation.ControlType]::ComboBox }
            $clicked = $false
            for ($attempt = 0; $attempt -lt 24 -and -not $clicked; $attempt++) {
                $clicked = Click-OwnedUiaControl $main $control $type
                if (-not $clicked) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $clicked) {
                Dump-UiaDescendants $main (Join-Path $OutDir 'legacy-effect-settings.txt')
                $missedControl = $control
                break
            }
        }
        $saved = $null
        for ($attempt = 0; $attempt -lt 24 -and -not $saved; $attempt++) {
            $config = Get-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Raw | ConvertFrom-Json
            if ($config.DefaultTaskSettings.ImageSettings.SelectedImageEffectPreset -eq 0) { $saved = $config.DefaultTaskSettings.ImageSettings }
            if (-not $saved) { Start-Sleep -Milliseconds 100 }
        }
        $persisted = (-not $missedControl) -and $saved -and $saved.ImageEffectPresets[1].Effects.Count -eq 9 -and
            $saved.ImageEffectPresets[1].Effects[2].Margin -eq '3, 5, 7, 2' -and
            $saved.ImageEffectPresets[1].Effects[3].Angle -eq 90 -and
            $saved.ImageEffectPresets[1].Effects[5].Rb -eq 1 -and
            $saved.ImageEffectPresets[1].Effects[6].Color -eq '128, 20, 40, 60' -and
            $saved.ImageEffectPresets[1].Effects[8].PaletteSize -eq 4
        $index = $config.DefaultTaskSettings.ImageSettings.SelectedImageEffectPreset
        Add-Check 'LegacyEffectPresetSelectionPersists' $(if ($persisted) { 'PASS' } else { 'FAIL' }) "SavedPreset=$index, MissedControl=$missedControl, UiSelectedPresetAndPreservedEffects=$persisted"
    } finally {
        $fixture.CloseFixture()
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-portable','-ExitStohs' -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(3000)) { $process.Kill() }
        }
    }
}

function Test-AfterCaptureBeautify {
    $config = Join-Path $WorkRoot 'Stohs-Rust/ApplicationConfig.json'
    $savedConfig = [IO.File]::ReadAllBytes($config)
    Set-AfterCaptureJobConfig 'BeautifyImage, CopyImageToClipboard'
    $process = $null
    try {
        $process = (Launch-StohsAndWaitReady @('-NoHotkeys')).Process
        foreach ($decision in @('Cancel', 'Continue')) {
            $sequence = Set-SentinelClipboard 23 17
            $capture = Invoke-RegionCaptureCycle -MainPid $process.Id -Label "Beautify$decision" -CaptureOverlayPng $false -CancelWithEsc $false
            $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 10000
            if (-not $capture.Closed -or -not $editor) { throw 'Beautify did not open a task editor after capture' }
            if ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $sequence) {
                throw 'Clipboard changed before the Beautify decision'
            }
            $padding = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty, 'Padding')
            $sliderType = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Slider)
            $control = $null
            for ($attempt = 0; $attempt -lt 30 -and -not $control; $attempt++) {
                $control = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.AndCondition]::new($padding, $sliderType))
                if (-not $control) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $control) { throw 'Beautify padding control did not appear' }
            if ($decision -eq 'Continue') {
                $range = $control.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
                $range.SetValue(20)
                for ($attempt = 0; $attempt -lt 20 -and $range.Current.Value -ne 20; $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                if ($range.Current.Value -ne 20) { throw 'Beautify did not retain the selected padding' }
                [StohsVerifyNative]::SaveWindowPng([IntPtr]$editor.Current.NativeWindowHandle, (Join-Path $OutDir 'after-capture-beautify.png')) | Out-Null
            }
            $handle = [IntPtr]$editor.Current.NativeWindowHandle
            if (-not (Click-OwnedUiaControl $editor $decision)) { throw "Beautify $decision was unavailable" }
            for ($attempt = 0; $attempt -lt 30 -and [StohsVerifyNative]::IsWindowVisible($handle); $attempt++) {
                Start-Sleep -Milliseconds 100
            }
            if ([StohsVerifyNative]::IsWindowVisible($handle)) { throw "Beautify $decision did not dismiss the editor" }
            if ($decision -eq 'Cancel') {
                $unchanged = [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $sequence
                Add-Check 'AfterCaptureBeautifyCancel' $(if ($unchanged) { 'PASS' } else { 'FAIL' }) "ClipboardUnchanged=$unchanged"
            } else {
                for ($attempt = 0; $attempt -lt 35 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $sequence; $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                $result = [System.Windows.Forms.Clipboard]::GetImage()
                try {
                    $matches = $result -and $result.Width -eq 341 -and $result.Height -eq 241
                    Add-Check 'AfterCaptureBeautifyContinue' $(if ($matches) { 'PASS' } else { 'FAIL' }) "SelectedPadding=20, Clipboard=$($result.Width)x$($result.Height)"
                } finally { if ($result) { $result.Dispose() } }
            }
        }
    } finally {
        if ($process -and -not (Stop-StohsInstance $process)) { $process.Kill() }
        [IO.File]::WriteAllBytes($config, $savedConfig)
    }
}

function Test-AfterCapturePhotoOriginal {
    $config = Join-Path $WorkRoot 'Stohs-Rust/ApplicationConfig.json'
    $savedConfig = [IO.File]::ReadAllBytes($config)
    $process = $null
    try {
        Set-AfterCaptureJobConfig 'OpenInPhotoEditor, CopyImageToClipboard, SaveImageToFile'
        $process = (Launch-StohsAndWaitReady @('-NoHotkeys')).Process
        $before = @(Get-ChildItem -LiteralPath $screenshotsDir -Filter '*.png' -File -Recurse | Select-Object -ExpandProperty FullName)
        $sequence = Set-SentinelClipboard 23 17
        $capture = Invoke-RegionCaptureCycle -MainPid $process.Id -Label 'PhotoOriginal' -CaptureOverlayPng $false -CancelWithEsc $false
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Photo editor' -TimeoutMs 10000
        if (-not $capture.Closed -or -not $editor) { throw 'The region capture did not open Photo Editor' }
        if ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $sequence) {
            throw 'Photo Editor changed the clipboard before the user chose an image'
        }
        $handle = [IntPtr]$editor.Current.NativeWindowHandle
        if (-not (Click-OwnedUiaControl $editor 'Use original')) { throw 'Use original was unavailable in Photo Editor' }
        $created = @()
        for ($attempt = 0; $attempt -lt 40; $attempt++) {
            $created = @(Get-ChildItem -LiteralPath $screenshotsDir -Filter '*.png' -File -Recurse |
                Where-Object { $_.FullName -notin $before })
            if (-not [StohsVerifyNative]::IsWindowVisible($handle) -and
                [StohsVerifyNative]::GetClipboardSequenceNumber() -ne $sequence -and $created.Count -gt 0) { break }
            Start-Sleep -Milliseconds 100
        }
        $closed = -not [StohsVerifyNative]::IsWindowVisible($handle)
        $copied = $false
        $clipboard = [System.Windows.Forms.Clipboard]::GetImage()
        if ($clipboard) {
            try { $copied = $clipboard.Width -eq 301 -and $clipboard.Height -eq 201 }
            finally { $clipboard.Dispose() }
        }
        $saved = $false
        if ($created.Count -eq 1) {
            $file = [Drawing.Bitmap]::new($created[0].FullName)
            try { $saved = $file.Width -eq 301 -and $file.Height -eq 201 }
            finally { $file.Dispose() }
        }
        $passed = $closed -and $copied -and $saved
        Add-Check 'AfterCapturePhotoOriginal' $(if ($passed) { 'PASS' } else { 'FAIL' }) "EditorClosed=$closed, OriginalCopied=$copied, OriginalSaved=$saved"
    } finally {
        if ($process -and -not (Stop-StohsInstance $process)) { $process.Kill() }
        [IO.File]::WriteAllBytes($config, $savedConfig)
    }
}

function Test-EditorCutOutAndClose {
    $stage = Join-Path $WorkRoot 'EditorCutOut'
    New-Item -ItemType Directory -Path $stage | Out-Null
    $exe = Join-Path $stage 'Stohs.exe'
    $source = Join-Path $stage 'indexed pixels.png'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $fixture = [Drawing.Bitmap]::new(128, 112)
    try {
        for ($y = 0; $y -lt 112; $y++) {
            for ($x = 0; $x -lt 128; $x++) {
                $fixture.SetPixel($x, $y, [Drawing.Color]::FromArgb($x, $y, 151))
            }
        }
        $fixture.Save($source, [Drawing.Imaging.ImageFormat]::Png)
    } finally { $fixture.Dispose() }
    $original = (Get-FileHash -LiteralPath $source).Hash
    foreach ($direction in @('Columns','Rows')) {
        $columns = $direction -eq 'Columns'
        $process = Start-Process -FilePath $exe -ArgumentList '-Silent','-NoHotkeys','-ImageEditor',('"' + $source + '"') -WorkingDirectory $stage -PassThru
        try {
            $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 10000
            if (-not $editor) { throw 'No editor for the indexed fixture' }
            $hwnd = [IntPtr]$editor.Current.NativeWindowHandle
            [StohsVerifyNative]::SetForegroundWindow($hwnd) | Out-Null
            if ([StohsVerifyNative]::GetForegroundWindow() -ne $hwnd) { throw 'The editor did not acquire fixture focus' }
            [System.Windows.Forms.SendKeys]::SendWait('u')
            $condition = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty, 'Image canvas')
            $previousRect = [Windows.Rect]::Empty
            $stableReads = 0
            for ($attempt = 0; $attempt -lt 30 -and $stableReads -lt 3; $attempt++) {
                Start-Sleep -Milliseconds 125
                $canvas = $editor.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
                if (-not $canvas) { continue }
                $rect = $canvas.Current.BoundingRectangle
                if (-not $rect.IsEmpty -and $rect -eq $previousRect) { $stableReads++ } else { $stableReads = 0 }
                $previousRect = $rect
            }
            if ($stableReads -lt 3) { throw 'Image canvas did not settle after selecting Cut Out' }
            $cx = [int][Math]::Round($rect.Left + $rect.Width / 2)
            $cy = [int][Math]::Round($rect.Top + $rect.Height / 2)
            Dump-UiaDescendants $editor (Join-Path $OutDir "editor-cut-canvas-$direction.txt")
            if ($columns) {
                [StohsVerifyNative]::DragRegion(($cx - 10), ($cy - 2), ($cx + 10), ($cy + 2))
                $expectedWidth = 108; $expectedHeight = 112
            } else {
                [StohsVerifyNative]::DragRegion(($cx - 2), ($cy - 10), ($cx + 2), ($cy + 10))
                $expectedWidth = 128; $expectedHeight = 92
            }
            $edited = Read-EditorClipboardImage $editor
            try {
                $pixel = if ($columns) { $edited.GetPixel(56, 20) } else { $edited.GetPixel(20, 48) }
                $matches = if ($columns) { $pixel.R -eq 76 -and $pixel.G -eq 20 } else { $pixel.R -eq 20 -and $pixel.G -eq 68 }
                $passed = $edited.Width -eq $expectedWidth -and $edited.Height -eq $expectedHeight -and $matches -and $pixel.A -eq 255
                Add-Check "EditorCutOut$direction" $(if ($passed) { 'PASS' } else { 'FAIL' }) "Output=$($edited.Width)x$($edited.Height), expected $expectedWidth x $expectedHeight, sample=$pixel, UIA center=$cx,$cy"
                $edited.Save((Join-Path $OutDir "editor-cut-$direction.png"), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $edited.Dispose() }
            if (-not (Invoke-UiaByName $editor 'Undo')) { throw 'Undo unavailable after cut' }
            $undone = Read-EditorClipboardImage $editor
            try {
                $sample = $undone.GetPixel(56,48)
                $restored = $undone.Width -eq 128 -and $undone.Height -eq 112 -and $sample.R -eq 56 -and $sample.G -eq 48
            } finally { $undone.Dispose() }
            if (-not (Invoke-UiaByName $editor 'Redo')) { throw 'Redo unavailable after undo' }
            $redone = Read-EditorClipboardImage $editor
            try {
                $restored = $restored -and $redone.Width -eq $expectedWidth -and $redone.Height -eq $expectedHeight
            } finally { $redone.Dispose() }
            Add-Check "EditorCutOutUndoRedo$direction" $(if ($restored) { 'PASS' } else { 'FAIL' }) "RestoredPixelsAndDimensions=$restored"
            if ($columns) {
                [StohsVerifyNative]::SetForegroundWindow($hwnd) | Out-Null
                if ([StohsVerifyNative]::GetForegroundWindow() -ne $hwnd) { throw 'Editor lost focus before Escape' }
                [StohsVerifyNative]::SendEscape()
                $dialog = Find-OwnedDialog $editor $process.Id "Stohs $([char]0x2014) Unsaved changes"
                if (-not $dialog) { throw 'Dirty Escape did not offer Stay' }
                $dh = [IntPtr]$dialog.Current.NativeWindowHandle
                if (-not (Invoke-UiaByName $dialog 'Cancel')) { throw 'Stay unavailable' }
                for ($attempt = 0; $attempt -lt 30 -and [StohsVerifyNative]::IsWindowVisible($dh); $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                $stayed = -not [StohsVerifyNative]::IsWindowVisible($dh) -and [StohsVerifyNative]::IsWindowVisible($hwnd) -and
                    ((Get-FileHash -LiteralPath $source).Hash -eq $original)
                Add-Check 'EditorDirtyStay' $(if ($stayed) { 'PASS' } else { 'FAIL' }) "EditorAndSourcePreserved=$stayed"
            }
            if (-not $columns) {
                $lock = [IO.File]::Open($source, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
                try {
                    if (-not [StohsVerifyNative]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'Could not close the editor for the locked-file attempt' }
                    $dialog = Find-OwnedDialog $editor $process.Id "Stohs $([char]0x2014) Unsaved changes"
                    if (-not $dialog -or -not (Invoke-UiaByName $dialog 'Yes')) { throw 'Could not retry saving from the editor close dialog' }
                    $reported = $false
                    for ($attempt = 0; $attempt -lt 40 -and -not $reported -and [StohsVerifyNative]::IsWindowVisible($hwnd); $attempt++) {
                        $nodes = $editor.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                        foreach ($node in $nodes) {
                            if ($node.Current.Name -like 'Could not save image*') { $reported = $true; break }
                        }
                        if (-not $reported) { Start-Sleep -Milliseconds 100 }
                    }
                    $sourcePreserved = (Get-FileHash -LiteralPath $source).Hash -eq $original
                    $editorOpen = [StohsVerifyNative]::IsWindowVisible($hwnd)
                    $retryable = $reported -and $sourcePreserved -and $editorOpen
                    Add-Check 'EditorDirtySaveLockedFile' $(if ($retryable) { 'PASS' } else { 'FAIL' }) "ErrorShown=$reported, SourceUnchanged=$sourcePreserved, EditorOpen=$editorOpen"
                    if (-not $retryable) { throw 'The locked destination did not preserve a retryable edit' }
                } finally { $lock.Dispose() }
            }
            if (-not [StohsVerifyNative]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'Native editor close unavailable' }
            $dialog = Find-OwnedDialog $editor $process.Id "Stohs $([char]0x2014) Unsaved changes"
            $button = if ($columns) { 'No' } else { 'Yes' }
            if (-not $dialog -or -not (Invoke-UiaByName $dialog $button)) { throw "Dirty native close did not offer $button" }
            for ($attempt = 0; $attempt -lt 40 -and [StohsVerifyNative]::IsWindowVisible($hwnd); $attempt++) {
                Start-Sleep -Milliseconds 100
            }
            $closed = -not [StohsVerifyNative]::IsWindowVisible($hwnd)
            $sameHash = (Get-FileHash -LiteralPath $source).Hash -eq $original
            if ($columns) {
                $passed = $closed -and $sameHash
                Add-Check 'EditorDirtyDiscard' $(if ($passed) { 'PASS' } else { 'FAIL' }) "EditorClosed=$closed, SourceUnchanged=$sameHash"
            } else {
                $saved = [Drawing.Bitmap]::new($source)
                try { $passed = $closed -and -not $sameHash -and $saved.Width -eq 128 -and $saved.Height -eq 92 }
                finally { $saved.Dispose() }
                Add-Check 'EditorDirtySave' $(if ($passed) { 'PASS' } else { 'FAIL' }) "EditorClosed=$closed, CutWasSaved=$passed"
            }
        } finally {
            if (-not $process.HasExited) {
                $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
                $null = $stop.WaitForExit(3000)
                if (-not $process.WaitForExit(3000)) { $process.Kill() }
            }
        }
    }
}

function Test-LocalizedNavigation {
    $repo = Join-Path $PSScriptRoot '../..'
    foreach ($case in @(@('Vietnamese','vi-VN'), @('German','de'))) {
        $language = $case[0]
        $resource = Join-Path $repo "rust/assets/localization/Strings.$($case[1]).resx"
        [xml]$xml = [IO.File]::ReadAllText($resource)
        $expected = $xml.root.data | Where-Object name -eq 'MainMenuBuilder_Capture' | Select-Object -ExpandProperty value
        if (-not $expected) { throw "Missing Capture translation for $language" }
        $stage = Join-Path $WorkRoot "Locale-$language"
        New-Item -ItemType Directory -Path $stage | Out-Null
        $exe = Join-Path $stage 'Stohs.exe'
        Copy-Item -LiteralPath $stagedExe -Destination $exe
        New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
        $profile = New-Item -Path (Join-Path $stage 'Stohs-Rust') -ItemType Directory
        @{Language=$language;ShowStartScreen=$false} | ConvertTo-Json |
            Set-Content -LiteralPath (Join-Path $profile.FullName 'ApplicationConfig.json') -Encoding Ascii
        $process = Start-Process -FilePath $exe -ArgumentList '-NoHotkeys' -WorkingDirectory $stage -PassThru
        try {
            $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 10000
            if (-not $main) { throw "No main window for $language" }
            $id = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'MainMenuBuilder_Capture')
            $capture = $null
            for ($attempt = 0; $attempt -lt 40 -and -not $capture; $attempt++) {
                $capture = $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $id)
                if (-not $capture) { Start-Sleep -Milliseconds 100 }
            }
            $match = $capture -and $capture.Current.Name -ceq $expected
            Dump-UiaDescendants $main (Join-Path $OutDir "locale-$language.txt")
            [StohsVerifyNative]::SaveWindowPng([IntPtr]$main.Current.NativeWindowHandle, (Join-Path $OutDir "locale-$language.png")) | Out-Null
            Add-Check "LocalizedNavigation$language" $(if ($match) { 'PASS' } else { 'FAIL' }) "StableAutomationId=$([bool]$capture), MatchesCSharpLabel=$match"
            $opened = $false
            $matched = $false
            $settings = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'MainMenuBuilder_ApplicationSettings')
            $settingsButton = $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $settings)
            if ($settingsButton) { $opened = Click-OwnedUiaControl $main $settingsButton.Current.Name }
            if ($opened) {
                $keys = @(
                    'ApplicationSettingsWindow_General',
                    'ApplicationSettingsWindow_Paths',
                    'ApplicationSettingsWindow_ShowTrayIcon',
                    'ApplicationSettingsWindow_FollowSystemTheme',
                    'ApplicationSettingsWindow_Dark',
                    'ApplicationSettingsForm_cbStartWithWindows_Text',
                    'ApplicationSettingsWindow_MinimizeToTrayOnStart'
                )
                $names = foreach ($key in $keys) {
                    $xml.root.data | Where-Object name -eq $key | Select-Object -ExpandProperty value
                }
                $conditions = @($names | ForEach-Object {
                    [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $_)
                })
                for ($attempt = 0; $attempt -lt 35 -and -not $matched; $attempt++) {
                    $found = @($conditions | Where-Object { $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $_) })
                    $matched = $found.Count -eq $keys.Count
                    if (-not $matched) { Start-Sleep -Milliseconds 100 }
                }
                Dump-UiaDescendants $main (Join-Path $OutDir "locale-$language-settings.txt")
                [StohsVerifyNative]::SaveWindowPng([IntPtr]$main.Current.NativeWindowHandle, (Join-Path $OutDir "locale-$language-settings.png")) | Out-Null
            }
            Add-Check "LocalizedApplicationSettings$language" $(if ($matched) { 'PASS' } else { 'FAIL' }) "Opened=$opened, AllCSharpLabelsPresent=$matched"
        } finally {
            if (-not $process.HasExited) {
                $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
                $null = $stop.WaitForExit(3000)
                if (-not $process.WaitForExit(3000)) { $process.Kill() }
            }
        }
    }
}

function Test-ThemeCompatibility {
    $themeKey = 'HKCU:/Software/Microsoft/Windows/CurrentVersion/Themes/Personalize'
    $system = Get-ItemPropertyValue -LiteralPath $themeKey -Name AppsUseLightTheme -ErrorAction SilentlyContinue
    $cases = @(
        @{ Name='LegacyLight'; Fallback='StohsLight'; Follow=$false; Dark=$false },
        @{ Name='LegacyDark'; Fallback='StohsDark'; Follow=$false; Dark=$true }
    )
    if ($null -ne $system) {
        $cases += @{Name='System'; Fallback=$(if ($system -eq 0) { 'Light' } else { 'Dark' }); Follow=$true; Dark=($system -eq 0)}
    } else {
        Add-Check 'ThemeSystem' 'BLOCKED' 'The Windows runner has no explicit app theme preference'
    }
    foreach ($case in $cases) {
        $stage = Join-Path $WorkRoot "Theme-$($case.Name)"
        New-Item -ItemType Directory -Path $stage | Out-Null
        $exe = Join-Path $stage 'Stohs.exe'
        Copy-Item -LiteralPath $stagedExe -Destination $exe
        New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
        $profile = New-Item -Path (Join-Path $stage 'Stohs-Rust') -ItemType Directory
        @{Language='English'; ShowStartScreen=$false; ThemeOptions=@{Theme=$case.Fallback; UseSystemTheme=$case.Follow}} |
            ConvertTo-Json | Set-Content -LiteralPath (Join-Path $profile.FullName 'ApplicationConfig.json') -Encoding Ascii
        $process = Start-Process -FilePath $exe -ArgumentList '-NoHotkeys' -WorkingDirectory $stage -PassThru
        try {
            $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 10000
            if (-not $main) { throw "No main window for $($case.Name)" }
            Start-Sleep -Milliseconds 400
            $imagePath = Join-Path $OutDir "theme-$($case.Name).png"
            $hwnd = [IntPtr]$main.Current.NativeWindowHandle
            if (-not [StohsVerifyNative]::SaveWindowPng($hwnd, $imagePath)) { throw 'Could not capture the window theme' }
            $bitmap = [Drawing.Bitmap]::new($imagePath)
            try {
                $pixel = $bitmap.GetPixel([int]($bitmap.Width * 0.78), [int]($bitmap.Height * 0.84))
                $expected = if ($case.Dark) { 24 } else { 243 }
                $match = [Math]::Abs([int]$pixel.R - $expected) -lt 12
                Add-Check "Theme$($case.Name)" $(if ($match) { 'PASS' } else { 'FAIL' }) "CanvasSample=$pixel, ExpectedDark=$($case.Dark)"
            } finally { $bitmap.Dispose() }
            if ($case.Follow -and $env:GITHUB_ACTIONS -eq 'true') {
                $controller = [StohsVerifyNative]::FindProcessWindow([uint32]$process.Id, 'StohsController')
                if ($controller -eq [IntPtr]::Zero) { throw 'The theme fixture controller is unavailable' }
                Start-Sleep -Milliseconds 350
                $next = if ($system -eq 0) { 1 } else { 0 }
                try {
                    Set-ItemProperty -LiteralPath $themeKey -Name AppsUseLightTheme -Value $next
                    $notification = [UIntPtr]::Zero
                    if ([StohsVerifyNative]::SendMessageTimeout($controller, 0x1A, [IntPtr]::Zero,
                        [IntPtr]::Zero, 2, 2000, [ref]$notification) -eq [IntPtr]::Zero) {
                        throw 'The controller did not receive the system settings notification'
                    }
                    $live = Join-Path $OutDir 'theme-System-live-change.png'
                    $newTheme = if ($next -eq 0) { 24 } else { 243 }
                    $sampled = $false
                    for ($attempt = 0; $attempt -lt 25 -and -not $sampled; $attempt++) {
                        if ([StohsVerifyNative]::SaveWindowPng($hwnd, $live)) {
                            $screen = [Drawing.Bitmap]::new($live)
                            try {
                                $sample = $screen.GetPixel([int]($screen.Width * 0.78), [int]($screen.Height * 0.84))
                                $sampled = [Math]::Abs([int]$sample.R - $newTheme) -lt 12
                            } finally { $screen.Dispose() }
                        }
                        if (-not $sampled) { Start-Sleep -Milliseconds 100 }
                    }
                    Add-Check 'ThemeSystemLiveChange' $(if ($sampled) { 'PASS' } else { 'FAIL' }) "SameWindowRepainted=$sampled, NewDark=$($next -eq 0)"
                } finally {
                    Set-ItemProperty -LiteralPath $themeKey -Name AppsUseLightTheme -Value $system
                }
            }
        } finally {
            if (-not $process.HasExited) {
                $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
                $null = $stop.WaitForExit(3000)
                if (-not $process.WaitForExit(3000)) { $process.Kill() }
            }
        }
    }
}

function Test-MainWindowPlacement {
    $stage = Join-Path $WorkRoot 'WindowPlacement'
    New-Item -ItemType Directory -Path $stage | Out-Null
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $profile = New-Item -Path (Join-Path $stage 'Stohs-Rust') -ItemType Directory
    $cfg = Join-Path $profile.FullName 'ApplicationConfig.json'
    $settings = @{ Language='English'; ShowStartScreen=$false; RememberMainFormPosition=$true; RememberMainFormSize=$true;
        MainFormPosition='180, 120'; MainFormSize='700, 520' }
    $settings | ConvertTo-Json | Set-Content -LiteralPath $cfg -Encoding Ascii
    $savedSize = $null
    foreach ($phase in @('Legacy','Restart','OffScreen','Narrow')) {
        if ($phase -eq 'OffScreen') {
            $settings.MainFormPosition = '-50000, -50000'
            $settings | ConvertTo-Json | Set-Content -LiteralPath $cfg -Encoding Ascii
        }
        if ($phase -eq 'Narrow') {
            $settings.MainFormPosition = '90, 75'
            $settings.MainFormSize = '375, 250'
            $settings | ConvertTo-Json | Set-Content -LiteralPath $cfg -Encoding Ascii
        }
        $process = Start-Process -FilePath $exe -ArgumentList '-NoHotkeys' -WorkingDirectory $stage -PassThru
        try {
            $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 10000
            if (-not $main) { throw "No main window for placement $phase" }
            $hwnd = [IntPtr]$main.Current.NativeWindowHandle
            $outer = New-Object StohsVerifyNative+RECT
            $client = New-Object StohsVerifyNative+RECT
            if (-not [StohsVerifyNative]::GetWindowRect($hwnd,[ref]$outer) -or
                -not [StohsVerifyNative]::GetClientRect($hwnd,[ref]$client)) { throw 'Window geometry is unavailable' }
            $dpi = [StohsVerifyNative]::GetDpiForWindow($hwnd)
            if ($dpi -lt 96) { throw 'The runner did not report usable window DPI' }
            $width = [Math]::Round($client.Right * 96 / $dpi)
            $height = [Math]::Round($client.Bottom * 96 / $dpi)
            $matches = switch ($phase) {
                'Legacy' { $outer.Left -eq 180 -and $outer.Top -eq 120 -and $width -eq 700 -and $height -eq 520 }
                'Restart' { $outer.Left -eq 90 -and $outer.Top -eq 75 -and $savedSize -eq "$width, $height" }
                'OffScreen' {
                    $work = [System.Windows.Forms.Screen]::FromHandle($hwnd).WorkingArea
                    $outer.Left -ge $work.Left -and $outer.Top -ge $work.Top -and
                        $outer.Right -le $work.Right -and $outer.Bottom -le $work.Bottom
                }
                'Narrow' { $width -eq 480 -and $height -eq 400 }
            }
            Add-Check "MainWindowPlacement$phase" $(if ($matches) { 'PASS' } else { 'FAIL' }) "Origin=$($outer.Left),$($outer.Top), Client=$width x $height DIP, DPI=$dpi, SavedSize=$savedSize"
            if ($phase -eq 'Legacy') {
                if (-not [StohsVerifyNative]::MoveWindow($hwnd, 90, 75, 700, 520, $true)) { throw 'The runner could not move and resize the fixture' }
                Start-Sleep -Milliseconds 200
                if (-not [StohsVerifyNative]::GetClientRect($hwnd,[ref]$client)) { throw 'Moved client bounds unavailable' }
                $savedSize = "$([Math]::Round($client.Right * 96 / $dpi)), $([Math]::Round($client.Bottom * 96 / $dpi))"
                [StohsVerifyNative]::SaveWindowPng($hwnd, (Join-Path $OutDir 'placement-700x520.png')) | Out-Null
            }
            if ($phase -eq 'Narrow') {
                $moved = [StohsVerifyNative]::MoveWindow($hwnd, $outer.Left, $outer.Top, 240, 205, $true)
                $measured = [StohsVerifyNative]::GetClientRect($hwnd,[ref]$client) -and
                    [StohsVerifyNative]::GetWindowRect($hwnd,[ref]$outer)
                $width = [Math]::Round($client.Right * 96 / $dpi)
                $height = [Math]::Round($client.Bottom * 96 / $dpi)
                $limited = $moved -and $measured -and $width -eq 480 -and $height -eq 400
                Add-Check 'MainWindowMinimumResize' $(if ($limited) { 'PASS' } else { 'FAIL' }) "Requested=240x205 pixels, Client=$width x $height DIP, DPI=$dpi"
                $opened = $false
                for ($attempt = 0; $attempt -lt 35 -and -not $opened; $attempt++) {
                    $opened = Click-OwnedUiaControl $main 'Application settings'
                    if (-not $opened) { Start-Sleep -Milliseconds 100 }
                }
                $nav = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'MainMenuBuilder_ApplicationSettings')
                $combo = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ComboBox)
                $node = $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $nav)
                $language = $null
                for ($attempt = 0; $attempt -lt 30 -and -not $language; $attempt++) {
                    if ($opened) { $language = $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $combo) }
                    if (-not $language) { Start-Sleep -Milliseconds 100 }
                }
                $inside = $false
                if ($node -and $language) {
                    $navBounds = $node.Current.BoundingRectangle
                    $comboBounds = $language.Current.BoundingRectangle
                    $inside = $navBounds.Height * 96 / $dpi -ge 44 -and
                        $comboBounds.Left -ge $navBounds.Right -and $comboBounds.Right -lt $outer.Right
                }
                Add-Check 'NarrowSettingsLayout' $(if ($inside) { 'PASS' } else { 'FAIL' }) "SettingsOpened=$opened, TargetAndFieldInsideMinimumWindow=$inside"
                Dump-UiaDescendants $main (Join-Path $OutDir 'narrow-settings.txt')
                [StohsVerifyNative]::SaveWindowPng($hwnd, (Join-Path $OutDir 'narrow-settings.png')) | Out-Null
            }
        } finally {
            if (-not $process.HasExited) {
                $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
                $null = $stop.WaitForExit(3000)
                if (-not $process.WaitForExit(3000)) {
                    $process.Kill()
                    throw "Placement $phase did not exit cleanly"
                }
            }
        }
        if ($phase -eq 'Legacy') {
            $saved = Get-Content -LiteralPath $cfg -Raw | ConvertFrom-Json
            $savedMatches = $saved.MainFormPosition -eq '90, 75' -and $saved.MainFormSize -eq $savedSize
            Add-Check 'MainWindowPlacementPersist' $(if ($savedMatches) { 'PASS' } else { 'FAIL' }) "SavedPosition=$($saved.MainFormPosition), SavedSize=$($saved.MainFormSize)"
        }
    }
}

function Test-GlobalHotkeyBinding {
    $stage = Join-Path $WorkRoot 'GlobalHotkeyBinding'
    New-Item -ItemType Directory -Path $stage | Out-Null
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $profile = New-Item -Path (Join-Path $stage 'Stohs-Rust') -ItemType Directory
    '{"Language":"English","ShowStartScreen":false,"DisableHotkeys":false}' |
        Set-Content -LiteralPath (Join-Path $profile.FullName 'ApplicationConfig.json') -Encoding Ascii
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -PassThru
    $viewport = $null
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 10000
        if (-not $main) { throw 'No app window for global hotkey verification' }
        $ready = $false
        for ($attempt = 0; $attempt -lt 30 -and -not $ready; $attempt++) {
            $ready = Click-OwnedUiaControl $main 'Hotkey settings'
            if (-not $ready) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $ready) { throw 'Could not open hotkey settings' }
        Start-Sleep -Milliseconds 250
        if (-not (Click-OwnedUiaControl $main 'Ctrl + Print Screen')) { throw 'Could not begin binding the default region shortcut' }
        Start-Sleep -Milliseconds 200
        [StohsVerifyNative]::SendShortcut(0x2c, $false, $true, $false)
        Start-Sleep -Milliseconds 400
        $tree = Join-Path $OutDir 'hotkey-conflict.txt'
        Dump-UiaDescendants $main $tree
        $rejected = (Select-String -LiteralPath $tree -SimpleMatch 'This shortcut belongs to another Stohs action.') -and
            (Select-String -LiteralPath $tree -SimpleMatch "Name='Ctrl + Print Screen'")
        Add-Check 'HotkeyConflictKeepsBinding' $(if ($rejected) { 'PASS' } else { 'FAIL' }) "DuplicateRejectedAndOldBindingKept=$([bool]$rejected)"
        if (-not (Click-OwnedUiaControl $main 'Ctrl + Print Screen')) { throw 'Default region shortcut was not available after conflict' }
        Start-Sleep -Milliseconds 200
        [StohsVerifyNative]::SendShortcut(0x77, $true, $false, $true)
        Start-Sleep -Milliseconds 450
        Dump-UiaDescendants $main (Join-Path $OutDir 'hotkey-rebound.txt')
        $viewport = [StohsVerifyViewport]::Launch($false)
        [StohsVerifyNative]::SetForegroundWindow($viewport.ViewportHwnd) | Out-Null
        if ([StohsVerifyNative]::GetForegroundWindow() -ne $viewport.ViewportHwnd) { throw 'Background fixture did not acquire focus' }
        $sequence = Set-SentinelClipboard 23 17
        [StohsVerifyNative]::SendShortcut(0x77, $true, $false, $true)
        $overlay = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Region capture' -TimeoutMs 6500
        if (-not $overlay) { throw 'New global shortcut did not produce a capture overlay' }
        $rect = $viewport.Viewport
        [StohsVerifyNative]::DragRegion(($rect.Left + 20), ($rect.Top + 20), ($rect.Left + 140), ($rect.Top + 100))
        $image = $null
        for ($attempt = 0; $attempt -lt 50 -and -not $image; $attempt++) {
            if ($sequence -ne [StohsVerifyNative]::GetClipboardSequenceNumber()) { $image = [System.Windows.Forms.Clipboard]::GetImage() }
            if (-not $image) { Start-Sleep -Milliseconds 100 }
        }
        $configured = Get-Content -LiteralPath (Join-Path $profile.FullName 'HotkeysConfig.json') -Raw
        try {
            $passed = $image -and $image.Width -eq 121 -and $image.Height -eq 81 -and $configured -match 'F8'
            $size = if ($image) { "$($image.Width)x$($image.Height)" } else { 'missing' }
            Add-Check 'ReboundGlobalHotkeyCapture' $(if ($passed) { 'PASS' } else { 'FAIL' }) "Image=$size, BindingPersisted=$($configured -match 'F8')"
        } finally {
            if ($image) { $image.Dispose() }
        }
    } finally {
        if ($viewport) { $viewport.CloseFixture() }
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(3000)) { $process.Kill() }
        }
    }
}

function Test-ImageEditorHotkey {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'EditorHotkey')).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    '{"Hotkeys":[{"HotkeyInfo":{"Hotkey":"F8, Control, Alt"},"TaskSettings":{"Job":"ImageEditor"}}]}' |
        Set-Content -LiteralPath (Join-Path $profile 'HotkeysConfig.json') -Encoding Ascii
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -PassThru
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main) { throw 'The editor shortcut fixture did not launch' }
        [StohsVerifyNative]::SetForegroundWindow([IntPtr]$main.Current.NativeWindowHandle) | Out-Null
        [StohsVerifyNative]::SendShortcut(0x77, $true, $false, $true)
        $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 5000
        if (-not $editor) { throw 'The registered image editor shortcut did not open the editor' }
        $image = Read-EditorClipboardImage $editor
        try {
            $pass = $image.Width -eq 800 -and $image.Height -eq 500
            Add-Check 'ImageEditorGlobalHotkey' $(if ($pass) { 'PASS' } else { 'FAIL' }) "Shortcut=Ctrl+Alt+F8, CopiedCanvas=$($image.Width)x$($image.Height)"
        } finally { $image.Dispose() }
        [StohsVerifyNative]::PostMessage([IntPtr]$editor.Current.NativeWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        $mainHandle = [IntPtr]$main.Current.NativeWindowHandle
        [StohsVerifyNative]::PostMessage($mainHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        for ($attempt = 0; $attempt -lt 30 -and [StohsVerifyNative]::IsWindowVisible($mainHandle); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ([StohsVerifyNative]::IsWindowVisible($mainHandle)) { throw 'The main window did not hide before the IPC activation check' }
        $request = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-OpenMainWindow' -PassThru
        $null = $request.WaitForExit(3000)
        for ($attempt = 0; $attempt -lt 30 -and -not [StohsVerifyNative]::IsWindowVisible($mainHandle); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $shown = [StohsVerifyNative]::IsWindowVisible($mainHandle)
        Add-Check 'CliOpenMainWindow' $(if ($shown) { 'PASS' } else { 'FAIL' }) "SameWindowRestoredByIpc=$shown"
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(5000)) { $process.Kill() }
        }
    }
}

function Test-AutostartOwnership {
    $startup = [Environment]::GetFolderPath([Environment+SpecialFolder]::Startup, [Environment+SpecialFolderOption]::DoNotVerify)
    if (-not $startup) { throw 'The runner has no Startup folder' }
    $run = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    $legacyLink = Join-Path $startup 'Stohs.lnk'
    $process = $null
    $fixtureCreated = $false
    $linkHash = $null
    try {
        if ($run.GetValueNames() -contains 'Stohs' -or (Test-Path -LiteralPath $legacyLink)) {
            Add-Check 'AutostartOwnership' 'BLOCKED' 'The runner already has a Stohs startup entry'
            return
        }
        $stage = Join-Path $WorkRoot 'AutostartOwnership'
        New-Item -ItemType Directory -Path $stage | Out-Null
        $exe = Join-Path $stage 'Stohs.exe'
        Copy-Item -LiteralPath $stagedExe -Destination $exe
        New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
        # WScript uses a legacy path setter; keep its fake target separate from the Unicode package.
        $foreign = New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP "Legacy Stohs fixture $PID")
        $oldTarget = Join-Path $foreign.FullName 'Stohs.exe'
        Copy-Item -LiteralPath $stagedExe -Destination $oldTarget
        $oldCommand = ('"' + $oldTarget + '" -silent')
        $run.SetValue('Stohs', $oldCommand)
        $fixtureCreated = $true
        $process = Start-Process -FilePath $exe -ArgumentList '-NoHotkeys' -WorkingDirectory $stage -PassThru
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 10000
        if (-not $main) { throw 'No main window for autostart verification' }
        $opened = $false
        for ($attempt = 0; $attempt -lt 30 -and -not $opened; $attempt++) {
            $opened = Click-OwnedUiaControl $main 'Application settings'
            if (-not $opened) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $opened) { throw 'Application settings was unavailable' }
        $toggle = 'Run Stohs when Windows starts'
        Start-Sleep -Milliseconds 250
        if (-not (Click-OwnedUiaControl $main $toggle)) { throw 'Autostart control was unavailable' }
        Start-Sleep -Milliseconds 400
        $tree = Join-Path $OutDir 'autostart-foreign-entry.txt'
        Dump-UiaDescendants $main $tree
        $untouched = $run.GetValue('Stohs') -eq $oldCommand -and
            [bool](Select-String -LiteralPath $tree -SimpleMatch 'Another Stohs executable')
        Add-Check 'AutostartForeignRunPreserved' $(if ($untouched) { 'PASS' } else { 'FAIL' }) "OtherExecutablePreserved=$untouched"
        if (-not $untouched) { return }
        $run.DeleteValue('Stohs')
        New-Item -ItemType Directory -Path $startup -Force | Out-Null
        $shell = New-Object -ComObject WScript.Shell
        $shortcut = $shell.CreateShortcut($legacyLink)
        $shortcut.TargetPath = $oldTarget
        $shortcut.Arguments = '-silent'
        $shortcut.Save()
        $linkHash = (Get-FileHash -LiteralPath $legacyLink).Hash
        if (-not (Click-OwnedUiaControl $main $toggle)) { throw 'Could not request autostart with a legacy shortcut' }
        Start-Sleep -Milliseconds 400
        $linkPreserved = (Test-Path -LiteralPath $legacyLink) -and
            ((Get-FileHash -LiteralPath $legacyLink).Hash -eq $linkHash) -and
            ($null -eq $run.GetValue('Stohs'))
        Add-Check 'AutostartForeignShortcutPreserved' $(if ($linkPreserved) { 'PASS' } else { 'FAIL' }) "ShortcutHashPreserved=$linkPreserved"
        if (-not $linkPreserved) { return }
        Remove-Item -LiteralPath $legacyLink
        if (-not (Click-OwnedUiaControl $main $toggle)) { throw 'Could not enable autostart for the fixture' }
        Start-Sleep -Milliseconds 400
        $actual = $run.GetValue('Stohs')
        $created = $actual -in @(('"' + $exe + '" -silent'), ('"' + $process.MainModule.FileName + '" -silent'))
        Add-Check 'AutostartTargetsActualExecutable' $(if ($created) { 'PASS' } else { 'FAIL' }) "ExactTargetAndArguments=$created"
        if ($created) {
            if (-not (Click-OwnedUiaControl $main $toggle)) { throw 'Could not disable autostart for the fixture' }
            Start-Sleep -Milliseconds 400
            $disabled = $null -eq $run.GetValue('Stohs')
            Add-Check 'AutostartDisablesOwnEntry' $(if ($disabled) { 'PASS' } else { 'FAIL' }) "OwnRunEntryRemoved=$disabled"
        }
    } finally {
        if ($fixtureCreated) { $run.DeleteValue('Stohs', $false) }
        $run.Dispose()
        if ($linkHash -and (Test-Path -LiteralPath $legacyLink) -and (Get-FileHash -LiteralPath $legacyLink).Hash -eq $linkHash) {
            Remove-Item -LiteralPath $legacyLink
        }
        if ($process -and -not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(3000)) { $process.Kill() }
        }
    }
}

function Test-LoggingPrivacy {
    foreach ($disabled in @($true, $false)) {
        $stage = Join-Path $WorkRoot "Logging-$disabled"
        New-Item -ItemType Directory -Path $stage | Out-Null
        $exe = Join-Path $stage 'Stohs.exe'
        Copy-Item -LiteralPath $stagedExe -Destination $exe
        New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
        $profile = New-Item -ItemType Directory -Path (Join-Path $stage 'Stohs-Rust')
        @{DisableLogging = $disabled; AutoCleanupLogFiles = $true; CleanupKeepFileCount = 1} |
            ConvertTo-Json | Set-Content -LiteralPath (Join-Path $profile.FullName 'ApplicationConfig.json') -Encoding Ascii
        $logs = Join-Path $profile.FullName 'Logs'
        $otherFile = Join-Path $logs 'keep-this.txt'
        $oldLog = Join-Path $logs 'Stohs-Log-2000-01.txt'
        if (-not $disabled) {
            New-Item -ItemType Directory -Path $logs | Out-Null
            Set-Content -LiteralPath $oldLog -Value 'dated fixture'
            Set-Content -LiteralPath $otherFile -Value 'unrelated fixture'
        }
        $imageName = 'private synthetic path sentinel.png'
        $imagePath = Join-Path $stage $imageName
        Copy-Item -LiteralPath (Join-Path $WorkRoot 'selected image.png') -Destination $imagePath
        $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
        try {
            $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs' -TimeoutMs 10000
            if (-not $main) { throw 'Logging fixture main window did not appear' }
            $request = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ImageEditor',('"' + $imagePath + '"') -PassThru
            if (-not $request.WaitForExit(4000) -or $request.ExitCode -ne 0) { throw 'The secondary process did not forward the fixture request' }
            $editor = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Image editor' -TimeoutMs 10000
            if (-not $editor) { throw 'The primary process did not open the forwarded fixture' }
            [StohsVerifyNative]::PostMessage([IntPtr]$editor.Current.NativeWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(3000)
            if (-not $process.WaitForExit(4000)) { throw 'The logging fixture did not shut down' }
            if ($disabled) {
                $absent = -not (Test-Path -LiteralPath $logs)
                Add-Check 'LoggingOptOut' $(if ($absent) { 'PASS' } else { 'FAIL' }) "NoLogDirectory=$absent, ForwardedEditorOpened=True"
            } else {
                $files = @(Get-ChildItem -LiteralPath $logs -Filter 'Stohs-Log-*.txt' -File)
                $retained = $files.Count -eq 1 -and -not (Test-Path -LiteralPath $oldLog) -and (Test-Path -LiteralPath $otherFile)
                Add-Check 'LoggingRetention' $(if ($retained) { 'PASS' } else { 'FAIL' }) "MonthlyLogs=$($files.Count), UnrelatedFilePreserved=$(Test-Path -LiteralPath $otherFile)"
                $logged = $files | ForEach-Object { Get-Content -LiteralPath $_.FullName -Raw }
                $redacted = $logged -match 'IPC command received' -and -not ($logged -match [Regex]::Escape($imageName))
                Add-Check 'LoggingIpcPathRedacted' $(if ($redacted) { 'PASS' } else { 'FAIL' }) "ForwardedEditorOpened=True, LogContainsOnlyEvent=$redacted"
            }
        } finally {
            if (-not $process.HasExited) { $process.Kill() }
        }
    }
}

function Test-SettingsSaveRetry {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'SettingsSaveRetry')).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    $config = Join-Path $profile 'ApplicationConfig.json'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    '{"Language":"English","DefaultTaskSettings":{"AfterCaptureJob":"SaveImageToFile, CopyImageToClipboard"}}' |
        Set-Content -LiteralPath $config -Encoding ASCII
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
    $held = $null
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main) { throw 'Settings retry fixture main window did not open' }
        $held = [IO.File]::Open($config, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
        $original = Get-Content -LiteralPath $config -Raw
        if (-not (Click-OwnedUiaControl $main 'After capture tasks')) { throw 'Default tasks UI unavailable' }
        Start-Sleep -Milliseconds 150
        if (-not (Click-OwnedUiaControl $main 'Save image to file')) { throw 'Save task checkbox unavailable' }
        $failure = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Settings could not be saved')
        $failureNode = $null
        for ($attempt = 0; $attempt -lt 25 -and -not $failureNode; $attempt++) {
            $failureNode = $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $failure)
            if (-not $failureNode) { Start-Sleep -Milliseconds 100 }
        }
        $originalPreserved = (Get-Content -LiteralPath $config -Raw) -ceq $original
        if ($failureNode) {
            [StohsVerifyNative]::SaveWindowPng([IntPtr]$main.Current.NativeWindowHandle,
                (Join-Path $OutDir 'settings-save-blocked.png')) | Out-Null
        }
        $held.Dispose()
        $held = $null
        if (-not $failureNode -or -not (Invoke-UiaByName $main 'Retry save')) { throw 'The in-app save retry was unavailable' }
        $recovered = $false
        for ($attempt = 0; $attempt -lt 25 -and -not $recovered; $attempt++) {
            $saved = (Get-Content -LiteralPath $config -Raw | ConvertFrom-Json).DefaultTaskSettings.AfterCaptureJob
            $recovered = $saved -eq 'CopyImageToClipboard' -and
                -not $main.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $failure)
            if (-not $recovered) { Start-Sleep -Milliseconds 100 }
        }
        $passed = $originalPreserved -and $recovered
        Add-Check 'SettingsSaveRetry' $(if ($passed) { 'PASS' } else { 'FAIL' }) "OriginalPreserved=$originalPreserved, RetrySavedAndClearedWarning=$recovered, SavedTasks=$saved"
    } finally {
        if ($held) { $held.Dispose() }
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-AfterCaptureOverrideRestart {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'AfterCaptureOverrideRestart')).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    $appConfig = Join-Path $profile 'ApplicationConfig.json'
    $hotkeyConfig = Join-Path $profile 'HotkeysConfig.json'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    '{"Language":"English","DefaultTaskSettings":{"AfterCaptureJob":"CopyImageToClipboard","GeneralSettings":{"ShowToastNotificationAfterTaskCompleted":false}}}' |
        Set-Content -LiteralPath $appConfig -Encoding ASCII
    '{"Hotkeys":[{"HotkeyInfo":{"Hotkey":"F8, Control, Alt"},"TaskSettings":{"Job":"RectangleRegion","UseDefaultAfterCaptureJob":false,"AfterCaptureJob":"ShowAfterCaptureWindow, SaveImageToFile"}}]}' |
        Set-Content -LiteralPath $hotkeyConfig -Encoding ASCII
    $openPrompt = {
        param($Process)
        if (-not (Find-WindowByPidAndTitle -TargetPid $Process.Id -TitleSubstring $mainTitle -TimeoutMs 10000)) {
            throw 'The portable profile did not open'
        }
        [StohsVerifyNative]::SendShortcut([byte]0x77, $true, $false, $true)
        $overlay = Find-WindowByPidAndTitle -TargetPid $Process.Id -TitleSubstring 'Region capture' -TimeoutMs 8000
        if (-not $overlay) { throw 'The explicit capture hotkey did not open the region overlay' }
        $size = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize
        $x = [int]($size.Width / 4)
        $y = [int]($size.Height / 4)
        [StohsVerifyNative]::DragRegion($x, $y, ($x + 120), ($y + 80))
        $dialog = Find-WindowByPidAndTitle -TargetPid $Process.Id -TitleSubstring 'After capture' -TimeoutMs 6000
        if (-not $dialog) { throw 'The hotkey did not open the after-capture prompt' }
        return $dialog
    }
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -PassThru
    try {
        $before = Set-SentinelClipboard 23 17
        $dialog = & $openPrompt $process
        if (-not (Invoke-UiaByName $dialog 'Copy only')) { throw 'Copy only was unavailable' }
        $saved = $null
        for ($attempt = 0; $attempt -lt 40 -and -not $saved; $attempt++) {
            $task = (Get-Content -LiteralPath $hotkeyConfig -Raw | ConvertFrom-Json).Hotkeys[0].TaskSettings
            $flags = $task.AfterCaptureJob -split ', *'
            if (-not $task.UseDefaultAfterCaptureJob -and 'ShowAfterCaptureWindow' -in $flags -and
                'CopyImageToClipboard' -in $flags -and 'SaveImageToFile' -notin $flags) { $saved = $task }
            if (-not $saved) { Start-Sleep -Milliseconds 100 }
        }
        $copied = [StohsVerifyNative]::GetClipboardSequenceNumber() -ne $before
        $defaults = (Get-Content -LiteralPath $appConfig -Raw | ConvertFrom-Json).DefaultTaskSettings.AfterCaptureJob
        if (-not ($saved -and $copied -and $defaults -eq 'CopyImageToClipboard')) {
            throw "ExplicitOverrideSaved=$([bool]$saved), ClipboardChanged=$copied, DefaultTasks=$defaults"
        }
        $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
        $null = $stop.WaitForExit(4000)
        if (-not $process.WaitForExit(6000)) { throw 'The portable instance did not close before restart' }
        $process = Start-Process -FilePath $exe -WorkingDirectory $stage -PassThru
        $dialog = & $openPrompt $process
        if (-not (Invoke-UiaByName $dialog 'Cancel')) { throw 'The reopened prompt did not expose Cancel' }
        Add-Check 'AfterCaptureOverrideRestart' 'PASS' 'Copy only updated the explicit shortcut, preserved defaults, and the prompt reopened after restart'
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-SelectedWindowCapture {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'SelectedWindowCapture')).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    '{"Language":"English","DefaultTaskSettings":{"AfterCaptureJob":"CopyImageToClipboard","GeneralSettings":{"ShowToastNotificationAfterTaskCompleted":false}}}' |
        Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding ASCII
    $fixture = [StohsVerifyViewport]::Launch($false)
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main -or -not (Click-OwnedUiaControl $main 'Window')) { throw 'Could not open the window chooser' }
        $mainHandle = [IntPtr]$main.Current.NativeWindowHandle
        if ([StohsVerifyNative]::GetForegroundWindow() -ne $mainHandle) { throw 'Stohs was not foreground before selecting the fixture' }
        $before = Set-SentinelClipboard 23 17
        $clicked = $false
        for ($attempt = 0; $attempt -lt 24 -and -not $clicked; $attempt++) {
            $clicked = Click-OwnedUiaControl $main 'Synthetic scrolling viewport'
            if (-not $clicked) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $clicked) { throw 'Synthetic viewport was missing from the window chooser' }
        for ($attempt = 0; $attempt -lt 40 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before; $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $image = [System.Windows.Forms.Clipboard]::GetImage()
        try {
            $activated = [StohsVerifyNative]::GetForegroundWindow() -eq $fixture.ViewportHwnd
            $rightSize = $image -and $image.Width -ge $fixture.Viewport.Width -and
                $image.Width -le ($fixture.Viewport.Width + 80) -and $image.Height -ge $fixture.Viewport.Height -and
                $image.Height -le ($fixture.Viewport.Height + 110)
            $fixtureColor = $false
            if ($rightSize) {
                $background = [Drawing.Color]::FromArgb(29, 37, 51).ToArgb()
                for ($y = 0; $y -lt 100 -and -not $fixtureColor; $y++) {
                    $fixtureColor = $image.GetPixel(60, $y).ToArgb() -eq $background
                }
                $image.Save((Join-Path $OutDir 'selected-window-capture.png'), [Drawing.Imaging.ImageFormat]::Png)
            }
            $passed = $activated -and $rightSize -and $fixtureColor
            Add-Check 'SelectedWindowCapture' $(if ($passed) { 'PASS' } else { 'FAIL' }) "TargetForeground=$activated, WindowSized=$rightSize, FixturePixels=$fixtureColor"
        } finally { if ($image) { $image.Dispose() } }
    } finally {
        $fixture.CloseFixture()
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-ClipboardBusy {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'BusyClipboard')).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    '{"Language":"English","DefaultTaskSettings":{"AfterCaptureJob":"SaveImageToFile, CopyImageToClipboard","GeneralSettings":{"ShowToastNotificationAfterTaskCompleted":true,"DisableNotificationsOnFullscreen":false,"ToastWindowDuration":12,"ToastWindowLeftClickAction":"CloseNotification"}}}' |
        Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding ASCII
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main) { throw 'Busy clipboard fixture main window did not open' }
        $sentinel = Set-SentinelClipboard 23 17
        if (-not [StohsVerifyNative]::OpenClipboard([IntPtr]::Zero)) {
            Add-Check 'ClipboardBusyPreservesCapture' 'BLOCKED' 'Could not acquire the fixture clipboard before capture'
            return
        }
        $capturing = @{ MainPid = $process.Id; CaptureOverlayPng = $false; CancelWithEsc = $false; FixtureExe = $exe; FixtureRoot = $stage }
        $notice = $null
        try {
            $capture = Invoke-RegionCaptureCycle @capturing -Label 'BusyClipboard'
            $notice = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Clipboard copy failed' -TimeoutMs 5000
            if ($notice) {
                [StohsVerifyNative]::SaveWindowPng([IntPtr]$notice.Current.NativeWindowHandle,
                    (Join-Path $OutDir 'clipboard-busy-notification.png')) | Out-Null
            }
        } finally {
            if (-not [StohsVerifyNative]::CloseClipboard()) { throw 'Could not release the fixture clipboard' }
        }
        $files = @(Get-ChildItem -LiteralPath (Join-Path $profile 'Screenshots') -Recurse -File -Filter '*.png')
        $untouched = $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
        $saved = $files.Count -eq 1
        if ($saved) {
            $image = [Drawing.Bitmap]::new($files[0].FullName)
            try { $saved = $image.Width -eq 301 -and $image.Height -eq 201 } finally { $image.Dispose() }
        }
        $passed = $capture.Closed -and $untouched -and $saved -and [bool]$notice
        Add-Check 'ClipboardBusyPreservesCapture' $(if ($passed) { 'PASS' } else { 'FAIL' }) "ClipboardUnchanged=$untouched, ImageSaved=$saved, ErrorNotice=$([bool]$notice)"
        $retry = Invoke-RegionCaptureCycle @capturing -Label 'ReleasedClipboard'
        $retried = $retry.Closed -and $retry.ClipboardChanged -and $retry.ImgSize -eq '301x201'
        Add-Check 'ClipboardRecoversAfterContention' $(if ($retried) { 'PASS' } else { 'FAIL' }) "RetriedImage=$($retry.ImgSize)"
        $toast = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Screenshot saved' -TimeoutMs 5000
        if (-not $toast) {
            Add-Check 'CaptureSuccessToast' 'FAIL' 'The screenshot saved notification did not appear'
        } else {
            $handle = [IntPtr]$toast.Current.NativeWindowHandle
            $bounds = $toast.Current.BoundingRectangle
            $visible = -not $bounds.IsEmpty -and [StohsVerifyNative]::IsWindowVisible($handle)
            $hasPreview = $false
            $dismissed = $false
            if ($visible) {
                # A landscape capture uses most of the card height. A caption-only toast is much shorter.
                $hasPreview = $bounds.Height -gt ($bounds.Width * 0.55)
                $sample = [Drawing.Bitmap]::new([int]$bounds.Width, [int]$bounds.Height)
                $graphics = [Drawing.Graphics]::FromImage($sample)
                try {
                    $graphics.CopyFromScreen([int]$bounds.Left, [int]$bounds.Top, 0, 0, $sample.Size)
                    $sample.Save((Join-Path $OutDir 'capture-success-toast.png'), [Drawing.Imaging.ImageFormat]::Png)
                } finally {
                    $graphics.Dispose()
                    $sample.Dispose()
                }
                $x = [int]($bounds.Left + $bounds.Width / 2)
                $y = [int]($bounds.Top + $bounds.Height / 2)
                if ([StohsVerifyNative]::ClickOwned($handle, $x, $y)) {
                    for ($attempt = 0; $attempt -lt 20 -and [StohsVerifyNative]::IsWindowVisible($handle); $attempt++) {
                        Start-Sleep -Milliseconds 50
                    }
                    $dismissed = -not [StohsVerifyNative]::IsWindowVisible($handle)
                }
            }
            $passed = $visible -and $hasPreview -and $dismissed
            Add-Check 'CaptureSuccessToast' $(if ($passed) { 'PASS' } else { 'FAIL' }) "Visible=$visible, PreviewSized=$hasPreview, ClickDismissed=$dismissed"
        }
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-ClipboardPin {
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'ClipboardTools')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
    $fixture = $null
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main) { throw 'Clipboard tools main window did not open' }
        $image = [Drawing.Bitmap]::new(64, 48)
        $stream = [IO.MemoryStream]::new()
        try {
            for ($y = 12; $y -lt 36; $y++) {
                for ($x = 12; $x -lt 48; $x++) { $image.SetPixel($x, $y, [Drawing.Color]::FromArgb(194, 32, 54)) }
            }
            $image.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            $stream.Position = 0
            $data = [System.Windows.Forms.DataObject]::new()
            $data.SetData('PNG', $false, $stream)
            [System.Windows.Forms.Clipboard]::SetDataObject($data, $true)
        } finally {
            $image.Dispose()
            $stream.Dispose()
        }
        $formats = [System.Windows.Forms.Clipboard]::GetDataObject().GetFormats($false)
        if ('PNG' -notin $formats -or 'DeviceIndependentBitmap' -in $formats) { throw 'The test clipboard is not PNG-only' }
        $opened = $false
        for ($attempt = 0; $attempt -lt 25 -and -not $opened; $attempt++) {
            $opened = Click-OwnedUiaControl $main 'Tools'
            if (-not $opened) { Start-Sleep -Milliseconds 100 }
        }
        if (-not $opened) { throw 'Tools menu did not open' }
        Start-Sleep -Milliseconds 250
        if (-not (Click-OwnedUiaControl $main 'Pin from clipboard')) { throw 'Pin from clipboard action unavailable' }
        $pin = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs Pin' -TimeoutMs 8000
        if (-not $pin) { throw 'The executable did not read and pin the PNG-only clipboard' }
        $handle = [IntPtr]$pin.Current.NativeWindowHandle
        $fixture = [StohsVerifyViewport]::Launch($false)
        [StohsVerifyNative]::SetForegroundWindow($fixture.ViewportHwnd) | Out-Null
        if (-not (Wait-ViewportBackground $fixture)) { throw 'Pinned image background fixture was not visible' }
        $left = $fixture.Viewport.Left + 38
        $top = $fixture.Viewport.Top + 4
        if (-not [StohsVerifyNative]::MoveWindow($handle, $left, $top, 64, 48, $true)) { throw 'Could not position the pinned fixture' }
        Start-Sleep -Milliseconds 300
        $sample = [Drawing.Bitmap]::new(64, 48)
        $graphics = [Drawing.Graphics]::FromImage($sample)
        try {
            $graphics.CopyFromScreen($left, $top, 0, 0, $sample.Size)
            $opaque = $sample.GetPixel(24, 17)
            $transparent = $sample.GetPixel(4, 4)
            $match = $opaque.ToArgb() -eq [Drawing.Color]::FromArgb(194, 32, 54).ToArgb() -and
                $transparent.ToArgb() -eq [Drawing.Color]::FromArgb(29, 37, 51).ToArgb()
            Add-Check 'PinPngOnlyAndTransparentPixels' $(if ($match) { 'PASS' } else { 'FAIL' }) "Opaque=$opaque, BackdropThroughTransparentPixel=$transparent"
            $sample.Save((Join-Path $OutDir 'pinned-png-only.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $graphics.Dispose()
            $sample.Dispose()
        }
        [StohsVerifyNative]::SetForegroundWindow($handle) | Out-Null
        [StohsVerifyNative]::SendEscape()
        for ($attempt = 0; $attempt -lt 35 -and [StohsVerifyNative]::IsWindowVisible($handle); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $closed = -not [StohsVerifyNative]::IsWindowVisible($handle) -and -not $process.HasExited
        Add-Check 'PinEscapeClosesOnlyPin' $(if ($closed) { 'PASS' } else { 'FAIL' }) "PinClosedAndApplicationAlive=$closed"

        $fixture.CloseFixture()
        $fixture = $null

        $work = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        $originalWidth = [Math]::Min(32768, 2 * $work.Width)
        $originalHeight = 192
        [void](Set-SentinelClipboard $originalWidth $originalHeight)
        if (-not (Click-OwnedUiaControl $main 'Tools')) { throw 'Could not open Tools for the large pin' }
        Start-Sleep -Milliseconds 250
        if (-not (Click-OwnedUiaControl $main 'Pin from clipboard')) { throw 'Could not pin the large fixture' }
        $largePin = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Stohs Pin' -TimeoutMs 8000
        if (-not $largePin) { throw 'The large fixture did not open a pin' }
        $largeHandle = [IntPtr]$largePin.Current.NativeWindowHandle
        $rect = New-Object StohsVerifyNative+RECT
        if (-not [StohsVerifyNative]::GetWindowRect($largeHandle, [ref]$rect)) { throw 'Could not read large pin bounds' }
        $actual = [Drawing.Rectangle]::FromLTRB($rect.Left, $rect.Top, $rect.Right, $rect.Bottom)
        $area = [System.Windows.Forms.Screen]::FromRectangle($actual).WorkingArea
        $fits = $area.Contains($actual) -and $actual.Width -lt $originalWidth -and
            [Math]::Abs($actual.Height - ($actual.Width * $originalHeight / $originalWidth)) -le 1
        $sequence = Set-SentinelClipboard 23 17
        if ([StohsVerifyNative]::OpenClipboard([IntPtr]::Zero)) {
            $warning = $null
            try {
                if (-not [StohsVerifyNative]::PostMessage($largeHandle, 0x0111, [IntPtr]1001, [IntPtr]::Zero)) {
                    throw 'Could not request pin copy while the clipboard is locked'
                }
                $warning = Find-OwnedDialog $largePin $process.Id "Stohs $([char]0x2014) Clipboard copy failed"
                $untouched = [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $sequence
            } finally {
                if (-not [StohsVerifyNative]::CloseClipboard()) { throw 'Could not release the pin fixture clipboard' }
            }
            if ($warning) {
                $warningHandle = [IntPtr]$warning.Current.NativeWindowHandle
                [StohsVerifyNative]::SaveWindowPng($warningHandle, (Join-Path $OutDir 'pin-clipboard-busy.png')) | Out-Null
                if (-not (Invoke-UiaByName $warning 'OK')) { throw 'Could not dismiss the pin clipboard warning' }
                for ($attempt = 0; $attempt -lt 25 -and [StohsVerifyNative]::IsWindowVisible($warningHandle); $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                if ([StohsVerifyNative]::IsWindowVisible($warningHandle)) { throw 'The pin clipboard warning stayed open' }
            }
            $preserved = [StohsVerifyNative]::IsWindowVisible($largeHandle)
            $busyPassed = $warning -and $untouched -and $preserved
            Add-Check 'PinClipboardBusyFeedback' $(if ($busyPassed) { 'PASS' } else { 'FAIL' }) "Warning=$([bool]$warning), ClipboardUnchanged=$untouched, PinStillOpen=$preserved"
        } else {
            Add-Check 'PinClipboardBusyFeedback' 'BLOCKED' 'Could not lock the fixture clipboard for pin copy'
        }
        if (-not [StohsVerifyNative]::PostMessage($largeHandle, 0x0111, [IntPtr]1001, [IntPtr]::Zero)) { throw 'Could not copy the large pin image' }
        for ($attempt = 0; $attempt -lt 35 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $sequence; $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $copied = $false
        if ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $sequence) {
            $image = [System.Windows.Forms.Clipboard]::GetImage()
            if ($image) {
                try { $copied = $image.Width -eq $originalWidth -and $image.Height -eq $originalHeight }
                finally { $image.Dispose() }
            }
        }
        Add-Check 'LargePinFitsAndCopiesOriginal' $(if ($fits -and $copied) { 'PASS' } else { 'FAIL' }) "Bounds=$actual, WorkArea=$area, CopiedOriginal=$copied"
        if (-not [StohsVerifyNative]::PostMessage($largeHandle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'Could not close the large pin' }
        for ($attempt = 0; $attempt -lt 30 -and [StohsVerifyNative]::IsWindowVisible($largeHandle); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ([StohsVerifyNative]::IsWindowVisible($largeHandle)) { throw 'The large pin remained open' }

        $sentinel = 'Stohs pin clipboard text fixture'
        [System.Windows.Forms.Clipboard]::SetText($sentinel)
        if (-not (Click-OwnedUiaControl $main 'Tools')) { throw 'Could not reopen the Tools menu' }
        Start-Sleep -Milliseconds 250
        if (-not (Click-OwnedUiaControl $main 'Pin from clipboard')) {
            throw 'Could not open Pin from clipboard for the text-only fixture'
        }
        $errorDialog = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Could not pin image' -TimeoutMs 5000
        $textPreserved = [System.Windows.Forms.Clipboard]::GetText() -eq $sentinel
        if ($errorDialog) {
            $dialogHwnd = [IntPtr]$errorDialog.Current.NativeWindowHandle
            [StohsVerifyNative]::SaveWindowPng($dialogHwnd, (Join-Path $OutDir 'pin-clipboard-no-image.png')) | Out-Null
            [StohsVerifyNative]::SetForegroundWindow($dialogHwnd) | Out-Null
            [StohsVerifyNative]::SendEscape()
        }
        $reported = [bool]$errorDialog -and $textPreserved
        Add-Check 'PinClipboardWithoutImageReportsError' $(if ($reported) { 'PASS' } else { 'FAIL' }) "ErrorDialog=$([bool]$errorDialog), ClipboardPreserved=$textPreserved"
    } finally {
        if ($fixture) { $fixture.CloseFixture() }
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-ScreenColorPicker {
    $fixture = [StohsVerifyViewport]::Launch($false)
    $x = $fixture.Viewport.Left + 25
    $y = $fixture.Viewport.Top + 5
    $cases = @(
        @{ Name = 'ScreenColorPickerDefaultHex'; Ctrl = $false; Expected = '1D2533' },
        @{ Name = 'ScreenColorPickerDefaultCtrlRgb'; Ctrl = $true; Expected = '29, 37, 51' },
        @{ Name = 'ScreenColorPickerLegacyFormat'; Ctrl = $false; Expected = "Midnight blue 1d2533 @ ${x},${y}"; Legacy = '{"Format":"$name $hex @ $x,$y","InfoText":"$r255","ShowMagnifier":false}' },
        @{ Name = 'ScreenColorPickerEmptyFormat'; Ctrl = $false; Expected = 'clipboard sentinel'; Legacy = '{"Format":""}' }
    )
    try {
        foreach ($case in $cases) {
            $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot $case.Name)).FullName
            $exe = Join-Path $stage 'Stohs.exe'
            Copy-Item -LiteralPath $stagedExe -Destination $exe
            New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
            $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
            $config = '{"DefaultTaskSettings":{"GeneralSettings":{"PlaySoundAfterAction":false,"ShowToastNotificationAfterTaskCompleted":false}'
            if ($case.ContainsKey('Legacy')) { $config += ',"ToolsSettings":{"ScreenColorPickerOptions":' + $case.Legacy + '}' }
            ($config + '}}') | Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding ASCII
            $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
            try {
                $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
                if (-not $main) { throw 'Picker main window did not open' }
                [StohsVerifyNative]::SetForegroundWindow($fixture.ViewportHwnd) | Out-Null
                if (-not (Wait-ViewportBackground $fixture)) { throw 'Picker fixture was not visible' }
                [System.Windows.Forms.Clipboard]::SetText('clipboard sentinel')
                $request = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ScreenColorPicker' -PassThru
                $overlay = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Region capture' -TimeoutMs 8000
                if (-not $overlay) { throw 'Screen color picker did not open' }
                $null = $request.WaitForExit(3000)
                $oh = [IntPtr]$overlay.Current.NativeWindowHandle
                $clicked = if ($case.Ctrl) { [StohsVerifyNative]::CtrlClickOwned($oh, $x, $y) } else { [StohsVerifyNative]::ClickOwned($oh, $x, $y) }
                if (-not $clicked) { throw 'Picker did not own the fixture point' }
                for ($attempt = 0; $attempt -lt 30 -and [StohsVerifyNative]::IsWindowVisible($oh); $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                Start-Sleep -Milliseconds 250
                $color = [System.Windows.Forms.Clipboard]::GetText()
                $match = $color -ceq $case.Expected -and -not [StohsVerifyNative]::IsWindowVisible($oh)
                Add-Check $case.Name $(if ($match) { 'PASS' } else { 'FAIL' }) "Clipboard=$color; Expected=$($case.Expected)"
                if ($case.Name -eq 'ScreenColorPickerDefaultHex' -and $match) {
                    try {
                        foreach ($name in @('Tools', 'Color picker', 'Copy hex')) {
                            $clicked = $false
                            for ($attempt = 0; $attempt -lt 24 -and -not $clicked; $attempt++) {
                                $clicked = Invoke-UiaByName $main $name
                                if (-not $clicked) { Start-Sleep -Milliseconds 100 }
                            }
                            if (-not $clicked) { throw "Could not invoke $name in the color workbench" }
                        }
                        for ($attempt = 0; $attempt -lt 20 -and [System.Windows.Forms.Clipboard]::GetText() -eq $color; $attempt++) {
                            Start-Sleep -Milliseconds 50
                        }
                        $copied = [System.Windows.Forms.Clipboard]::GetText()
                        $sampleMatches = $copied -ceq '#1D2533'
                        Add-Check 'ScreenColorPickerUpdatesWorkbench' $(if ($sampleMatches) { 'PASS' } else { 'FAIL' }) "WorkbenchClipboard=$copied"
                    } catch {
                        Add-Check 'ScreenColorPickerUpdatesWorkbench' 'FAIL' $_.Exception.Message
                    }
                }
            } catch {
                Add-Check $case.Name 'FAIL' $_.Exception.Message
            } finally {
                if (-not $process.HasExited) {
                    $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
                    $null = $stop.WaitForExit(4000)
                    if (-not $process.WaitForExit(6000)) { $process.Kill() }
                }
            }
        }
    } finally {
        $fixture.CloseFixture()
    }
}

function Test-GalleryCombine([switch]$Configured, [switch]$Multiple) {
    $prefix = if ($Multiple) { 'GalleryMultiCombine' } elseif ($Configured) { 'GalleryLegacyCombine' } else { 'GalleryCombine' }
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot $prefix)).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    $task = @{
        AfterCaptureJob = 'SaveImageToFile, CopyImageToClipboard'
        CaptureSettings = @{ ShowCursor = $false }
        GeneralSettings = @{ ShowToastNotificationAfterTaskCompleted = $false }
    }
    if ($Configured) {
        $task.ToolsSettings = @{ ImageCombinerOptions = @{ Alignment = 'RightOrBottom'; Space = 3; AutoFillBackground = $false } }
    }
    @{ ShowStartScreen = $false; DefaultTaskSettings = $task } | ConvertTo-Json -Depth 6 |
        Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding Ascii
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
    $fixture = [StohsVerifyViewport]::Launch($false)
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main) { throw 'The gallery fixture main window did not appear' }
        $r = $fixture.Viewport
        $folder = Join-Path $profile 'Screenshots'
        $captures = @(@{X=30;Y=2;W=71;H=35}, @{X=150;Y=50;W=59;H=53})
        if ($Multiple) { $captures += @{X=30;Y=98;W=47;H=38} }
        $originals = @{}
        for ($i = 0; $i -lt $captures.Count; $i++) {
            $region = $captures[$i]
            [StohsVerifyNative]::SetForegroundWindow($fixture.ViewportHwnd) | Out-Null
            if (-not (Wait-ViewportBackground $fixture)) { throw 'The synthetic gallery fixture was not visibly rendered before capture' }
            $request = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-RectangleRegion' -PassThru
            $overlay = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Region capture' -TimeoutMs 10000
            if (-not $overlay) { throw 'Gallery capture overlay did not open' }
            $null = $request.WaitForExit(3000)
            $x = $r.Left + $region.X
            $y = $r.Top + $region.Y
            [StohsVerifyNative]::DragRegion($x, $y, ($x + $region.W - 1), ($y + $region.H - 1))
            $new = $null
            for ($attempt = 0; $attempt -lt 40 -and -not $new; $attempt++) {
                $new = Get-ChildItem -LiteralPath $folder -Filter '*.png' -File -Recurse -ErrorAction SilentlyContinue |
                    Where-Object { -not $originals.ContainsKey($_.FullName) } | Select-Object -First 1
                if (-not $new) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $new) { throw 'The gallery fixture did not save its source image' }
            $originals[$new.FullName] = (Get-FileHash -LiteralPath $new.FullName).Hash
        }
        $fixture.CloseFixture()
        $fixture = $null
        $activate = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-OpenMainWindow' -PassThru
        $null = $activate.WaitForExit(3500)
        $mainHandle = [IntPtr]$main.Current.NativeWindowHandle
        for ($attempt = 0; $attempt -lt 20 -and [StohsVerifyNative]::GetForegroundWindow() -ne $mainHandle; $attempt++) {
            [StohsVerifyNative]::SetForegroundWindow($mainHandle) | Out-Null
            Start-Sleep -Milliseconds 80
        }
        if ([StohsVerifyNative]::GetForegroundWindow() -ne $mainHandle) { throw 'The gallery did not regain focus after closing the synthetic viewport' }
        $tree = [System.Windows.Automation.TreeScope]::Descendants
        if ($Multiple) {
            foreach ($id in 1..3) {
                $byCard = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::AutomationIdProperty, "recent-capture-$id")
                $card = $null
                for ($attempt = 0; $attempt -lt 25 -and -not $card; $attempt++) {
                    $card = $main.FindFirst($tree, $byCard)
                    if (-not $card) { Start-Sleep -Milliseconds 100 }
                }
                if (-not $card) { throw "Gallery capture $id did not appear" }
                Show-UiaScrollItem $card
                $r = $card.Current.BoundingRectangle
                $x = [int]($r.Left + $r.Width * 0.5)
                $y = [int]($r.Top + $r.Height * 0.45)
                $clicked = if ($id -eq 1) { [StohsVerifyNative]::ClickOwned($mainHandle, $x, $y) } else { [StohsVerifyNative]::CtrlClickOwned($mainHandle, $x, $y) }
                if (-not $clicked) { throw "Gallery capture $id did not own its selection point" }
                Start-Sleep -Milliseconds 150
            }
            $before = [StohsVerifyNative]::GetClipboardSequenceNumber()
            if (-not [StohsVerifyNative]::RightClickOwned($mainHandle, $x, $y)) { throw 'Gallery selection context menu did not open' }
            foreach ($label in @('Combine selected captures', 'Horizontally')) {
                $clicked = $false
                for ($attempt = 0; $attempt -lt 20 -and -not $clicked; $attempt++) {
                    $clicked = Click-OwnedUiaControl $main $label
                    if (-not $clicked) { Start-Sleep -Milliseconds 100 }
                }
                if (-not $clicked) { throw "Missing gallery context action $label" }
            }
            for ($attempt = 0; $attempt -lt 35 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before; $attempt++) {
                Start-Sleep -Milliseconds 100
            }
            if ([StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before) { throw 'Gallery selection did not copy the combined image' }
            $joined = [System.Windows.Forms.Clipboard]::GetImage()
            if (-not $joined) { throw 'Gallery selection result was unavailable' }
            try {
                $ordered = $joined.Width -eq 177 -and $joined.Height -eq 53 -and
                    $joined.GetPixel(1, 1).ToArgb() -eq [Drawing.Color]::FromArgb(29, 37, 51).ToArgb() -and
                    $joined.GetPixel(74, 1).ToArgb() -eq [Drawing.Color]::FromArgb(151, 199, 133).ToArgb() -and
                    $joined.GetPixel(133, 1).ToArgb() -eq [Drawing.Color]::FromArgb(74, 184, 64).ToArgb()
                $kept = @(foreach ($path in $originals.Keys) { if ((Get-FileHash -LiteralPath $path).Hash -eq $originals[$path]) { $path } }).Count
                Add-Check 'GalleryMultiCombine' $(if ($ordered -and $kept -eq 3) { 'PASS' } else { 'FAIL' }) "Size=$($joined.Width)x$($joined.Height), InSelectionOrder=$ordered, SourceHashesUnchanged=$kept/3"
                $joined.Save((Join-Path $OutDir 'gallery-multi-combine.png'), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $joined.Dispose() }
            return
        }
        $firstId = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'recent-capture-1')
        $secondId = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'recent-capture-2')
        foreach ($horizontal in @($true, $false)) {
            $first = $null; $second = $null
            for ($attempt = 0; $attempt -lt 30 -and -not ($first -and $second); $attempt++) {
                $first = $main.FindFirst($tree, $firstId)
                $second = $main.FindFirst($tree, $secondId)
                if (-not ($first -and $second)) { Start-Sleep -Milliseconds 100 }
            }
            $direction = if ($horizontal) { 'Horizontal' } else { 'Vertical' }
            if (-not ($first -and $second)) {
                Dump-UiaDescendants $main (Join-Path $OutDir 'gallery-cards.txt')
                throw 'The two captured gallery cards are unavailable'
            }
            $from = $first.Current.BoundingRectangle
            $to = $second.Current.BoundingRectangle
            $fx = [int]($from.Left + $from.Width * 0.5)
            $fy = [int]($from.Top + $from.Height * 0.45)
            $tx = [int]($to.Left + $to.Width * $(if ($horizontal) { 0.75 } else { 0.25 }))
            $ty = [int]($to.Top + $to.Height * 0.45)
            $before = [StohsVerifyNative]::GetClipboardSequenceNumber()
            [StohsVerifyNative]::DragRegion($fx, $fy, $tx, $ty)
            for ($attempt = 0; $attempt -lt 35 -and [StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before; $attempt++) {
                Start-Sleep -Milliseconds 100
            }
            if ([StohsVerifyNative]::GetClipboardSequenceNumber() -eq $before) { throw "Gallery $direction drag did not produce a new image" }
            $joined = [System.Windows.Forms.Clipboard]::GetImage()
            if (-not $joined) { throw 'The combined image was unavailable' }
            try {
                $gap = if ($Configured) { 3 } else { 0 }
                $validSize = if ($horizontal) { $joined.Width -eq (130 + $gap) -and $joined.Height -eq 53 } else { $joined.Width -eq 71 -and $joined.Height -eq (88 + $gap) }
                $pixels = $false
                if ($validSize) {
                    $origin = $joined.GetPixel(1, $(if ($horizontal -and $Configured) { 19 } else { 1 }))
                    $other = if ($horizontal) {
                        $joined.GetPixel(74 + $gap, 1)
                    } else {
                        $joined.GetPixel($(if ($Configured) { 13 } else { 1 }), 38 + $gap)
                    }
                    $pixels = $origin.ToArgb() -eq [Drawing.Color]::FromArgb(29, 37, 51).ToArgb() -and
                        $other.ToArgb() -eq [Drawing.Color]::FromArgb(151, 199, 133).ToArgb()
                }
                Add-Check "${prefix}$direction" $(if ($validSize -and $pixels) { 'PASS' } else { 'FAIL' }) "Size=$($joined.Width)x$($joined.Height), OrderedSourcePixels=$pixels"
                $imageName = if ($Configured) { "gallery-combine-legacy-$direction.png" } else { "gallery-combine-$direction.png" }
                $joined.Save((Join-Path $OutDir $imageName), [Drawing.Imaging.ImageFormat]::Png)
            } finally { $joined.Dispose() }
        }
        $matches = @(foreach ($path in $originals.Keys) { if ((Get-FileHash -LiteralPath $path).Hash -eq $originals[$path]) { $path } }).Count
        Add-Check "${prefix}KeepsInputs" $(if ($matches -eq 2) { 'PASS' } else { 'FAIL' }) "UnchangedSources=$matches/2"
    } finally {
        if ($fixture) { $fixture.CloseFixture() }
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-TrayExplorerRecovery {
    $taskbar = [StohsVerifyNative]::FindWindow('Shell_TrayWnd', $null)
    if ($taskbar -eq [IntPtr]::Zero) {
        Add-Check 'TrayExplorerRecovery' 'BLOCKED' 'The runner has no interactive Explorer taskbar'
        return
    }
    $stage = (New-Item -ItemType Directory (Join-Path $WorkRoot 'TrayFixture')).FullName
    $profile = (New-Item -ItemType Directory (Join-Path $stage 'Stohs-Rust')).FullName
    $exe = Join-Path $stage 'Stohs.exe'
    Copy-Item -LiteralPath $stagedExe -Destination $exe
    New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
    '{"ShowTray":true,"TrayLeftClickAction":"OpenMainWindow","TrayLeftDoubleClickAction":"OpenMainWindow"}' |
        Set-Content -LiteralPath (Join-Path $profile 'ApplicationConfig.json') -Encoding Ascii
    $process = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-NoHotkeys' -PassThru
    try {
        $main = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
        if (-not $main) { throw 'Tray fixture main window did not open' }
        $mainHandle = [IntPtr]$main.Current.NativeWindowHandle
        $ctrl = [StohsVerifyNative]::FindProcessWindow([uint32]$process.Id, 'StohsController')
        if ($ctrl -eq [IntPtr]::Zero) { throw 'The fixture did not expose its hidden tray controller' }
        $bounds = New-Object StohsVerifyNative+RECT
        $registered = [StohsVerifyNative]::FindTrayIcon($ctrl, [ref]$bounds)
        Add-Check 'TrayRegistersWithExplorer' $(if ($registered) { 'PASS' } else { 'FAIL' }) "ShellFoundIcon=$registered"
        if (-not $registered) { return }
        [uint32]$shellPid = 0
        $null = [StohsVerifyNative]::GetWindowThreadProcessId($taskbar, [ref]$shellPid)
        $shell = Get-Process -Id $shellPid
        if ($shell.Path -ne (Join-Path $env:windir 'explorer.exe') -or $shell.SessionId -ne $process.SessionId) {
            Add-Check 'TrayExplorerRecovery' 'BLOCKED' 'The taskbar owner is outside the disposable interactive session'
            return
        }
        [StohsVerifyNative]::PostMessage($mainHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        for ($attempt = 0; $attempt -lt 30 -and [StohsVerifyNative]::IsWindowVisible($mainHandle); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $hidden = -not [StohsVerifyNative]::IsWindowVisible($mainHandle) -and -not $process.HasExited
        Add-Check 'TrayHideOnClose' $(if ($hidden) { 'PASS' } else { 'FAIL' }) "HiddenAndAlive=$hidden"
        if (-not $hidden) { return }

        $shell.Kill()
        if (-not $shell.WaitForExit(8000)) { throw 'The disposable Explorer did not stop' }
        Start-Sleep -Milliseconds 1200
        if ([StohsVerifyNative]::FindWindow('Shell_TrayWnd', $null) -eq [IntPtr]::Zero) {
            Start-Process -FilePath (Join-Path $env:windir 'explorer.exe')
        }
        [uint32]$restoredPid = 0
        $restored = $false
        for ($attempt = 0; $attempt -lt 120 -and -not $restored; $attempt++) {
            $taskbar = [StohsVerifyNative]::FindWindow('Shell_TrayWnd', $null)
            if ($taskbar -ne [IntPtr]::Zero) {
                $null = [StohsVerifyNative]::GetWindowThreadProcessId($taskbar, [ref]$restoredPid)
                $restored = $restoredPid -ne $shellPid -and [StohsVerifyNative]::FindTrayIcon($ctrl, [ref]$bounds)
            }
            if (-not $restored) { Start-Sleep -Milliseconds 100 }
        }
        $status = if ($restored) { 'PASS' } elseif ($restoredPid -eq 0 -or $restoredPid -eq $shellPid) { 'BLOCKED' } else { 'FAIL' }
        Add-Check 'TrayExplorerRecovery' $status "ExplorerBefore=$shellPid, ExplorerAfter=$restoredPid, RestoredIcon=$restored, AppPid=$($process.Id)"
        Get-ChildItem (Join-Path $profile 'Logs') -Filter 'Stohs-Log-*.txt' -ErrorAction SilentlyContinue |
            Select-String -Pattern 'Taskbar recreated:' |
            ForEach-Object { $_.Line } |
            Set-Content -LiteralPath (Join-Path $OutDir 'tray-explorer-registration.txt')
        if (-not $restored) { return }

        $x = [int](($bounds.Left + $bounds.Right) / 2)
        $y = [int](($bounds.Top + $bounds.Bottom) / 2)
        $taskbarUI = [System.Windows.Automation.AutomationElement]::FromHandle($taskbar)
        $item = [System.Windows.Automation.AutomationElement]::FromPoint([Windows.Point]::new($x, $y))
        $clicked = $false
        if ($item -and $item.Current.Name -eq 'Stohs' -and $item.Current.ProcessId -eq $restoredPid) {
            $clicked = [StohsVerifyNative]::ClickOwned($taskbar, $x, $y)
        }
        if (-not $clicked -and (Click-OwnedUiaControl $taskbarUI 'Show Hidden Icons')) {
            $explorerOwner = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$restoredPid)
            $rootUI = [System.Windows.Automation.AutomationElement]::RootElement
            for ($attempt = 0; $attempt -lt 25 -and -not $clicked; $attempt++) {
                $explorerWindows = $rootUI.FindAll([System.Windows.Automation.TreeScope]::Children, $explorerOwner)
                foreach ($presenter in $explorerWindows) {
                    if ($presenter.Current.NativeWindowHandle -eq 0 -or $presenter.Current.IsOffscreen) { continue }
                    if (Click-OwnedUiaControl $presenter 'Stohs') {
                        $clicked = $true
                        break
                    }
                }
                if (-not $clicked) { Start-Sleep -Milliseconds 100 }
            }
        }
        if (-not $clicked) {
            Dump-UiaDescendants $taskbarUI (Join-Path $OutDir 'tray-explorer-taskbar.txt')
            Add-Check 'TrayReopenWindow' 'BLOCKED' 'Explorer did not expose a clickable Stohs target in the taskbar or overflow'
            return
        }
        for ($attempt = 0; $attempt -lt 30 -and -not [StohsVerifyNative]::IsWindowVisible($mainHandle); $attempt++) {
            Start-Sleep -Milliseconds 100
        }
        $reopened = [StohsVerifyNative]::IsWindowVisible($mainHandle) -and -not $process.HasExited
        Add-Check 'TrayReopenWindow' $(if ($reopened) { 'PASS' } else { 'FAIL' }) "SameMainWindowReopened=$reopened"
        Get-ChildItem (Join-Path $profile 'Logs') -Filter 'Stohs-Log-*.txt' -ErrorAction SilentlyContinue |
            Select-String -Pattern 'Tray click:' |
            ForEach-Object { $_.Line } |
            Set-Content -LiteralPath (Join-Path $OutDir 'tray-explorer-clicks.txt')
    } finally {
        if (-not $process.HasExited) {
            $stop = Start-Process -FilePath $exe -WorkingDirectory $stage -ArgumentList '-ExitStohs' -PassThru
            $null = $stop.WaitForExit(4000)
            if (-not $process.WaitForExit(6000)) { $process.Kill() }
        }
    }
}

function Test-CaptureViewport([ValidateSet('ScrollingCapture', 'ScrollingStickyEdges', 'ScrollingNoMovement', 'GifRecording', 'GifRecordingHotkeys', 'GifCountdownAbort', 'Mp4Recording', 'Mp4PauseResume', 'Mp4RecordingHotkeys', 'Mp4Abort', 'Mp4LoopbackAudio', 'Mp4MissingAudioDevice')][string]$Name) {
    $loopback = $Name -eq 'Mp4LoopbackAudio'
    $missingAudio = $Name -eq 'Mp4MissingAudioDevice'
    $recordingHotkeys = $Name -in @('Mp4RecordingHotkeys', 'GifRecordingHotkeys')
    if ($loopback -and [StohsVerifyNative]::waveOutGetNumDevs() -eq 0) {
        Add-Check $Name 'BLOCKED' 'The Windows desktop exposes no playback device for a synthetic loopback signal'
        return
    }
    $recording = $Name -notlike 'Scrolling*'
    $sticky = $Name -eq 'ScrollingStickyEdges'
    $stationary = $Name -eq 'ScrollingNoMovement'
    $kind = if ($Name -like 'Gif*') { 'GIF' } else { 'MP4' }
    $switch = switch ($kind) {
        GIF { '-ScreenRecorderGIF' }
        MP4 {
            if ($recording) { '-ScreenRecorder' } else { '-ScrollingCapture' }
        }
    }
    $fixture = [StohsVerifyViewport]::Launch($recording, $sticky, $stationary)
    $process = $null
    $sound = $null
    $status = 'FAIL'
    $detail = 'The fixture did not produce an output'
    try {
        $stage = Join-Path $WorkRoot $name
        New-Item -ItemType Directory -Path $stage | Out-Null
        $viewportExe = Join-Path $stage 'Stohs.exe'
        Copy-Item -LiteralPath $stagedExe -Destination $viewportExe
        New-Item -ItemType File -Path (Join-Path $stage 'Portable') | Out-Null
        $profile = New-Item -Path (Join-Path $stage 'Stohs-Rust') -ItemType Directory
        $captureSettings = @{
            RegionCaptureOptions=@{QuickCapture=$false; MultiRegionMode=$true}
        }
        if ($recording) {
            $captureSettings += @{
                ScreenRecordSystemAudio=($loopback -or $missingAudio)
                ScreenRecordSystemAudioDeviceId=$(if ($missingAudio) { 'stohs-test-nonexistent-audio-endpoint' } else { '' })
                ScreenRecordMicrophone=$false
                ScreenRecordShowBar=$true
                ScreenRecordAskConfirmationOnAbort=$true
                ScreenRecordStartDelayEnabled=($Name -eq 'GifCountdownAbort')
                ScreenRecordStartDelay=8
            }
        }
        @{DefaultTaskSettings=@{CaptureSettings=$captureSettings}} |
            ConvertTo-Json -Depth 5 |
            Set-Content -LiteralPath (Join-Path $profile.FullName 'ApplicationConfig.json') -Encoding Ascii
        $sentinel = Set-SentinelClipboard 23 17
        [StohsVerifyNative]::SetForegroundWindow($fixture.ViewportHwnd) | Out-Null
        $arguments = if ($recordingHotkeys) { @('-Silent') } else { @('-Silent', $switch, '-NoHotkeys') }
        $process = Start-Process -FilePath $viewportExe -ArgumentList $arguments -WorkingDirectory $stage -PassThru
        if ($recordingHotkeys) {
            if (-not $process.WaitForInputIdle(10000)) { throw "Stohs did not enter its message loop for the $kind recording hotkey" }
            Start-Sleep -Milliseconds 550
            if (-not (Wait-ViewportBackground $fixture -Animated)) { throw 'The synthetic viewport did not own foreground before the recording hotkey' }
            [StohsVerifyNative]::SendShortcut(0x2c, ($kind -eq 'GIF'), $true, $false)
        }
        $region = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Region capture' -TimeoutMs 10000
        if (-not $region) {
            $detail = 'The region selection window did not open'
            return
        }
        $rect = $fixture.Viewport
        $x1 = $rect.X + 12; $y1 = $rect.Y + 12
        $x2 = $rect.Right - 13; $y2 = $rect.Bottom - 13
        [StohsVerifyNative]::SetForegroundWindow([IntPtr]$region.Current.NativeWindowHandle) | Out-Null
        [StohsVerifyNative]::DragRegion($x1, $y1, $x2, $y2)
        if ($recording) {
            $outFolder = Join-Path $stage 'Stohs-Rust/Screenshots'
            if ($missingAudio) {
                $errorWindow = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Recording interrupted' -TimeoutMs 8000
                if (-not $errorWindow) { throw 'Unavailable audio device did not produce a recording error' }
                $errorEvidence = Join-Path $OutDir 'mp4-missing-audio-endpoint.txt'
                Dump-UiaDescendants $errorWindow $errorEvidence
                $reported = [bool](Select-String -LiteralPath $errorEvidence -SimpleMatch 'open system audio')
                $remaining = @(Get-ChildItem -LiteralPath $outFolder -File -Force -Recurse -ErrorAction SilentlyContinue).Count
                $passed = $reported -and $remaining -eq 0 -and -not $process.HasExited -and
                    $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
                $status = if ($passed) { 'PASS' } else { 'FAIL' }
                $detail = "AudioErrorReported=$reported, RemainingFiles=$remaining, ApplicationAlive=$(-not $process.HasExited)"
                [StohsVerifyNative]::SetForegroundWindow([IntPtr]$errorWindow.Current.NativeWindowHandle) | Out-Null
                [StohsVerifyNative]::SendEscape()
                try {
                    Test-RecordingDeviceSettings $process $viewportExe $stage $profile.FullName
                } catch {
                    Add-Check 'RecordingDefaultDeviceSelection' 'FAIL' $_.Exception.Message
                }
                return
            }
            $controls = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring "$kind recording" -TimeoutMs 8000
            if (-not $controls) {
                $detail = "The $kind recording controls did not open"
                return
            }
            $controlHwnd = [IntPtr]$controls.Current.NativeWindowHandle
            if ($Name -ne 'GifCountdownAbort') {
                $ready = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::NameProperty, 'Stop recording')
                $active = $false
                for ($attempt = 0; $attempt -lt 100 -and -not $active; $attempt++) {
                    if (-not [StohsVerifyNative]::IsWindowVisible($controlHwnd)) { break }
                    $stopButton = $controls.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $ready)
                    $active = $stopButton -and $stopButton.Current.IsEnabled
                    if (-not $active) { Start-Sleep -Milliseconds 100 }
                }
                if (-not $active) {
                    if ([StohsVerifyNative]::IsWindowVisible($controlHwnd)) {
                        Dump-UiaDescendants $controls (Join-Path $OutDir "$Name-start-unresolved.txt")
                    }
                    $errorWindow = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Recording interrupted' -TimeoutMs 1200
                    if ($errorWindow) { Dump-UiaDescendants $errorWindow (Join-Path $OutDir "$Name-start-error.txt") }
                    Get-ChildItem -LiteralPath $outFolder -File -Force -Recurse -ErrorAction SilentlyContinue |
                        Select-Object Name,Length | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir "$Name-staging.json")
                    throw "No first $kind frame was reported as ready"
                }
            }
            if ($Name -in @('GifCountdownAbort','Mp4Abort')) {
                if ($Name -eq 'Mp4Abort') {
                    $temporary = $null
                    for ($attempt = 0; $attempt -lt 40 -and -not $temporary; $attempt++) {
                        $temporary = Get-ChildItem -LiteralPath $outFolder -Filter '.tmp*.mp4' -File -Recurse -ErrorAction SilentlyContinue |
                            Select-Object -First 1
                        if (-not $temporary) { Start-Sleep -Milliseconds 100 }
                    }
                    if (-not $temporary) { throw 'No temporary MP4 before active recording abort' }
                }
                Dump-UiaDescendants $controls (Join-Path $OutDir "$Name-controls.txt")
                if ($Name -eq 'GifCountdownAbort' -and
                    -not (Select-String -LiteralPath (Join-Path $OutDir "$Name-controls.txt") -SimpleMatch 'Starting GIF recording')) {
                    throw 'Abort fixture missed the GIF countdown'
                }
                if (-not (Click-OwnedUiaControl $controls 'Abort')) { throw 'Recording abort button unavailable' }
                $discarded = $false
                for ($attempt = 0; $attempt -lt 30; $attempt++) {
                    if (Click-OwnedUiaControl $controls 'Discard') { $discarded = $true; break }
                    Start-Sleep -Milliseconds 100
                }
                if (-not $discarded) {
                    Dump-UiaDescendants $controls (Join-Path $OutDir "$Name-abort-unresolved.txt")
                    throw 'Abort did not show confirmation with Discard'
                }
                for ($attempt = 0; $attempt -lt 50 -and [StohsVerifyNative]::IsWindowVisible($controlHwnd); $attempt++) {
                    Start-Sleep -Milliseconds 100
                }
                $remaining = @(Get-ChildItem -LiteralPath $outFolder -File -Force -Recurse -ErrorAction SilentlyContinue).Count
                $closed = -not [StohsVerifyNative]::IsWindowVisible($controlHwnd)
                $copyIntact = $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
                $status = if ($closed -and $remaining -eq 0 -and $copyIntact -and -not $process.HasExited) { 'PASS' } else { 'FAIL' }
                $detail = "ControlsClosed=$closed, RemainingFiles=$remaining, ClipboardUnchanged=$copyIntact, ProcessAlive=$(-not $process.HasExited)"
                return
            }
            if ($recordingHotkeys) {
                [StohsVerifyNative]::SetForegroundWindow($fixture.ViewportHwnd) | Out-Null
                if ([StohsVerifyNative]::GetForegroundWindow() -ne $fixture.ViewportHwnd -and
                    -not [StohsVerifyNative]::ClickOwned($fixture.ViewportHwnd, ($rect.Right - 8), ($rect.Bottom - 8))) {
                    throw 'The synthetic viewport did not own foreground for the recorder hotkeys'
                }
                for ($attempt = 0; $attempt -lt 15 -and [StohsVerifyNative]::GetForegroundWindow() -ne $fixture.ViewportHwnd; $attempt++) {
                    Start-Sleep -Milliseconds 50
                }
                if ([StohsVerifyNative]::GetForegroundWindow() -ne $fixture.ViewportHwnd) {
                    throw 'The renderer controls still own foreground after the viewport click'
                }
                Start-Sleep -Milliseconds 1000
            } elseif ($Name -eq 'Mp4PauseResume') {
                Start-Sleep -Milliseconds 550
                if (-not (Click-OwnedUiaControl $controls 'Pause')) { throw 'MP4 pause unavailable' }
                Start-Sleep -Milliseconds 3000
                Dump-UiaDescendants $controls (Join-Path $OutDir 'mp4-paused-controls.txt')
                if (-not (Click-OwnedUiaControl $controls 'Resume')) { throw 'MP4 resume unavailable after pause' }
                Start-Sleep -Milliseconds 550
            } else {
                if ($loopback) {
                    $wav = Join-Path $stage 'synthetic-loopback-tone.wav'
                    [StohsVerifyNative]::WriteLoopbackTone($wav)
                    $sound = [System.Media.SoundPlayer]::new($wav)
                    $sound.Load()
                    $sound.PlayLooping()
                }
                Start-Sleep -Milliseconds 1250
            }
            if ($recordingHotkeys) {
                if ([StohsVerifyNative]::GetForegroundWindow() -ne $fixture.ViewportHwnd) {
                    throw 'Stohs took foreground before the background Stop shortcut'
                }
                [StohsVerifyNative]::SendShortcut(0x2c, ($kind -eq 'GIF'), $true, $false)
            } else {
                $stop = Start-Process -FilePath $viewportExe -ArgumentList '-StopScreenRecording' -WorkingDirectory $stage -PassThru
                $null = $stop.WaitForExit(3500)
            }
            if ($sound) { $sound.Stop() }
            $file = $null
            $extension = $kind.ToLowerInvariant()
            for ($attempt = 0; $attempt -lt 70 -and -not $file; $attempt++) {
                $file = Get-ChildItem -LiteralPath $outFolder -Filter "*.$extension" -File -Recurse -ErrorAction SilentlyContinue |
                    Where-Object { $_.Name -notlike '.tmp*' } | Select-Object -First 1
                if (-not $file) { Start-Sleep -Milliseconds 100 }
            }
            if (-not $file) {
                $detail = "Stopping the recording did not commit a $kind file"
                $errorWindow = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Recording interrupted' -TimeoutMs 1200
                if ($errorWindow) { Dump-UiaDescendants $errorWindow (Join-Path $OutDir "$extension-recording-error.txt") }
                return
            }
            $evidenceName = if ($Name -eq 'Mp4PauseResume') { 'mp4-pause-resume' } elseif ($recordingHotkeys) { "$extension-background-hotkeys" } elseif ($loopback) { 'mp4-loopback-audio' } else { "$extension-recording" }
            Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $OutDir "$evidenceName-fixture.$extension")
            if ($kind -eq 'GIF') {
                $decoded = [System.Drawing.Image]::FromFile($file.FullName)
                try {
                    $times = [System.Drawing.Imaging.FrameDimension]::Time
                    $frames = $decoded.GetFrameCount($times)
                    $matchingSize = $decoded.Width -eq ($x2 - $x1 + 1) -and $decoded.Height -eq ($y2 - $y1 + 1)
                    $status = if ($frames -gt 3 -and $matchingSize) { 'PASS' } else { 'FAIL' }
                    $detail = "DecodedFrames=$frames, Size=$($decoded.Width)x$($decoded.Height), ExpectedSize=$matchingSize"
                } finally { $decoded.Dispose() }
            } elseif (-not $env:STOHS_TEST_FFPROBE -or -not (Test-Path -LiteralPath $env:STOHS_TEST_FFPROBE)) {
                $status = 'BLOCKED'
                $detail = 'An independent decoder is unavailable'
            } else {
                $probed = & $env:STOHS_TEST_FFPROBE -v error -count_frames -show_streams -show_format -of json $file.FullName
                if ($LASTEXITCODE -ne 0) {
                    $detail = "Decoder exit code: $LASTEXITCODE"
                    return
                }
                $jsonName = if ($Name -eq 'Mp4PauseResume') { 'mp4-pause-decoded.json' } elseif ($recordingHotkeys) { 'mp4-hotkeys-decoded.json' } elseif ($loopback) { 'mp4-loopback-decoded.json' } else { 'mp4-decoded.json' }
                $probed | Set-Content -LiteralPath (Join-Path $OutDir $jsonName) -Encoding UTF8
                $media = $probed | Out-String | ConvertFrom-Json
                $streams = $media.streams
                $video = $streams | Where-Object { $_.codec_type -eq 'video' } | Select-Object -First 1
                $audio = $streams | Where-Object { $_.codec_type -eq 'audio' } | Select-Object -First 1
                $width = ($x2 - $x1 + 1) -band -2
                $height = ($y2 - $y1 + 1) -band -2
                $passed = $video.codec_name -eq 'h264' -and [int]$video.nb_read_frames -gt 3 -and
                    $video.width -eq $width -and $video.height -eq $height
                $signalFrames = 0
                if ($loopback -and $audio) {
                    Push-Location -LiteralPath $OutDir
                    try {
                        $levels = & $env:STOHS_TEST_FFPROBE -v error -f lavfi -i "amovie=$evidenceName-fixture.mp4,astats=metadata=1:reset=1" -show_entries 'frame_tags=lavfi.astats.Overall.RMS_level' -of json
                        if ($LASTEXITCODE -ne 0) { throw 'The independent decoder could not measure loopback audio amplitude' }
                        $levels | Set-Content -LiteralPath 'mp4-loopback-rms.json' -Encoding UTF8
                        $signalFrames = @((($levels | Out-String | ConvertFrom-Json).frames) | Where-Object {
                            $rms = $_.tags.'lavfi.astats.Overall.RMS_level'
                            $rms -match '^-?[0-9]+(?:\.[0-9]+)?$' -and
                                [double]::Parse($rms, [Globalization.CultureInfo]::InvariantCulture) -gt -55
                        }).Count
                    } finally {
                        Pop-Location
                    }
                }
                $audioMatches = if ($loopback) {
                    $audio.codec_name -eq 'aac' -and $audio.sample_rate -eq '48000' -and $audio.channels -eq 2 -and $signalFrames -ge 10
                } else { -not $audio }
                $passed = $passed -and $audioMatches
                $duration = [double]::Parse($media.format.duration, [Globalization.CultureInfo]::InvariantCulture)
                if ($Name -eq 'Mp4PauseResume') { $passed = $passed -and $duration -ge 0.5 -and $duration -lt 3.0 }
                $status = if ($passed) { 'PASS' } else { 'FAIL' }
                $detail = "Codec=$($video.codec_name), DecodedFrames=$($video.nb_read_frames), Size=$($video.width)x$($video.height), Duration=$duration, AudioPresent=$([bool]$audio), SignalFrames=$signalFrames"
            }
        } elseif ($stationary) {
            $errorWindow = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Scrolling capture interrupted' -TimeoutMs 8500
            if (-not $errorWindow) { throw 'Stationary viewport did not report an incomplete scrolling capture' }
            $errorEvidence = Join-Path $OutDir 'scrolling-no-movement.txt'
            Dump-UiaDescendants $errorWindow $errorEvidence
            $reported = [bool](Select-String -LiteralPath $errorEvidence -SimpleMatch 'The selected region did not scroll')
            $untouched = $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber()
            $status = if ($reported -and $untouched -and $fixture.WheelEvents -ge 2) { 'PASS' } else { 'FAIL' }
            $detail = "ReportedNoMovement=$reported, ClipboardUnchanged=$untouched, WheelEvents=$($fixture.WheelEvents)"
            [StohsVerifyNative]::SetForegroundWindow([IntPtr]$errorWindow.Current.NativeWindowHandle) | Out-Null
            [StohsVerifyNative]::SendEscape()
        } else {
            for ($attempt = 0; $attempt -lt 160 -and $sentinel -eq [StohsVerifyNative]::GetClipboardSequenceNumber(); $attempt++) {
                Start-Sleep -Milliseconds 100
            }
            if ($sentinel -ne [StohsVerifyNative]::GetClipboardSequenceNumber()) {
                $image = [System.Windows.Forms.Clipboard]::GetImage()
                if ($image) {
                    try {
                        $expectedHeight = ($y2 - $y1 + 1) + [StohsVerifyViewport]::DocumentHeight - $rect.Height
                        $passed = $image.Width -eq ($x2 - $x1 + 1) -and $image.Height -eq $expectedHeight
                        $matchedRows = 0
                        for ($line = 0; $line -lt $image.Height; $line++) {
                            $documentY = $line + 12
                            $row = [Math]::Floor($documentY / 24)
                            $expected = if ($sticky -and $documentY -lt 30) {
                                [Drawing.Color]::Maroon
                            } elseif ($sticky -and $documentY -ge [StohsVerifyViewport]::DocumentHeight - 30) {
                                [Drawing.Color]::Navy
                            } else {
                                [Drawing.Color]::FromArgb(29 + $row * 61 % 199, 37 + $row * 81 % 177, 51 + $row * 41 % 151)
                            }
                            if ($image.GetPixel(3, $line).ToArgb() -eq $expected.ToArgb()) { $matchedRows++ }
                        }
                        $passed = $passed -and $matchedRows -eq $expectedHeight
                        $status = if ($passed) { 'PASS' } else { 'FAIL' }
                        $detail = "CapturedSize=$($image.Width)x$($image.Height), ExpectedHeight=$expectedHeight, OrderedRows=$matchedRows"
                        $imageName = if ($sticky) { 'scrolling-sticky-edges.png' } else { 'scrolling-fixture.png' }
                        $image.Save((Join-Path $OutDir $imageName), [System.Drawing.Imaging.ImageFormat]::Png)
                    } finally { $image.Dispose() }
                }
            } else {
                $detail = "Scrolling did not write the stitched image to the clipboard (FixtureWheelEvents=$($fixture.WheelEvents))"
                $errorWindow = Find-WindowByPidAndTitle -TargetPid $process.Id -TitleSubstring 'Scrolling capture interrupted' -TimeoutMs 1200
                if ($errorWindow) {
                    Dump-UiaDescendants $errorWindow (Join-Path $OutDir 'scrolling-error.txt')
                    $detail += ' (Windows error captured in scrolling-error.txt)'
                }
            }
        }
    } catch {
        $detail = $_.Exception.Message
    } finally {
        if ($sound) { $sound.Stop(); $sound.Dispose() }
        if ($process -and -not $process.HasExited) {
            $exit = Start-Process -FilePath $viewportExe -ArgumentList '-ExitStohs' -WorkingDirectory $stage -PassThru
            $null = $exit.WaitForExit(3000)
            if (-not $process.WaitForExit(5000)) { $process.Kill() }
        }
        $fixture.CloseFixture()
        Add-Check $name $status $detail
    }
}

function Test-RecordingDeviceSettings($Process, [string]$Exe, [string]$Stage, [string]$Profile) {
    $activate = Start-Process -FilePath $Exe -WorkingDirectory $Stage -ArgumentList '-OpenMainWindow' -PassThru
    $null = $activate.WaitForExit(3500)
    $main = Find-WindowByPidAndTitle -TargetPid $Process.Id -TitleSubstring $mainTitle -TimeoutMs 10000
    if (-not $main) { throw 'Recorder settings main window did not open' }
    $ready = $false
    for ($attempt = 0; $attempt -lt 30 -and -not $ready; $attempt++) {
        $ready = Click-OwnedUiaControl $main 'Task settings'
        if (-not $ready) { Start-Sleep -Milliseconds 100 }
    }
    if (-not $ready) { throw 'Task settings did not open for audio configuration' }
    $name = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, 'Capture')
    $hwnd = [IntPtr]$main.Current.NativeWindowHandle
    $tab = $null
    for ($attempt = 0; $attempt -lt 20 -and -not $tab; $attempt++) {
        $tabs = $main.FindAll([System.Windows.Automation.TreeScope]::Descendants, $name)
        if ($tabs.Count -gt 1) {
            $tab = $tabs | Sort-Object { $_.Current.BoundingRectangle.X } -Descending | Select-Object -First 1
        } else {
            Start-Sleep -Milliseconds 100
        }
    }
    if (-not $tab) { throw 'Capture settings tab did not appear' }
    $rect = $tab.Current.BoundingRectangle
    if (-not [StohsVerifyNative]::ClickOwned($hwnd, [int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))) {
        throw 'Capture settings tab had no accessible click target'
    }
    $config = Join-Path $Profile 'ApplicationConfig.json'
    $before = Get-Content -LiteralPath $config -Raw | ConvertFrom-Json
    $retained = $before.DefaultTaskSettings.CaptureSettings.ScreenRecordSystemAudioDeviceId -eq 'stohs-test-nonexistent-audio-endpoint'
    $opened = $false
    for ($attempt = 0; $attempt -lt 22 -and -not $opened; $attempt++) {
        $opened = Click-OwnedUiaControl $main 'System audio device' ([System.Windows.Automation.ControlType]::ComboBox)
        if (-not $opened) { Start-Sleep -Milliseconds 100 }
    }
    Dump-UiaDescendants $main (Join-Path $OutDir 'recording-audio-settings.txt')
    Start-Sleep -Milliseconds 200
    if (-not $opened -or -not (Click-OwnedUiaControl $main 'Default output device')) {
        Add-Check 'RecordingDefaultDeviceSelection' 'FAIL' "DeviceComboOpened=$opened, LegacyIdRetained=$retained"
        return
    }
    Start-Sleep -Milliseconds 200
    if (-not (Click-OwnedUiaControl $main 'Done')) { throw 'The recording device selection could not be saved' }
    $saved = $false
    for ($attempt = 0; $attempt -lt 25 -and -not $saved; $attempt++) {
        $updated = Get-Content -LiteralPath $config -Raw | ConvertFrom-Json
        $saved = $updated.DefaultTaskSettings.CaptureSettings.ScreenRecordSystemAudioDeviceId -ceq ''
        if (-not $saved) { Start-Sleep -Milliseconds 100 }
    }
    Add-Check 'RecordingDefaultDeviceSelection' $(if ($saved -and $retained) { 'PASS' } else { 'FAIL' }) "LegacyIdRetainedUntilClick=$retained, DefaultPersisted=$saved"
}

function Test-DesktopSoak {
    $path = Join-Path $OutDir 'desktop-soak.csv'
    $config = Join-Path $WorkRoot 'Stohs-Rust/ApplicationConfig.json'
    $original = [IO.File]::ReadAllBytes($config)
    $process = $null
    $clean = $false
    Set-AfterCaptureJobConfig 'CopyImageToClipboard'
    try {
        $instance = Launch-StohsAndWaitReady @('-NoHotkeys')
        $process = $instance.Process
        $clock = [Diagnostics.Stopwatch]::StartNew()
        for ($i = 0; $i -le 30; $i++) {
            if ($i -gt 0) { Start-Sleep -Seconds 60 }
            Write-SoakSample $process 'IdleBefore' ([int]$clock.Elapsed.TotalSeconds) 0 $path
        }
        # Retire the UI Automation client before measuring the still-running application's idle footprint.
        & (Join-Path $PSHOME 'powershell.exe') -STA -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath `
            -Exe $stagedExe -WorkRoot $WorkRoot -OutDir $OutDir -UseExtractedPackage `
            -SoakClientPid $process.Id -SoakElapsedOffset ([int]$clock.Elapsed.TotalSeconds)
        if ($LASTEXITCODE -ne 0) { throw "The desktop soak client exited with code $LASTEXITCODE." }
        $loadSeconds = [int](Get-Content -LiteralPath (Join-Path $WorkRoot 'desktop-soak-load-seconds.txt') -Raw)
        for ($i = 0; $i -le 30; $i++) {
            if ($i -gt 0) { Start-Sleep -Seconds 60 }
            Write-SoakSample $process 'IdleAfterClear' ([int]$clock.Elapsed.TotalSeconds) 200 $path
        }
        $rows = Import-Csv -LiteralPath $path
        $idleBefore = @($rows | Where-Object Phase -eq 'IdleBefore')
        $idleAfter = @($rows | Where-Object Phase -eq 'IdleAfterClear')
        $median = {
            param($samples, $field)
            $numbers = @($samples | ForEach-Object { [double]$_.$field } | Sort-Object)
            $numbers[[int][Math]::Floor($numbers.Count / 2)]
        }
        $initialPrivate = & $median $idleBefore 'PrivateMB'
        $privateGrowth = (& $median $idleAfter 'PrivateMB') - $initialPrivate
        $gdiGrowth = (& $median $idleAfter 'GdiObjects') - (& $median $idleBefore 'GdiObjects')
        $userGrowth = (& $median $idleAfter 'UserObjects') - (& $median $idleBefore 'UserObjects')
        $cycles = @($rows | Where-Object Phase -eq 'CaptureEditCancel').Count
        $within = $cycles -eq 200 -and $loadSeconds -ge 7200 -and
            $privateGrowth -le [Math]::Max(32, $initialPrivate * 0.15) -and $gdiGrowth -le 5 -and $userGrowth -le 5
        $clean = Stop-StohsInstance $process
        Add-Check 'DesktopSoak200Cycles' $(if ($within -and $clean) { 'PASS' } else { 'FAIL' }) "Cycles=$cycles, LoadSeconds=$loadSeconds, PrivateDeltaMiB=$privateGrowth, GdiDelta=$gdiGrowth, UserDelta=$userGrowth, CleanExit=$clean"
    } finally {
        if ($process -and -not $process.HasExited -and -not (Stop-StohsInstance $process)) { $process.Kill() }
        [IO.File]::WriteAllBytes($config, $original)
    }
}

if ($env:GITHUB_ACTIONS -eq 'true') {
    try {
        Test-ProfileRoundTrip
    } catch {
        Add-Check 'ProfileVerification' 'FAIL' $_.Exception.Message
    }
    try {
        Test-LegacySqliteWal
    } catch {
        Add-Check 'LegacySqliteWal' 'FAIL' $_.Exception.Message
    }
    try {
        Test-EditorSource
    } catch {
        Add-Check 'EditorVerification' 'FAIL' $_.Exception.Message
    }
    try {
        Test-EditorSaveAs
    } catch {
        Add-Check 'EditorSaveAs' 'FAIL' $_.Exception.Message
    }
    try {
        Test-EditorCutOutAndClose
    } catch {
        Add-Check 'EditorCutOutAndClose' 'FAIL' $_.Exception.Message
    }
    try {
        Test-EditorInsertImage
    } catch {
        Add-Check 'EditorInsertVerification' 'FAIL' $_.Exception.Message
    }
    try {
        Test-AfterCaptureBeautify
    } catch {
        Add-Check 'AfterCaptureBeautify' 'FAIL' $_.Exception.Message
    }
    try {
        Test-AfterCapturePhotoOriginal
    } catch {
        Add-Check 'AfterCapturePhotoOriginal' 'FAIL' $_.Exception.Message
    }
    try {
        Test-LegacyEffectPreset
    } catch {
        Add-Check 'LegacyEffectPresetCapture' 'FAIL' $_.Exception.Message
    }
    try {
        Test-PhotoEditor
    } catch {
        Add-Check 'PhotoEditorAdjustmentUndo' 'FAIL' $_.Exception.Message
    }
    try {
        Test-PhotoEditorRasterProject
    } catch {
        Add-Check 'PhotoEditorRasterProject' 'FAIL' $_.Exception.Message
    }
    try {
        Test-PhotoEditorRasterProject -Masked
    } catch {
        Add-Check 'PhotoRasterMaskRoundTrip' 'FAIL' $_.Exception.Message
    }
    try {
        Test-PhotoEditorRasterProject -Grouped
    } catch {
        Add-Check 'PhotoRasterGroupRoundTrip' 'FAIL' $_.Exception.Message
    }
    try {
        Test-LocalizedNavigation
    } catch {
        Add-Check 'LocalizedNavigation' 'FAIL' $_.Exception.Message
    }
    try {
        Test-ThemeCompatibility
    } catch {
        Add-Check 'ThemeCompatibility' 'FAIL' $_.Exception.Message
    }
    try {
        Test-MainWindowPlacement
    } catch {
        Add-Check 'MainWindowPlacement' 'FAIL' $_.Exception.Message
    }
    try {
        Test-GlobalHotkeyBinding
    } catch {
        Add-Check 'GlobalHotkeyBinding' 'FAIL' $_.Exception.Message
    }
    try {
        Test-ImageEditorHotkey
    } catch {
        Add-Check 'ImageEditorGlobalHotkey' 'FAIL' $_.Exception.Message
    }
    try {
        Test-AutostartOwnership
    } catch {
        Add-Check 'AutostartOwnership' 'FAIL' $_.Exception.Message
        $_.ScriptStackTrace | Set-Content -LiteralPath (Join-Path $OutDir 'autostart-fixture-error.txt')
    }
    try {
        Test-LoggingPrivacy
    } catch {
        Add-Check 'LoggingPrivacy' 'FAIL' $_.Exception.Message
    }
    try {
        Test-SettingsSaveRetry
    } catch {
        Add-Check 'SettingsSaveRetry' 'FAIL' $_.Exception.Message
    }
    try {
        Test-AfterCaptureOverrideRestart
    } catch {
        Add-Check 'AfterCaptureOverrideRestart' 'FAIL' $_.Exception.Message
    }
    try {
        Test-SelectedWindowCapture
    } catch {
        Add-Check 'SelectedWindowCapture' 'FAIL' $_.Exception.Message
    }
    try {
        Test-ClipboardBusy
    } catch {
        Add-Check 'ClipboardBusyPreservesCapture' 'FAIL' $_.Exception.Message
    }
    try {
        Test-ClipboardPin
    } catch {
        Add-Check 'ClipboardPin' 'FAIL' $_.Exception.Message
    }
    try {
        Test-ScreenColorPicker
    } catch {
        Add-Check 'ScreenColorPicker' 'FAIL' $_.Exception.Message
    }
    try {
        Test-GalleryCombine
    } catch {
        Add-Check 'GalleryCombine' 'FAIL' $_.Exception.Message
    }
    try {
        Test-GalleryCombine -Configured
    } catch {
        Add-Check 'GalleryLegacyCombine' 'FAIL' $_.Exception.Message
    }
    try {
        Test-GalleryCombine -Multiple
    } catch {
        Add-Check 'GalleryMultiCombine' 'FAIL' $_.Exception.Message
    }
    foreach ($viewportTest in @('ScrollingCapture', 'ScrollingStickyEdges', 'ScrollingNoMovement', 'GifRecording', 'GifRecordingHotkeys', 'GifCountdownAbort', 'Mp4Recording', 'Mp4PauseResume', 'Mp4RecordingHotkeys', 'Mp4Abort', 'Mp4LoopbackAudio', 'Mp4MissingAudioDevice')) {
        try {
            Test-CaptureViewport $viewportTest
        } catch {
            Add-Check $viewportTest 'FAIL' $_.Exception.Message
        }
    }
    try {
        Test-TrayExplorerRecovery
    } catch {
        Add-Check 'TrayExplorerRecovery' 'FAIL' $_.Exception.Message
        $_.ScriptStackTrace | Set-Content -LiteralPath (Join-Path $OutDir 'tray-explorer-error.txt')
    }
    if ($RunSoak) {
        try {
            Test-DesktopSoak
        } catch {
            Add-Check 'DesktopSoak200Cycles' 'FAIL' $_.Exception.Message
        }
    }
}

$benchRow = [pscustomobject]@{
    BinaryBytes          = $exeBytes
    BinaryMiB            = $exeMiB
    StartupColdLogMs     = $startupColdLogMs
    StartupColdHwndMs    = $startupColdHwndMs
    StartupColdUiaMs     = $startupColdUiaMs
    StartupWarmHwndMs    = $startupWarmHwndMs
    StartupWarmUiaMs     = $startupWarmUiaMs
    IdleWorkingSetMB     = if ($idleMetrics) { $idleMetrics.WorkingSetMB } else { -1 }
    IdlePrivateMB        = if ($idleMetrics) { $idleMetrics.PrivateMB } else { -1 }
    IdleHandles          = if ($idleMetrics) { $idleMetrics.Handles } else { -1 }
    IdleGdiObjects       = if ($idleMetrics) { $idleMetrics.GdiObjects } else { -1 }
    IdleUserObjects      = if ($idleMetrics) { $idleMetrics.UserObjects } else { -1 }
    IdleCpuPercent       = $idleCpuPct
    OverlayColdMs        = $overlayColdMs
    OverlayCancelWarmMs  = $overlayCancelMs
    OverlayWarm2Ms       = $overlayWarm2Ms
    OverlayWarm3Ms       = $overlayWarm3Ms
    Cycle3WorkingSetMB   = if ($cycle3Metrics) { $cycle3Metrics.WorkingSetMB } else { -1 }
    Cycle3PrivateMB      = if ($cycle3Metrics) { $cycle3Metrics.PrivateMB } else { -1 }
    Cycle3Handles        = if ($cycle3Metrics) { $cycle3Metrics.Handles } else { -1 }
    Cycle3GdiObjects     = if ($cycle3Metrics) { $cycle3Metrics.GdiObjects } else { -1 }
    Cycle3UserObjects    = if ($cycle3Metrics) { $cycle3Metrics.UserObjects } else { -1 }
    CopyColdMs           = $copy1Ms
    CopyWarm2Ms          = $copy2Ms
    CopyWarm3Ms          = $copy3Ms
    Capture1Size         = $capture1Size
    Capture2Size         = $capture2Size
    Capture3Size         = $capture3Size
}

$csvPath = Join-Path $OutDir 'benchmarks.csv'
$benchRow | Export-Csv -Path $csvPath -NoTypeInformation -Encoding utf8

$summaryObj = [pscustomobject]@{
    Benchmarks = $benchRow
    Checks     = $checks
}
$jsonPath = Join-Path $OutDir 'summary.json'
$summaryObj | ConvertTo-Json -Depth 6 | Out-File -FilePath $jsonPath -Encoding utf8

$unresolved = @($checks | Where-Object Status -ne 'PASS')
$failed = @($unresolved | Where-Object {
    $_.Status -eq 'FAIL' -or ($FailOnUiaMissing -and -not ($AllowMissingPlaybackDevice -and
        $_.Name -eq 'Mp4LoopbackAudio' -and $_.Status -eq 'BLOCKED'))
})
Write-Host ("`nSummary: {0} total checks, {1} unresolved" -f $checks.Count, $unresolved.Count)
if ($failed.Count -gt 0) {
    exit 1
}
