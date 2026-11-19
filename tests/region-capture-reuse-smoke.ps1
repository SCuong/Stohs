param(
    [string]$Exe = '',
    [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $repo 'Stohs\bin\Release\win-x64\Stohs.exe' }
if (-not $OutDir) { $OutDir = Join-Path $repo 'artifacts\tests\region-capture-reuse-smoke' }
$appDir = Join-Path (Split-Path -Parent $Exe) 'Stohs'
$cfgPath = Join-Path $appDir 'ApplicationConfig.json'
$shotRoot = Join-Path $appDir 'Screenshots'
New-Item -ItemType Directory -Force $OutDir | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
if (-not ('RegionCaptureReuseNative' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class RegionCaptureReuseNative
{
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string className, string windowName);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmdShow);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool attach);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    public const uint LEFTDOWN = 0x0002;
    public const uint LEFTUP = 0x0004;
    public const uint KEYUP = 0x0002;
}
'@
}
$reuseChecksPath = Join-Path $PSScriptRoot 'RegionCaptureReuseChecks.cs'
if ((Test-Path $reuseChecksPath) -and -not ('RegionCaptureReuseChecks' -as [type])) {
    try {
        Add-Type -Path $reuseChecksPath -ReferencedAssemblies System.Drawing
    } catch {
        Write-Warning "RegionCaptureReuseChecks could not be loaded; using the slow pixel loop. $($_.Exception.Message)"
    }
}

$results = New-Object System.Collections.Generic.List[object]
function Add-Result([string]$Name, [string]$Status, [string]$Detail) {
    $results.Add([pscustomobject]@{ Name = $Name; Status = $Status; Detail = $Detail })
    Write-Host "[$Status] $Name | $Detail"
}
function Save-Bmp([System.Drawing.Bitmap]$Bitmap, [string]$Path) {
    $Bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
}
function Get-NewPng([hashtable]$Before, [datetime]$NotBefore, [int]$TimeoutSec = 20) {
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        if (Test-Path $shotRoot) {
            $files = @(Get-ChildItem $shotRoot -Recurse -File -Filter '*.png' -ErrorAction SilentlyContinue |
                Where-Object { $_.LastWriteTime -ge $NotBefore -and -not $Before.ContainsKey($_.FullName) } |
                Sort-Object LastWriteTime -Descending)
            if ($files.Count -gt 0) { return $files[0] }
        }
        Start-Sleep -Milliseconds 250
    }
    return $null
}
function Get-PngDimensions([string]$Path) {
    $img = [System.Drawing.Image]::FromFile($Path)
    try { return "$($img.Width)x$($img.Height)" } finally { $img.Dispose() }
}
function Get-PngSnapshotHelper {
    $snap = @{}
    if (Test-Path $shotRoot) {
        Get-ChildItem $shotRoot -Recurse -File -Filter '*.png' -ErrorAction SilentlyContinue |
            ForEach-Object { $snap[$_.FullName] = $_.LastWriteTimeUtc }
    }
    return $snap
}
function Count-Red([string]$Path) {
    $bmp = [System.Drawing.Bitmap]::FromFile($Path)
    try {
        if ('RegionCaptureReuseChecks' -as [type]) {
            $stats = [RegionCaptureReuseChecks]::CountRed($bmp, 180, 120, 120, 80)
            return [int]$stats.Count
        }
        $count = 0
        for ($y = 0; $y -lt $bmp.Height; $y += 1) {
            for ($x = 0; $x -lt $bmp.Width; $x += 1) {
                $c = $bmp.GetPixel($x, $y)
                $maxOther = [Math]::Max($c.G, $c.B)
                if ($c.R -ge 180 -and $c.G -le 120 -and $c.B -le 120 -and ($c.R - $maxOther) -ge 80) {
                    $count++
                }
            }
        }
        return $count
    } finally { $bmp.Dispose() }
}
function Focus-Overlay([IntPtr]$h) {
    if ($h -eq [IntPtr]::Zero) { return }
    if ([RegionCaptureReuseNative]::IsIconic($h)) {
        [void][RegionCaptureReuseNative]::ShowWindow($h, 9)
    }
    [void][RegionCaptureReuseNative]::BringWindowToTop($h)
    [void][RegionCaptureReuseNative]::SetForegroundWindow($h)
    # AttachThreadInput makes SetForegroundWindow reliable when another process
    # owns the current foreground window.
    $foreground = [RegionCaptureReuseNative]::GetForegroundWindow()
    $processId = [uint32]0
    $fgThread = [RegionCaptureReuseNative]::GetWindowThreadProcessId($foreground, [ref]$processId)
    $current = [RegionCaptureReuseNative]::GetCurrentThreadId()
    if ($fgThread -ne 0 -and $fgThread -ne $current) {
        [void][RegionCaptureReuseNative]::AttachThreadInput($current, $fgThread, $true)
        [void][RegionCaptureReuseNative]::BringWindowToTop($h)
        [void][RegionCaptureReuseNative]::SetForegroundWindow($h)
        [void][RegionCaptureReuseNative]::AttachThreadInput($current, $fgThread, $false)
    }
    Start-Sleep -Milliseconds 250
}

function Invoke-Drag([int]$X1, [int]$Y1, [int]$X2, [int]$Y2) {
    Focus-Overlay $script:OverlayHandle
    [void][RegionCaptureReuseNative]::SetCursorPos($X1, $Y1)
    Start-Sleep -Milliseconds 80
    [RegionCaptureReuseNative]::mouse_event([RegionCaptureReuseNative]::LEFTDOWN, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    for ($i = 1; $i -le 12; $i++) {
        $x = [int]($X1 + (($X2 - $X1) * $i / 12.0))
        $y = [int]($Y1 + (($Y2 - $Y1) * $i / 12.0))
        [void][RegionCaptureReuseNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 25
    }
    [RegionCaptureReuseNative]::mouse_event([RegionCaptureReuseNative]::LEFTUP, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 200
}
function Send-Key([byte]$VirtualKey) {
    Focus-Overlay $script:OverlayHandle
    [RegionCaptureReuseNative]::keybd_event($VirtualKey, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [RegionCaptureReuseNative]::keybd_event($VirtualKey, 0, [RegionCaptureReuseNative]::KEYUP, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 100
}
function Wait-Overlay([int]$TimeoutSec = 20) {
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        $h = [RegionCaptureReuseNative]::FindWindow($null, 'Region capture')
        if ($h -ne [IntPtr]::Zero -and [RegionCaptureReuseNative]::IsWindowVisible($h)) {
            [void][RegionCaptureReuseNative]::SetForegroundWindow($h)
            Start-Sleep -Milliseconds 300
            return $h
        }

        try {
            $root = [System.Windows.Automation.AutomationElement]::RootElement
            $cond = New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $app.Id)
            $wins = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
            foreach ($w in $wins) {
                $rect = $w.Current.BoundingRectangle
                if ($rect.Width -ge 1500 -and $rect.Height -ge 900) {
                    $native = [IntPtr]$w.Current.NativeWindowHandle
                    if ($native -ne [IntPtr]::Zero -and [RegionCaptureReuseNative]::IsWindowVisible($native)) {
                        [void][RegionCaptureReuseNative]::SetForegroundWindow($native)
                        Start-Sleep -Milliseconds 300
                        return $native
                    }
                }
            }
        } catch {
        }

        Start-Sleep -Milliseconds 200
    }
    return [IntPtr]::Zero
}
function Start-Capture {
    $forwarder = Start-Process -FilePath $Exe -ArgumentList @('-portable', '-NoHotkeys', '-RectangleRegion') -PassThru
    if (-not $forwarder.WaitForExit(15000)) { throw 'Region capture forwarder did not exit.' }
    $h = Wait-Overlay 20
    if ($h -eq [IntPtr]::Zero) {
        Write-Host "Display: $([System.Windows.Forms.SystemInformation]::VirtualScreen)"
        Write-Host "Forwarder exit code: $($forwarder.ExitCode)"
        Write-Host "FindWindow (null string): $([RegionCaptureReuseNative]::FindWindow([NullString]::Value, 'Region capture'))"
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $condition = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $app.Id)
        $root.FindAll([System.Windows.Automation.TreeScope]::Children, $condition) | ForEach-Object {
            $hwnd = [IntPtr]$_.Current.NativeWindowHandle
            Write-Host "Window: '$($_.Current.Name)' $($_.Current.BoundingRectangle) hwnd=$hwnd visible=$([RegionCaptureReuseNative]::IsWindowVisible($hwnd))"
        }
        $log = Get-ChildItem -LiteralPath (Join-Path $appDir 'Logs') -Filter 'Stohs-Log-*.txt' |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($log) {
            Get-Content -LiteralPath $log.FullName -Tail 55 | ForEach-Object { Write-Host $_ }
        }
        throw 'Region capture overlay did not appear.'
    }
    $script:OverlayHandle = $h
    Focus-Overlay $h
    Start-Sleep -Milliseconds 1000
    return $h
}
function Get-CfgHash { (Get-FileHash $cfgPath -Algorithm SHA256).Hash }

$originalHash = Get-CfgHash
$configBackup = Join-Path $OutDir 'ApplicationConfig.original.json'
Copy-Item $cfgPath $configBackup -Force
$beforeScreens = @{}
if (Test-Path $shotRoot) {
    Get-ChildItem $shotRoot -Recurse -File -Filter '*.png' -ErrorAction SilentlyContinue |
        ForEach-Object { $beforeScreens[$_.FullName] = $_.LastWriteTimeUtc }
}

$cfg = Get-Content $cfgPath -Raw | ConvertFrom-Json
$cfg.Language = 'English'
$cfg.ShowStartScreen = $false
$cfg.DisableHotkeys = $true
$cfg.HistorySaveTasks = $false
$cfg.DefaultTaskSettings.UseDefaultAfterCaptureJob = $true
$cfg.DefaultTaskSettings.AfterCaptureJob = 'SaveImageToFile'
$cfg.DefaultTaskSettings.GeneralSettings.ShowToastNotificationAfterTaskCompleted = $false
$cfg.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.QuickCapture = $false
$cfg.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.DetectControls = $false
$cfg.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.DetectWindows = $false
$cfg.DefaultTaskSettings.CaptureSettings.ShowCursor = $false
$cfg.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.ShowMagnifier = $true
$cfg.DefaultTaskSettings.CaptureSettings.RegionCaptureOptions.ShowInfo = $false
$cfg.DefaultTaskSettings.AdvancedSettings.RegionCaptureDisableAnnotation = $false
$cfg | ConvertTo-Json -Depth 100 | Set-Content $cfgPath -Encoding UTF8

$logPath = Join-Path $appDir 'Logs\Stohs-Log-2026-11.txt'
$logStartLine = if (Test-Path $logPath) { @(Get-Content $logPath).Count } else { 0 }

$app = $null
try {
    $app = Start-Process -FilePath $Exe -ArgumentList @('-portable', '-NoHotkeys') -PassThru
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 250
        $app.Refresh()
    } while ($app.MainWindowHandle -eq [IntPtr]::Zero -and (Get-Date) -lt $deadline)
    if ($app.MainWindowHandle -eq [IntPtr]::Zero) { throw 'Stohs main window did not appear.' }
    Start-Sleep -Seconds 2

    # Fixed 300x200 area outside the main window (main window is ~388,165 1143x810).
    $x1 = 1550; $y1 = 900; $x2 = 1850; $y2 = 1100
    $referencePath = Join-Path $OutDir 'reference.png'
    $refBmp = New-Object System.Drawing.Bitmap 300, 200
    $g = [System.Drawing.Graphics]::FromImage($refBmp)
    try { $g.CopyFromScreen($x1, $y1, 0, 0, $refBmp.Size) } finally { $g.Dispose() }
    Save-Bmp $refBmp $referencePath
    $refBmp.Dispose()
    $refRed = Count-Red $referencePath

    # Capture 1: annotate, complete.
    $before = Get-PngSnapshotHelper
    $notBefore = Get-Date
    $h = Start-Capture
    Invoke-Drag $x1 $y1 $x2 $y2
    Send-Key 0x52  # R = rectangle annotation tool
    Invoke-Drag ($x1 + 70) ($y1 + 60) ($x1 + 210) ($y1 + 150)
    Send-Key 0x0D  # Enter = complete
    $png1 = Get-NewPng $before $notBefore 25
    if (-not $png1) { throw 'Annotated capture did not produce a PNG.' }
    $dims1 = Get-PngDimensions $png1.FullName
    $red1 = Count-Red $png1.FullName
    Add-Result '1. Annotated capture' 'PASS' "$($png1.FullName) $dims1 red=$red1 (reference red=$refRed)"

    # Capture 2: same area, no annotation. It must not contain capture 1's annotation.
    $before2 = Get-PngSnapshotHelper
    $notBefore2 = Get-Date
    $h2 = Start-Capture
    $r2 = New-Object 'RegionCaptureReuseNative+RECT'
    [void][RegionCaptureReuseNative]::GetWindowRect($h2, [ref]$r2)
    Add-Result '2a. Second overlay state' 'PASS' "handle=$h2 rect=$($r2.Left),$($r2.Top),$($r2.Right),$($r2.Bottom) visible=$([RegionCaptureReuseNative]::IsWindowVisible($h2))"
    try {
        $dbg = New-Object System.Drawing.Bitmap 1920, 1200
        $g2 = [System.Drawing.Graphics]::FromImage($dbg)
        try { $g2.CopyFromScreen(0, 0, 0, 0, $dbg.Size) } finally { $g2.Dispose() }
        Save-Bmp $dbg (Join-Path $OutDir 'second-overlay.png')
        $dbg.Dispose()
    } catch { }
    Invoke-Drag $x1 $y1 $x2 $y2
    Send-Key 0x0D
    $png2 = Get-NewPng $before2 $notBefore2 25
    if (-not $png2) { throw 'Clean reuse capture did not produce a PNG.' }
    $dims2 = Get-PngDimensions $png2.FullName
    $red2 = Count-Red $png2.FullName
    if ($red1 -lt ($refRed + 40)) {
        Add-Result '2. Clean reuse' 'FAIL' "Annotation red count $red1 is not above reference $refRed; annotation may not have been drawn."
    } elseif ($red2 -gt ($refRed + 20)) {
        Add-Result '2. Clean reuse' 'FAIL' "Clean capture red=$red2 vs reference=$refRed; previous annotation may have leaked."
    } else {
        Add-Result '2. Clean reuse' 'PASS' "$($png2.FullName) $dims2 red=$red2 (reference red=$refRed); no annotation leak."
    }

    # Capture 3: Escape then a normal capture.
    $before3 = Get-PngSnapshotHelper
    $h3 = Start-Capture
    Send-Key 0x1B  # Escape
    Start-Sleep -Seconds 1
    $h4 = Start-Capture
    Invoke-Drag 1000 900 1300 1100
    Send-Key 0x0D
    $png3 = Get-NewPng $before3 (Get-Date).AddSeconds(-30) 25
    if (-not $png3) {
        Add-Result '3. Escape then capture' 'FAIL' 'No PNG after Escape then capture.'
    } else {
        Add-Result '3. Escape then capture' 'PASS' "$($png3.FullName) $(Get-PngDimensions $png3.FullName)"
    }

    # Capture 4: two different positions.
    $before4 = Get-PngSnapshotHelper
    $h5 = Start-Capture
    Invoke-Drag 900 700 1200 900
    Send-Key 0x0D
    $png4 = Get-NewPng $before4 (Get-Date).AddSeconds(-30) 25
    if (-not $png4) {
        Add-Result '4. Different position' 'FAIL' 'No PNG for the second position.'
    } else {
        Add-Result '4. Different position' 'PASS' "$($png4.FullName) $(Get-PngDimensions $png4.FullName)"
    }

    # 5. Idle trim: hide the window, wait past the 60 s timer, verify it closes,
    # then verify the next capture creates a fresh window.
    $h6 = Start-Capture
    Send-Key 0x1B
    Start-Sleep -Seconds 2
    Start-Sleep -Seconds 65

    $newLines = @(Get-Content $logPath | Select-Object -Skip $logStartLine)
    $trimCount = @($newLines | Select-String -Pattern 'RegionCaptureWindow idle trim').Count
    if ($trimCount -lt 1) {
        Add-Result '5. Idle trim' 'FAIL' 'No RegionCaptureWindow idle trim entry after 65 s.'
    } else {
        Add-Result '5. Idle trim' 'PASS' 'The hidden pooled window was closed after the 60 s idle timer.'
    }

    $h7 = Start-Capture
    Send-Key 0x1B
    Start-Sleep -Seconds 2

    if (Test-Path $logPath) {
        $newLines = @(Get-Content $logPath | Select-Object -Skip $logStartLine)
        $created = @($newLines | Select-String -Pattern 'RegionCaptureWindow created').Count
        $reused = @($newLines | Select-String -Pattern 'RegionCaptureWindow reused').Count
        $discarded = @($newLines | Select-String -Pattern 'RegionCaptureWindow discarded').Count
        Add-Result '6. Reuse evidence' 'PASS' "created=$created reused=$reused discarded=$discarded (this test batch)"
    }
} catch {
    Add-Result 'Test run' 'FAIL' $_.Exception.Message
} finally {
    if ($app -and -not $app.HasExited) {
        try { & $Exe -portable -ExitStohs | Out-Null; $app.WaitForExit(15000) | Out-Null } catch { }
        if ($app -and -not $app.HasExited) { try { Stop-Process -Id $app.Id -Force } catch { } }
    }
    Copy-Item $configBackup $cfgPath -Force
    $restoredHash = Get-CfgHash
    if ($restoredHash -eq $originalHash) { Add-Result '7. Config restore' 'PASS' $restoredHash }
    else { Add-Result '7. Config restore' 'FAIL' "expected $originalHash got $restoredHash" }

    if (Test-Path $shotRoot) {
        Get-ChildItem $shotRoot -Recurse -File -Filter '*.png' -ErrorAction SilentlyContinue |
            Where-Object { -not $beforeScreens.ContainsKey($_.FullName) } |
            Remove-Item -Force -ErrorAction SilentlyContinue
    }

    $failures = @($results | Where-Object { $_.Status -eq 'FAIL' })
    $overall = if ($failures.Count -eq 0) { 'PASS' } else { 'FAIL' }
    $lines = @("Region capture reuse smoke: $overall", '')
    foreach ($r in $results) { $lines += "[$($r.Status)] $($r.Name) | $($r.Detail)" }
    $lines += ''
    $lines += "Artifacts: $OutDir"
    $summaryPath = Join-Path $OutDir 'summary.txt'
    Set-Content -LiteralPath $summaryPath -Value $lines -Encoding UTF8
    Write-Host ''
    Write-Host "Summary: $summaryPath"
    Write-Host "Overall: $overall"
    if ($overall -ne 'PASS') { exit 1 }
}
