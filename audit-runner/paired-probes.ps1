param([Parameter(Mandatory=$true)][string]$StageRoot,[Parameter(Mandatory=$true)][string]$EvidenceRoot)
$ErrorActionPreference = 'Stop'
$OutDir = New-Item -ItemType Directory -Force (Join-Path $EvidenceRoot 'matched-capture')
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

    public static void SendRegionHotkey() {
        keybd_event(0x11, 0, 0, UIntPtr.Zero);
        keybd_event(0x2C, 0, 1, UIntPtr.Zero);
        keybd_event(0x2C, 0, 3, UIntPtr.Zero);
        keybd_event(0x11, 0, 2, UIntPtr.Zero);
    }

    public static void SendEscape() {
        keybd_event(VK_ESCAPE, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(30);
        keybd_event(VK_ESCAPE, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    }
}
'@

[StohsVerifyNative]::SetProcessDPIAware() | Out-Null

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
                if ($hwnd -ne [IntPtr]::Zero -and [StohsVerifyNative]::IsWindowVisible($hwnd) -and $name -like "*$TitleSubstring*") {
                    return $w
                }
            }
        } catch {}
        Start-Sleep -Milliseconds 25
    }
    return $null
}

function Set-SentinelClipboard {
    $bmp = New-Object System.Drawing.Bitmap 64, 48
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

function Invoke-RegionCaptureCycle([int]$MainPid, [string]$Label, [bool]$CaptureOverlayPng, [bool]$CancelWithEsc) {
    $seqBefore = [StohsVerifyNative]::GetClipboardSequenceNumber()
    $swOv = [Diagnostics.Stopwatch]::StartNew()
    $ipcProc = Start-Process -FilePath $stagedExe -ArgumentList '-RectangleRegion' -WorkingDirectory $WorkRoot -PassThru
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
        [StohsVerifyNative]::DragRegion($x1, $y1, $x2, $y2)

        $closed = $false
        for ($i = 0; $i -lt 80; $i++) {
            if (-not [StohsVerifyNative]::IsWindowVisible($ovHwnd)) {
                $closed = $true
                break
            }
            Start-Sleep -Milliseconds 50
        }
        # Allow after-capture copy/save pipeline brief settle after overlay close
        Start-Sleep -Milliseconds 250
        $seqChanged = ([StohsVerifyNative]::GetClipboardSequenceNumber() -ne $seqBefore)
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
            Closed = $closed
            ClipboardChanged = $seqChanged
            ImgSize = $imgSizeStr
        }
    }
}


function Write-Config($path, $properties) {
    [IO.File]::WriteAllText($path, ($properties | ConvertTo-Json -Depth 100), [Text.UTF8Encoding]::new($false))
}
function Wait-Ready($process) {
    for ($i = 0; $i -lt 300; $i++) {
        $process.Refresh()
        if ($process.HasExited) { throw "Exited during startup with code $($process.ExitCode)" }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
            $el = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
            if ($el) { return }
        }
        Start-Sleep -Milliseconds 50
    }
    throw 'UI Automation did not become available'
}
function Stop-Primary($process) {
    $process.Refresh()
    if ($process.HasExited) { return $true }
    $null = $process.CloseMainWindow()
    if ($process.WaitForExit(7000)) { return $true }
    Stop-Process -Id $process.Id -Force
    $null = $process.WaitForExit(5000)
    return $false
}
$measure = New-Object System.Collections.ArrayList
$checks = New-Object System.Collections.ArrayList
$csharpConfig = $null
foreach ($variant in 'csharp','rust') {
    $WorkRoot = Join-Path $StageRoot $variant
    $stagedExe = Join-Path $WorkRoot 'Stohs.exe'
    $profile = New-Item -ItemType Directory -Force (Join-Path $WorkRoot 'Stohs')
    $configPath = Join-Path $profile 'ApplicationConfig.json'
    $cfg = @{
        ApplicationVersion = '22.2.0.0'; Language = 'English'
        ShowStartScreen = $false; ShowTray = $false; DisableHotkeys = $false
        DisableHotkeysOnFullscreen = $false; AutoCheckUpdate = $false; TaskbarProgressEnabled = $false
        SilentRun = $false; HistorySaveTasks = $true; SaveImageSubFolderPattern = 'paired'
        DefaultTaskSettings = @{ AfterCaptureJob = 'CopyImageToClipboard, SaveImageToFile' }
    }
    if ($variant -eq 'rust' -and $csharpConfig) {
        Copy-Item -LiteralPath $csharpConfig -Destination $configPath -Force
        $legacy = Get-Content $configPath -Raw | ConvertFrom-Json
        $legacy.PSObject.Properties.Remove('ThemeOptions')
        $legacy.PSObject.Properties.Remove('DefaultTaskSettings')
        $legacy | Add-Member -NotePropertyName DefaultTaskSettings -NotePropertyValue $cfg.DefaultTaskSettings
        Write-Config $configPath $legacy
        Copy-Item -LiteralPath $configPath -Destination (Join-Path $EvidenceRoot 'migration-rust-input.json')
    } else { Write-Config $configPath $cfg }
    $proc = $null
    try {
        $start = [Diagnostics.Stopwatch]::StartNew()
        $proc = Start-Process -FilePath $stagedExe -ArgumentList '-portable' -WorkingDirectory $WorkRoot -PassThru
        Wait-Ready $proc
        $null = $checks.Add([pscustomobject]@{Variant=$variant; Case='startup'; Ms=$start.ElapsedMilliseconds; Hwnd=$proc.MainWindowHandle.ToInt64()})
        $hotkeyResult = $null
        foreach ($n in 1..7) {
            try {
                Set-SentinelClipboard
                $result = Invoke-RegionCaptureCycle $proc.Id "$variant cycle $n" $false ($n -eq 2)
                $proc.Refresh()
                $null = $measure.Add([pscustomobject]@{
                    Variant=$variant; Cycle=$n; Cancel=($n -eq 2); OverlayMs=$result.OverlayMs
                    Closed=$result.Closed; ClipboardChanged=$result.ClipboardChanged; ImageSize=$result.ImgSize
                    WorkingSetBytes=$proc.WorkingSet64; PrivateBytes=$proc.PrivateMemorySize64; Handles=$proc.HandleCount
                })
            } catch {
                $null = $checks.Add([pscustomobject]@{Variant=$variant; Case="capture cycle $n"; Error=$_.Exception.Message})
                [StohsVerifyNative]::SendEscape()
                break
            }
        }
        [StohsVerifyNative]::SendRegionHotkey()
        $hotkeyWindow = Find-WindowByPidAndTitle $proc.Id 'Region capture' 3500
        $hotkeyResult = ($null -ne $hotkeyWindow)
        if ($hotkeyResult) {
            [StohsVerifyNative]::SendEscape()
            Start-Sleep -Milliseconds 500
        }
        $null = $checks.Add([pscustomobject]@{Variant=$variant; Case='Ctrl+Print Screen from VM'; OverlayOpened=$hotkeyResult})
    } catch {
        $null = $checks.Add([pscustomobject]@{Variant=$variant; Case='launch or capture'; Error=$_.Exception.Message})
    } finally {
        if ($proc) {
            $graceful = Stop-Primary $proc
            $null = $checks.Add([pscustomobject]@{Variant=$variant; Case='close'; Graceful=$graceful})
        }
    }
    if (Test-Path $configPath) {
        $path = Join-Path $EvidenceRoot "migration-$variant-output.json"
        Copy-Item -LiteralPath $configPath -Destination $path
        if ($variant -eq 'csharp') { $csharpConfig = $path }
        $actual = Get-Content $path -Raw | ConvertFrom-Json
        $null = $checks.Add([pscustomobject]@{
            Variant=$variant;Case='config field roundtrip'
            TaskbarProgressEnabledPresent=($null -ne $actual.PSObject.Properties['TaskbarProgressEnabled'])
            TaskbarProgressEnabled=$actual.TaskbarProgressEnabled
        })
    }
}
$measure | Export-Csv (Join-Path $EvidenceRoot 'matched-capture.csv') -NoTypeInformation -Encoding UTF8
$checks | ConvertTo-Json -Depth 8 | Set-Content (Join-Path $EvidenceRoot 'matched-capture-checks.json') -Encoding UTF8
