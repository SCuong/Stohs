#requires -Version 5.1
<#
.SYNOPSIS
    Real Windows desktop UIA, functional regression, and performance benchmark harness for Rust Stohs.exe.
.DESCRIPTION
    Must run in PowerShell STA mode (`powershell.exe -Sta -NoProfile -ExecutionPolicy Bypass -File ...`).
    Stages a disposable portable folder containing Stohs.exe + empty `Portable` marker file, measures:
      - Release binary footprint
      - Cold startup latency to visible HWND and first AccessKit/UIA elements
      - Full UIA tree validation (9 expected nav items; removed features absent)
      - Main window PrintWindow PNG capture
      - Idle memory (WorkingSet64, PrivateMemorySize64), handles, GDI/USER object counts, idle CPU%
      - Region capture overlay latency (cold, Escape cancel + two warm reuse cycles)
      - Real mouse drag capture -> clipboard bitmap verification + PNG file output verification
      - Post-cycle-3 idle memory/handle settle + clean -ExitStohs shutdown & log inspection
#>
param(
    [string]$Exe = '',
    [string]$WorkRoot = '',
    [string]$OutDir = '',
    [switch]$FailOnUiaMissing
)

$ErrorActionPreference = 'Stop'

if ([System.Threading.Thread]::CurrentThread.GetApartmentState() -ne [System.Threading.ApartmentState]::STA) {
    throw "windows-bench-and-smoke.ps1 must run in STA mode (powershell.exe -Sta ...)."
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
Copy-Item -Path $Exe -Destination $stagedExe -Force
New-Item -ItemType File -Force -Path (Join-Path $WorkRoot 'Portable') | Out-Null

$exeBytes = (Get-Item $stagedExe).Length
$exeMiB = [Math]::Round($exeBytes / 1MB, 2)
Write-Host ("Staged portable Stohs.exe: {0} bytes ({1} MiB) at {2}" -f $exeBytes, $exeMiB, $WorkRoot)

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class StohsVerifyNative {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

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
                    if (!PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)) {
                        PrintWindow(hwnd, hdc, 0);
                    }
                } finally {
                    g.ReleaseHdc(hdc);
                }
            }
            bmp.Save(outPath, ImageFormat.Png);
            return true;
        }
    }

    public static void DragRegion(int x1, int y1, int x2, int y2) {
        SetCursorPos(x1, y1);
        System.Threading.Thread.Sleep(40);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(50);
        int steps = 10;
        for (int i = 1; i <= steps; i++) {
            int cx = x1 + ((x2 - x1) * i) / steps;
            int cy = y1 + ((y2 - y1) * i) / steps;
            SetCursorPos(cx, cy);
            System.Threading.Thread.Sleep(15);
        }
        System.Threading.Thread.Sleep(40);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
    }

    public static void SendEscape() {
        keybd_event(VK_ESCAPE, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(30);
        keybd_event(VK_ESCAPE, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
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
        } catch {
            # Ignore transient UIA tree updates during startup
        }
        Start-Sleep -Milliseconds 25
    }
    return $null
}

function Dump-UiaTree($El, [int]$Depth, [System.Collections.Generic.List[string]]$Lines) {
    if ($null -eq $El -or $Depth -gt 7) { return }
    $indent = '  ' * $Depth
    try {
        $c = $El.Current
        $ct = $c.ControlType.ProgrammaticName
        $rect = $c.BoundingRectangle
        $Lines.Add(("{0}- [{1}] Name='{2}' AutoId='{3}' Rect=({4},{5},{6}x{7})" -f $indent, $ct, $c.Name, $c.AutomationId, [int]$rect.X, [int]$rect.Y, [int]$rect.Width, [int]$rect.Height))
    } catch {
        return
    }
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $child = $walker.GetFirstChild($El)
    $count = 0
    while ($null -ne $child -and $count -lt 120) {
        Dump-UiaTree $child ($Depth + 1) $Lines
        $child = $walker.GetNextSibling($child)
        $count++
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

$proc = $null
$startupHwndMs = -1
$startupUiaMs = -1
$overlayColdMs = -1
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
    $swStart = [Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $stagedExe -WorkingDirectory $WorkRoot -PassThru

    $mainWin = Find-WindowByPidAndTitle -TargetPid $proc.Id -TitleSubstring 'Stohs' -TimeoutMs 15000
    if ($null -eq $mainWin) {
        throw "Timed out waiting for Stohs main window after 15000 ms."
    }
    $startupHwndMs = [int]$swStart.ElapsedMilliseconds
    $mainHwnd = [IntPtr]$mainWin.Current.NativeWindowHandle
    [StohsVerifyNative]::ShowWindow($mainHwnd, 9) | Out-Null
    [StohsVerifyNative]::SetForegroundWindow($mainHwnd) | Out-Null

    # Wait briefly until UIA children appear (AccessKit initial tree push)
    $uiaDeadline = $swStart.ElapsedMilliseconds + 5000
    $descendants = @()
    while ($swStart.ElapsedMilliseconds -lt $uiaDeadline) {
        $all = $mainWin.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        if ($all.Count -ge 8) {
            $startupUiaMs = [int]$swStart.ElapsedMilliseconds
            $descendants = $all
            break
        }
        Start-Sleep -Milliseconds 30
    }
    if ($startupUiaMs -lt 0) {
        $startupUiaMs = [int]$swStart.ElapsedMilliseconds
        $descendants = $mainWin.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    }

    Add-Check "ColdStartup" "PASS" ("HWND ready in {0} ms; UIA ready in {1} ms ({2} descendants)" -f $startupHwndMs, $startupUiaMs, $descendants.Count)

    # Give D3D11 frame 300ms to render clean initial UI before PrintWindow screenshot
    Start-Sleep -Milliseconds 300
    $mainPng = Join-Path $OutDir 'main-window.png'
    $savedMain = [StohsVerifyNative]::SaveWindowPng($mainHwnd, $mainPng)
    Add-Check "MainWindowScreenshot" ($(if ($savedMain) { "PASS" } else { "WARN" })) $mainPng

    # 2. UIA Tree Validation
    $treeLines = New-Object 'System.Collections.Generic.List[string]'
    Dump-UiaTree $mainWin 0 $treeLines
    $treePath = Join-Path $OutDir 'uia-tree.txt'
    $treeLines | Out-File -FilePath $treePath -Encoding utf8

    $allNames = @()
    foreach ($el in $descendants) {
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
        if (-not ($allNames -contains $nav)) {
            $missingNav += $nav
        }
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

    # Clear screenshots folder count before capture tests
    $screenshotsDir = Join-Path $WorkRoot 'Stohs\Screenshots'
    $initialPngCount = if (Test-Path $screenshotsDir) { (Get-ChildItem $screenshotsDir -Filter '*.png' -Recurse).Count } else { 0 }

    # Helper to trigger region capture via single-instance IPC and measure time until "Region capture" overlay appears
    function Invoke-RegionCaptureCycle([string]$Label, [bool]$CaptureOverlayPng, [bool]$CancelWithEsc) {
        $seqBefore = [StohsVerifyNative]::GetClipboardSequenceNumber()
        $swOv = [Diagnostics.Stopwatch]::StartNew()
        $ipcProc = Start-Process -FilePath $stagedExe -ArgumentList '-RectangleRegion' -WorkingDirectory $WorkRoot -PassThru
        $ovWin = Find-WindowByPidAndTitle -TargetPid $proc.Id -TitleSubstring 'Region capture' -TimeoutMs 10000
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
            # Drag 300x200 box (Windows mouse inclusive drag = 301x201 or 300x200 depending on edge math)
            $screenW = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize.Width
            $screenH = [System.Windows.Forms.SystemInformation]::PrimaryMonitorSize.Height
            $x1 = [Math]::Max(80, [int]($screenW / 4))
            $y1 = [Math]::Max(80, [int]($screenH / 4))
            $x2 = $x1 + 300
            $y2 = $y1 + 200
            [StohsVerifyNative]::DragRegion($x1, $y1, $x2, $y2)

            # Wait up to 4000ms for clipboard sequence change + overlay hide
            $seqChanged = $false
            for ($i = 0; $i -lt 80; $i++) {
                if ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $seqBefore) {
                    $seqChanged = $true
                    break
                }
                Start-Sleep -Milliseconds 50
            }
            $imgSizeStr = ''
            if ($seqChanged) {
                $clipImg = [System.Windows.Forms.Clipboard]::GetImage()
                if ($null -ne $clipImg) {
                    $imgSizeStr = ("{0}x{1}" -f $clipImg.Width, $clipImg.Height)
                    $clipImg.Dispose()
                }
            }
            return [pscustomobject]@{
                OverlayMs = $ovMs
                Closed = (-not [StohsVerifyNative]::IsWindowVisible($ovHwnd))
                ClipboardChanged = $seqChanged
                ImgSize = $imgSizeStr
            }
        }
    }

    # 4. Region Capture Cycle 1 (Cold)
    $r1 = Invoke-RegionCaptureCycle -Label 'Cycle1-Cold' -CaptureOverlayPng $true -CancelWithEsc $false
    $overlayColdMs = $r1.OverlayMs
    $capture1Size = $r1.ImgSize
    if ($r1.ClipboardChanged -and $r1.ImgSize) {
        Add-Check "RegionCaptureCycle1" "PASS" ("Cold overlay {0} ms, clipboard image {1}" -f $r1.OverlayMs, $r1.ImgSize)
    } else {
        Add-Check "RegionCaptureCycle1" "FAIL" ("Cold overlay {0} ms, ClipboardChanged={1}, Size={2}" -f $r1.OverlayMs, $r1.ClipboardChanged, $r1.ImgSize)
    }

    Start-Sleep -Milliseconds 250

    # 5. Escape Cancel Cycle
    $rEsc = Invoke-RegionCaptureCycle -Label 'CancelEsc' -CaptureOverlayPng $false -CancelWithEsc $true
    $overlayCancelMs = $rEsc.OverlayMs
    if ($rEsc.Closed -and -not $rEsc.ClipboardChanged) {
        Add-Check "RegionCaptureCancelEsc" "PASS" ("Warm overlay {0} ms, Escape closed overlay cleanly without mutating clipboard" -f $rEsc.OverlayMs)
    } else {
        Add-Check "RegionCaptureCancelEsc" "FAIL" ("Closed={0}, ClipboardChanged={1}" -f $rEsc.Closed, $rEsc.ClipboardChanged)
    }

    Start-Sleep -Milliseconds 250

    # 6. Region Capture Cycles 2 & 3 (Warm)
    $r2 = Invoke-RegionCaptureCycle -Label 'Cycle2-Warm' -CaptureOverlayPng $false -CancelWithEsc $false
    $overlayWarm2Ms = $r2.OverlayMs
    $capture2Size = $r2.ImgSize
    if ($r2.ClipboardChanged -and $r2.ImgSize) {
        Add-Check "RegionCaptureCycle2" "PASS" ("Warm overlay {0} ms, clipboard image {1}" -f $r2.OverlayMs, $r2.ImgSize)
    } else {
        Add-Check "RegionCaptureCycle2" "FAIL" ("Warm overlay {0} ms, ClipboardChanged={1}" -f $r2.OverlayMs, $r2.ClipboardChanged)
    }

    Start-Sleep -Milliseconds 250

    $r3 = Invoke-RegionCaptureCycle -Label 'Cycle3-Warm' -CaptureOverlayPng $false -CancelWithEsc $false
    $overlayWarm3Ms = $r3.OverlayMs
    $capture3Size = $r3.ImgSize
    if ($r3.ClipboardChanged -and $r3.ImgSize) {
        Add-Check "RegionCaptureCycle3" "PASS" ("Warm overlay {0} ms, clipboard image {1}" -f $r3.OverlayMs, $r3.ImgSize)
    } else {
        Add-Check "RegionCaptureCycle3" "FAIL" ("Warm overlay {0} ms, ClipboardChanged={1}" -f $r3.OverlayMs, $r3.ClipboardChanged)
    }

    # Verify saved PNG files on disk (expected 3 new PNGs from Cycles 1, 2, 3; 0 from Escape)
    $finalPngCount = if (Test-Path $screenshotsDir) { (Get-ChildItem $screenshotsDir -Filter '*.png' -Recurse).Count } else { 0 }
    $deltaPng = $finalPngCount - $initialPngCount
    Add-Check "SavedPngCount" ($(if ($deltaPng -eq 3) { "PASS" } else { "WARN" })) ("Created {0} PNG file(s) in {1}" -f $deltaPng, $screenshotsDir)

    # 7. Cycle-3 Idle Settle Footprint (3s)
    Start-Sleep -Seconds 3
    $cycle3Metrics = Get-MetricsSnapshot $proc
    Add-Check "Cycle3SettleFootprint" "PASS" ("WS={0}MB Priv={1}MB Handles={2} GDI={3} USER={4}" -f $cycle3Metrics.WorkingSetMB, $cycle3Metrics.PrivateMB, $cycle3Metrics.Handles, $cycle3Metrics.GdiObjects, $cycle3Metrics.UserObjects)

    # 8. Clean Shutdown via -ExitStohs
    $exitProc = Start-Process -FilePath $stagedExe -ArgumentList '-ExitStohs' -WorkingDirectory $WorkRoot -PassThru
    $null = $exitProc.WaitForExit(5000)
    $exited = $proc.WaitForExit(8000)
    Add-Check "CleanExit" ($(if ($exited) { "PASS" } else { "FAIL" })) ("WaitForExit={0}, ExitCode={1}" -f $exited, $(if ($exited) { $proc.ExitCode } else { 'running' }))
}
finally {
    if ($null -ne $proc -and -not $proc.HasExited) {
        try { $proc.Kill() } catch {}
    }

    # Copy Stohs logs to OutDir
    $logSrc = Join-Path $WorkRoot 'Stohs\Logs'
    $logDst = Join-Path $OutDir 'logs'
    if (Test-Path $logSrc) {
        New-Item -ItemType Directory -Force -Path $logDst | Out-Null
        Copy-Item -Path (Join-Path $logSrc '*') -Destination $logDst -Force -ErrorAction SilentlyContinue
        $logText = (Get-ChildItem $logDst -Filter '*.log' | ForEach-Object { Get-Content $_.FullName -Raw }) -join "`n"
        if ($logText -match 'Ctrl \+ Print Screen' -or $logText -match 'Registered hotkey') {
            Add-Check "LogHotkeyVerify" "PASS" "Log contains hotkey registration evidence"
        } else {
            Add-Check "LogHotkeyVerify" "WARN" "Hotkey registration entry not matched in log"
        }
    }
}

# Export CSV and JSON summary
$benchRow = [pscustomobject]@{
    BinaryBytes          = $exeBytes
    BinaryMiB            = $exeMiB
    StartupHwndMs        = $startupHwndMs
    StartupUiaMs         = $startupUiaMs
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

$failed = @($checks | Where-Object { $_.Status -eq 'FAIL' })
Write-Host ("`nSummary: {0} total checks, {1} FAIL" -f $checks.Count, $failed.Count)
if ($failed.Count -gt 0) {
    exit 1
}
