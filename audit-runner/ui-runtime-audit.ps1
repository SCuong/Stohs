param(
    [Parameter(Mandatory = $true)][ValidateSet('rust', 'csharp')][string]$Implementation,
    [ValidateSet('English', 'Vietnamese')][string]$Language = 'English',
    [string]$StageRoot = 'V:\tmp\Stohs-migration-audit-2026-12-03-qoder',
    [string]$EvidenceRoot = 'V:\artifacts\Stohs\2026-12-03-migration-recovery'
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class StohsAuditNative {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
}
'@

$runName = "$Implementation-$Language"
$runDir = Join-Path $EvidenceRoot "runtime\$runName"
$shotDir = Join-Path $EvidenceRoot "screenshots\$runName"
$null = New-Item -ItemType Directory -Force -Path $runDir, $shotDir
$exe = Join-Path $StageRoot "$Implementation\Stohs.exe"
$workingDir = Split-Path $exe -Parent
$profileDir = Join-Path $workingDir 'Stohs'
$null = New-Item -ItemType Directory -Force -Path $profileDir
$configPath = Join-Path $profileDir 'ApplicationConfig.json'
$config = @{
    ApplicationVersion = '22.2.0.0'
    ShowStartScreen = $false
    ShowTray = $false
    DisableHotkeys = $true
    AutoCheckUpdate = $false
    SilentRun = $false
    FirstTimeMinimizeToTray = $false
    RememberMainFormPosition = $true
    MainFormPosition = '180, 120'
    RememberMainFormSize = $true
    MainFormSize = '900, 640'
    Language = $Language
    ThemeOptions = @{ UseDarkTheme = $false; UseSystemTheme = $false; Theme = 'Light' }
}
[System.IO.File]::WriteAllText($configPath, ($config | ConvertTo-Json -Depth 5), [System.Text.UTF8Encoding]::new($false))

$script:events = [System.Collections.Generic.List[object]]::new()
function Add-Event([string]$Name, [object]$Data) {
    $script:events.Add([pscustomobject]@{
        Timestamp = [DateTimeOffset]::Now.ToString('o')
        Name = $Name
        Data = $Data
    })
}

function Get-UiaRoot([IntPtr]$Hwnd) {
    if ($Hwnd -eq [IntPtr]::Zero) { return $null }
    return [System.Windows.Automation.AutomationElement]::FromHandle($Hwnd)
}

function Get-ProcessTopWindows($Process) {
    $result = [System.Collections.Generic.List[object]]::new()
    $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $Process.Id)
    $windows = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $condition)
    for ($i = 0; $i -lt $windows.Count; $i++) {
        $el = $windows.Item($i)
        try {
            if ($el.Current.NativeWindowHandle -ne 0) {
                $result.Add([pscustomobject]@{ Hwnd = [IntPtr]$el.Current.NativeWindowHandle; Title = $el.Current.Name; IsOffscreen = $el.Current.IsOffscreen })
            }
        } catch {}
    }
    return $result
}

function Save-SecondaryWindows($Process, [IntPtr]$MainHwnd, [string]$View, [switch]$CloseAfter) {
    foreach ($window in @(Get-ProcessTopWindows $Process)) {
        if ($window.Hwnd -eq $MainHwnd -or $window.IsOffscreen) { continue }
        $safeTitle = ($window.Title.ToLowerInvariant() -replace '[^a-z0-9]+', '-').Trim('-')
        $name = "$View-$safeTitle"
        Save-UiaSnapshot $window.Hwnd $name
        Save-WindowImage $window.Hwnd $name
        if ($CloseAfter) {
            $null = [StohsAuditNative]::PostMessage($window.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
            Add-Event 'secondary_window_close_requested' @{ View = $View; Hwnd = $window.Hwnd; Title = $window.Title }
        }
    }
}

function Save-UiaSnapshot([IntPtr]$Hwnd, [string]$Name) {
    Add-Event 'window_bounds' @{ View = $Name; Window = (Get-WindowFacts $Hwnd) }
    try { $root = Get-UiaRoot $Hwnd } catch {
        Add-Event 'uia_root_error' @{ View = $Name; Error = $_.Exception.Message }
        return
    }
    if ($null -eq $root) {
        Add-Event 'uia_unavailable' @{ View = $Name }
        return
    }
    $items = [System.Collections.Generic.List[object]]::new()
    $elements = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    for ($i = 0; $i -lt $elements.Count; $i++) {
        $el = $elements.Item($i)
        try {
            $c = $el.Current
            $r = $c.BoundingRectangle
            $patterns = @($el.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName })
            $items.Add([pscustomobject]@{
                Index = $i
                Name = $c.Name
                ControlType = $c.ControlType.ProgrammaticName
                AutomationId = $c.AutomationId
                ClassName = $c.ClassName
                IsOffscreen = $c.IsOffscreen
                IsEnabled = $c.IsEnabled
                X = [Math]::Round($r.X, 2)
                Y = [Math]::Round($r.Y, 2)
                Width = [Math]::Round($r.Width, 2)
                Height = [Math]::Round($r.Height, 2)
                Patterns = $patterns
            })
        } catch {
            Add-Event 'uia_element_read_error' @{ View = $Name; Index = $i; Error = $_.Exception.Message }
        }
    }
    $path = Join-Path $runDir "uia-$Name.json"
    [System.IO.File]::WriteAllText($path, ($items | ConvertTo-Json -Depth 5), [System.Text.UTF8Encoding]::new($false))
    Add-Event 'uia_snapshot' @{ View = $Name; Elements = $items.Count; Path = $path }
}

function Save-WindowImage([IntPtr]$Hwnd, [string]$Name) {
    $rect = New-Object StohsAuditNative+RECT
    if (-not [StohsAuditNative]::GetWindowRect($Hwnd, [ref]$rect)) {
        Add-Event 'window_rect_failed' @{ View = $Name }
        return
    }
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    if ($width -le 0 -or $height -le 0) {
        Add-Event 'window_rect_empty' @{ View = $Name; Width = $width; Height = $height }
        return
    }
    $bitmap = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()
    try {
        $ok = [StohsAuditNative]::PrintWindow($Hwnd, $hdc, 2)
    } finally {
        $graphics.ReleaseHdc($hdc)
        $graphics.Dispose()
    }
    $path = Join-Path $shotDir "$Name.png"
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    Add-Event 'window_image' @{ View = $Name; PrintWindow = $ok; Width = $width; Height = $height; Path = $path }
}

function Find-UiaElement([IntPtr]$Hwnd, [string]$Name) {
    $root = Get-UiaRoot $Hwnd
    if ($null -eq $root) { return $null }
    $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $matches = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
    for ($i = 0; $i -lt $matches.Count; $i++) {
        $el = $matches.Item($i)
        try {
            if (-not $el.Current.IsOffscreen -and $el.Current.IsEnabled) { return $el }
        } catch {}
    }
    return $null
}

function Invoke-UiaElement([IntPtr]$Hwnd, [string]$Name, [switch]$ExpandOnly, [switch]$Toggle) {
    $el = Find-UiaElement $Hwnd $Name
    if ($null -eq $el) {
        Add-Event 'control_not_found' @{ Control = $Name }
        return $false
    }
    try {
        $target = $el
        if (-not $Toggle) {
            $probe = $null
            $hasAction = $target.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$probe) -or
                $target.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$probe) -or
                $target.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$probe)
            if (-not $hasAction) {
                $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
                for ($depth = 0; $depth -lt 3; $depth++) {
                    $parent = $walker.GetParent($target)
                    if ($null -eq $parent) { break }
                    $target = $parent
                    if ($target.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$probe)) { break }
                }
            }
        }
        $pattern = $null
        if ($Toggle -and $target.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
            $pattern.Toggle()
        } elseif ($target.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern) -and -not $ExpandOnly) {
            $pattern.Invoke()
        } elseif ($target.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
            $pattern.Expand()
        } elseif ($target.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
            $pattern.Select()
        } else {
            Add-Event 'control_pattern_missing' @{ Control = $Name; Patterns = @($target.GetSupportedPatterns() | ForEach-Object ProgrammaticName) }
            return $false
        }
        Add-Event 'control_invoked' @{ Control = $Name; ControlType = $target.Current.ControlType.ProgrammaticName; UsedParent = -not [Object]::ReferenceEquals($target, $el) }
        Start-Sleep -Milliseconds 700
        Add-Event 'control_post_window' @{ Control = $Name; Window = (Get-WindowFacts $Hwnd) }
        return $true
    } catch {
        Add-Event 'control_invoke_error' @{ Control = $Name; Error = $_.Exception.Message }
        return $false
    }
}

function Get-WindowFacts([IntPtr]$Hwnd) {
    $r = New-Object StohsAuditNative+RECT
    $ok = [StohsAuditNative]::GetWindowRect($Hwnd, [ref]$r)
    return [pscustomobject]@{
        Success = $ok
        Left = $r.Left
        Top = $r.Top
        Width = $r.Right - $r.Left
        Height = $r.Bottom - $r.Top
    }
}

function Save-Metrics($Process, [string]$Phase) {
    $Process.Refresh()
    $cpu0 = $Process.TotalProcessorTime
    $time0 = [DateTime]::UtcNow
    Start-Sleep -Seconds 2
    $Process.Refresh()
    $elapsed = ([DateTime]::UtcNow - $time0).TotalSeconds
    $cpuDelta = ($Process.TotalProcessorTime - $cpu0).TotalSeconds
    $data = [pscustomobject]@{
        Phase = $Phase
        Timestamp = [DateTimeOffset]::Now.ToString('o')
        Id = $Process.Id
        WorkingSet64 = $Process.WorkingSet64
        PrivateMemorySize64 = $Process.PrivateMemorySize64
        VirtualMemorySize64 = $Process.VirtualMemorySize64
        PagedMemorySize64 = $Process.PagedMemorySize64
        Handles = $Process.HandleCount
        Threads = $Process.Threads.Count
        TotalProcessorSeconds = $Process.TotalProcessorTime.TotalSeconds
        IdleSampleSeconds = $elapsed
        CpuSecondsDuringSample = $cpuDelta
        CpuPercentOneLogicalProcessorBasis = if ($elapsed -gt 0) { 100.0 * $cpuDelta / $elapsed } else { $null }
        MainWindowTitle = $Process.MainWindowTitle
        MainWindowHandle = $Process.MainWindowHandle
    }
    $data | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 (Join-Path $runDir "metrics-$Phase.json")
    Add-Event 'metrics' $data
}

$proc = $null
$launchStarted = $null
$uiaReadyMs = $null
try {
    $launchStarted = [DateTime]::UtcNow
    $proc = Start-Process -FilePath $exe -ArgumentList @('-multi', '-portable') -WorkingDirectory $workingDir -PassThru
    Add-Event 'process_started' @{ Id = $proc.Id; Exe = $exe; Arguments = '-multi -portable'; Config = $configPath }
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    $hwnd = [IntPtr]::Zero
    do {
        Start-Sleep -Milliseconds 100
        $proc.Refresh()
        if ($proc.HasExited) { throw "Process exited during startup with code $($proc.ExitCode)" }
        $hwnd = [IntPtr]$proc.MainWindowHandle
        if ($hwnd -ne [IntPtr]::Zero) {
            try {
                $root = Get-UiaRoot $hwnd
                if ($null -ne $root) {
                    $uiaReadyMs = ([DateTime]::UtcNow - $launchStarted).TotalMilliseconds
                    break
                }
            } catch {}
        }
    } while ([DateTime]::UtcNow -lt $deadline)
    if ($null -eq $uiaReadyMs) { throw 'Main window/UIA not ready within 30 seconds' }
    Add-Event 'uia_ready' @{ MillisecondsFromStartProcess = $uiaReadyMs }
    Start-Sleep -Seconds 3
    $proc.Refresh()
    $hwnd = [IntPtr]$proc.MainWindowHandle
    Add-Event 'initial_window' (Get-WindowFacts $hwnd)
    Save-UiaSnapshot $hwnd 'main'
    Save-WindowImage $hwnd 'main'
    Save-Metrics $proc 'main-idle'
    Start-Sleep -Seconds 8
    Save-Metrics $proc 'main-idle-later'

    if ($Implementation -eq 'csharp' -and (Invoke-UiaElement $hwnd 'Light')) {
        Save-UiaSnapshot $hwnd 'main-dark-theme'
        Save-WindowImage $hwnd 'main-dark-theme'
        $null = Invoke-UiaElement $hwnd 'Dark'
    }

    if (Invoke-UiaElement $hwnd 'Capture') {
        Save-UiaSnapshot $hwnd 'capture-menu'
        Save-WindowImage $hwnd 'capture-menu'
        if ($Implementation -eq 'rust' -and (Invoke-UiaElement $hwnd 'Window list')) {
            Save-UiaSnapshot $hwnd 'capture-window-list'
            Save-WindowImage $hwnd 'capture-window-list'
        }
    }

    $views = if ($Implementation -eq 'csharp') {
        @('Application settings...', 'Task settings...', 'Hotkey settings...', 'History...', 'About...')
    } else {
        @('Application settings', 'Task settings', 'Hotkey settings', 'History', 'About')
    }
    foreach ($view in $views) {
        if (Invoke-UiaElement $hwnd $view) {
            $safe = ($view.ToLowerInvariant() -replace '[ .]', '-')
            Save-UiaSnapshot $hwnd $safe
            Save-WindowImage $hwnd $safe
            Save-SecondaryWindows $proc $hwnd $safe -CloseAfter
            if ($Implementation -eq 'rust' -and $view -like 'Application settings*') {
                if (Invoke-UiaElement $hwnd 'Use dark theme' -Toggle) {
                    Save-UiaSnapshot $hwnd 'settings-dark-theme'
                    Save-WindowImage $hwnd 'settings-dark-theme'
                    $null = Invoke-UiaElement $hwnd 'Use dark theme' -Toggle
                }
                foreach ($tab in @('Paths', 'Advanced')) {
                    if (Invoke-UiaElement $hwnd $tab -Toggle) {
                        Save-UiaSnapshot $hwnd "settings-$($tab.ToLowerInvariant())"
                        Save-WindowImage $hwnd "settings-$($tab.ToLowerInvariant())"
                    }
                }
            }
        }
    }

    if ($Implementation -eq 'rust' -and $Language -eq 'English') {
        foreach ($command in @('Screen recording...', 'Screen recording (GIF)...', 'Scrolling capture')) {
            $null = Invoke-UiaElement $hwnd 'About'
            $null = Invoke-UiaElement $hwnd 'Close'
            if ((Invoke-UiaElement $hwnd 'Capture') -and (Invoke-UiaElement $hwnd $command)) {
                $safe = ($command.ToLowerInvariant() -replace '[ .()]', '-')
                Start-Sleep -Seconds 1
                Save-UiaSnapshot $hwnd "command-$safe"
                Save-WindowImage $hwnd "command-$safe"
                $proc.Refresh()
                Add-Event 'command_post_state' @{ Command = $command; HasExited = $proc.HasExited; MainWindowTitle = $proc.MainWindowTitle; MainWindowHandle = $proc.MainWindowHandle }
            }
        }
    }

    if ($Implementation -eq 'rust') {
        $null = Invoke-UiaElement $hwnd 'About'
        $null = Invoke-UiaElement $hwnd 'Close'
    }
    $resizeOk = [StohsAuditNative]::SetWindowPos($hwnd, [IntPtr]::Zero, 180, 120, 700, 520, 0x0014)
    Start-Sleep -Seconds 1
    Add-Event 'resize' @{ Success = $resizeOk; Window = (Get-WindowFacts $hwnd) }
    Save-UiaSnapshot $hwnd 'resized-700x520'
    Save-WindowImage $hwnd 'resized-700x520'
    $null = [StohsAuditNative]::SetWindowPos($hwnd, [IntPtr]::Zero, 180, 120, 900, 640, 0x0014)
    Save-Metrics $proc 'post-navigation'
} catch {
    Add-Event 'fatal_harness_error' @{ Message = $_.Exception.Message; StackTrace = $_.ScriptStackTrace }
} finally {
    if ($null -ne $proc) {
        try {
            $proc.Refresh()
            if (-not $proc.HasExited) {
                $windows = @(Get-ProcessTopWindows $proc)
                foreach ($window in $windows) {
                    $null = [StohsAuditNative]::PostMessage($window.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
                }
                Add-Event 'close_windows_requested' @{ Id = $proc.Id; Count = $windows.Count; Titles = @($windows | ForEach-Object Title) }
                if (-not $proc.WaitForExit(10000)) {
                    Add-Event 'clean_exit_timeout' @{ Id = $proc.Id; StillRunning = $true }
                }
            }
            $proc.Refresh()
            Add-Event 'process_final' @{ Id = $proc.Id; HasExited = $proc.HasExited; ExitCode = $(if ($proc.HasExited) { $proc.ExitCode } else { $null }) }
        } catch {
            Add-Event 'cleanup_error' @{ Id = $proc.Id; Error = $_.Exception.Message }
        }
    }
    [System.IO.File]::WriteAllText((Join-Path $runDir 'events.json'), ($script:events | ConvertTo-Json -Depth 8), [System.Text.UTF8Encoding]::new($false))
    $logDir = Join-Path $profileDir 'Logs'
    if (Test-Path $logDir) {
        Copy-Item -Path (Join-Path $logDir '*') -Destination $runDir -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path $configPath) {
        Copy-Item $configPath (Join-Path $runDir 'ApplicationConfig.final.json') -Force
    }
    Write-Output "RUN_DIR=$runDir"
    Write-Output "EVENTS=$($script:events.Count)"
    Write-Output "UIA_READY_MS=$uiaReadyMs"
}
