param(
    [Parameter(Mandatory = $true)][ValidateSet('rust', 'csharp')][string]$Implementation,
    [ValidateSet('Png','Jpeg')][string]$InputFormat = 'Png',
    [string]$StageRoot = 'V:\tmp\Stohs-migration-audit-2026-12-03-qoder',
    [string]$EvidenceRoot = 'V:\artifacts\Stohs\2026-12-03-migration-recovery'
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class EditorAuditNative {
    [DllImport("user32.dll", SetLastError=true)] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    public delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lParam);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
'@

$runName = "$Implementation-$InputFormat-editor"
$runDir = Join-Path $EvidenceRoot "runtime\$runName"
$shotDir = Join-Path $EvidenceRoot "screenshots\$runName"
$fixtureDir = Join-Path $StageRoot 'fixtures'
New-Item -ItemType Directory -Force -Path $runDir, $shotDir, $fixtureDir | Out-Null
$events = [System.Collections.Generic.List[object]]::new()
function Event([string]$name, $data) {
    $events.Add([pscustomobject]@{ Timestamp = (Get-Date); Name = $name; Data = $data })
    Write-Output "$name=$($data | ConvertTo-Json -Compress -Depth 5)"
}
function Get-TopWindows([int]$pidValue) {
    $items = [System.Collections.Generic.List[object]]::new()
    $cb = [EditorAuditNative+EnumWindowsProc]{
        param($hwnd, $lp)
        $ownerPid = 0
        [void][EditorAuditNative]::GetWindowThreadProcessId($hwnd, [ref]$ownerPid)
        if ($ownerPid -eq $pidValue -and [EditorAuditNative]::IsWindowVisible($hwnd)) {
            $r = New-Object EditorAuditNative+RECT
            [void][EditorAuditNative]::GetWindowRect($hwnd, [ref]$r)
            $items.Add([pscustomobject]@{ Hwnd = $hwnd.ToInt64(); Left = $r.Left; Top = $r.Top; Width = $r.Right-$r.Left; Height = $r.Bottom-$r.Top })
        }
        return $true
    }
    [void][EditorAuditNative]::EnumWindows($cb, [IntPtr]::Zero)
    return $items.ToArray()
}
function Get-UiaTitle([IntPtr]$hwnd) {
    try { return [System.Windows.Automation.AutomationElement]::FromHandle($hwnd).Current.Name } catch { return '' }
}
function Save-Window([IntPtr]$hwnd, [string]$name) {
    $r = New-Object EditorAuditNative+RECT
    if (-not [EditorAuditNative]::GetWindowRect($hwnd, [ref]$r)) { throw 'GetWindowRect failed' }
    $w = $r.Right-$r.Left; $h = $r.Bottom-$r.Top
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    $ok = [EditorAuditNative]::PrintWindow($hwnd, $hdc, 2)
    $g.ReleaseHdc($hdc); $g.Dispose()
    $path = Join-Path $shotDir "$name.png"
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $uia = for ($i=0; $i -lt $all.Count; $i++) {
        $e = $all.Item($i)
        [pscustomobject]@{ Name=$e.Current.Name; Type=$e.Current.ControlType.ProgrammaticName; AutomationId=$e.Current.AutomationId; Enabled=$e.Current.IsEnabled; Offscreen=$e.Current.IsOffscreen }
    }
    $uiaPath = Join-Path $runDir "uia-$name.json"
    $uia | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $uiaPath -Encoding UTF8
    Event 'window_saved' @{ Name=$name; Hwnd=$hwnd.ToInt64(); Title=(Get-UiaTitle $hwnd); Width=$w; Height=$h; PrintWindow=$ok; Screenshot=$path; Uia=$uiaPath; Elements=$all.Count }
}
function Find-Descendant([System.Windows.Automation.AutomationElement]$root, [string[]]$names) {
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    for ($i=0; $i -lt $all.Count; $i++) {
        $e = $all.Item($i)
        if ($names -contains $e.Current.Name) { return $e }
    }
    return $null
}
function Invoke-Element([System.Windows.Automation.AutomationElement]$element) {
    $current = $element
    for ($depth=0; $depth -lt 4 -and $current; $depth++) {
        $pattern = $null
        if ($current.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
            ([System.Windows.Automation.InvokePattern]$pattern).Invoke(); return $true
        }
        $current = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($current)
    }
    return $false
}
function Close-ProcessWindows([int]$pidValue) {
    foreach ($w in @(Get-TopWindows $pidValue)) {
        [void][EditorAuditNative]::PostMessage([IntPtr]$w.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    }
}

$extension = if ($InputFormat -eq 'Jpeg') { 'jpg' } else { 'png' }
$fixture = Join-Path $fixtureDir "editor-64x48.$extension"
$bmp = New-Object System.Drawing.Bitmap 64, 48
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.Clear([System.Drawing.Color]::FromArgb(255, 24, 31, 44))
$g.FillRectangle([System.Drawing.Brushes]::DeepSkyBlue, 8, 8, 30, 20)
$g.Dispose()
$format = if ($InputFormat -eq 'Jpeg') { [System.Drawing.Imaging.ImageFormat]::Jpeg } else { [System.Drawing.Imaging.ImageFormat]::Png }
$bmp.Save($fixture,$format)
$bmp.Dispose()
$sentinel = New-Object System.Drawing.Bitmap 23, 17
$gfx = [System.Drawing.Graphics]::FromImage($sentinel)
$gfx.Clear([System.Drawing.Color]::DarkOrange)
$gfx.Dispose()
[System.Windows.Forms.Clipboard]::SetImage($sentinel)
$sentinel.Dispose()
$profile = New-Item -ItemType Directory -Force (Join-Path $StageRoot "$Implementation/Stohs")
$configPath = Join-Path $profile 'ApplicationConfig.json'
$config = @{
    ApplicationVersion='22.2.0.0'; ShowStartScreen=$false; ShowTray=$false
    DisableHotkeys=$true; AutoCheckUpdate=$false; SilentRun=$false
    FirstTimeMinimizeToTray=$false; Language='English'
    SaveImageSubFolderPattern='editor-audit'
    ThemeOptions=@{UseDarkTheme=$false; Theme='Light'}
}
[IO.File]::WriteAllText($configPath, ($config | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
$exe = Join-Path $StageRoot "$Implementation\Stohs.exe"
$before = @(Get-ChildItem -LiteralPath (Join-Path $StageRoot "$Implementation\Stohs\Screenshots") -File -Recurse -ErrorAction SilentlyContinue | Select-Object Name,Length,LastWriteTime)
$p = $null
try {
    $p = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe -Parent) -ArgumentList @('-multi','-portable','-ImageEditor', ('"' + $fixture + '"')) -PassThru
    Event 'process_started' @{ Id=$p.Id; Exe=$exe; Fixture=$fixture }
    $editor = $null
    $deadline = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $deadline -and -not $editor) {
        Start-Sleep -Milliseconds 100
        $p.Refresh()
        if ($p.HasExited) { throw "Process exited early: $($p.ExitCode)" }
        foreach ($w in @(Get-TopWindows $p.Id)) {
            $title = Get-UiaTitle ([IntPtr]$w.Hwnd)
            if ($title -match '(?i)editor') { $editor = [pscustomobject]@{ Hwnd=[IntPtr]$w.Hwnd; Title=$title } }
        }
    }
    if (-not $editor) { throw 'Editor window not found' }
    Start-Sleep -Milliseconds 1200
    Save-Window $editor.Hwnd 'editor-initial'
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($editor.Hwnd)
    if ($Implementation -eq 'csharp') {
        $invoked = [EditorAuditNative]::SetForegroundWindow($editor.Hwnd)
        if (-not $invoked) { throw 'Cannot focus the C# editor' }
        [System.Windows.Forms.SendKeys]::SendWait('^+s')
        Event 'save_as_invoked' @{ Invoked=$true; Control='Ctrl+Shift+S' }
    } else {
        $saveAs = Find-Descendant $root @('Save as...','Save as','Save As...')
        if (-not $saveAs) { throw 'Save as control not found' }
        $controlName = $saveAs.Current.Name
        $invoked = Invoke-Element $saveAs
        Event 'save_as_invoked' @{ Invoked=$invoked; Control=$controlName }
    }
    Start-Sleep -Milliseconds 1200
    $afterWindows = @(Get-TopWindows $p.Id)
    $afterInfo = @($afterWindows | ForEach-Object { [pscustomobject]@{ Hwnd=$_.Hwnd; Title=(Get-UiaTitle ([IntPtr]$_.Hwnd)); Width=$_.Width; Height=$_.Height } })
    Event 'windows_after_save_as' $afterInfo
    $dialog = $afterWindows | Where-Object { (Get-UiaTitle ([IntPtr]$_.Hwnd)) -match '(?i)save as|lưu|save' -and $_.Hwnd -ne $editor.Hwnd.ToInt64() } | Select-Object -First 1
    if ($dialog) {
        Save-Window ([IntPtr]$dialog.Hwnd) 'save-as-dialog'
        [void][EditorAuditNative]::PostMessage([IntPtr]$dialog.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 500
    }
    $p.Refresh()
    $after = @(Get-ChildItem -LiteralPath (Join-Path $StageRoot "$Implementation\Stohs\Screenshots") -File -Recurse -ErrorAction SilentlyContinue | Select-Object Name,Length,LastWriteTime)
    $outputs = foreach ($item in @(Get-ChildItem -LiteralPath (Join-Path $StageRoot "$Implementation/Stohs/Screenshots") -File -Recurse -ErrorAction SilentlyContinue)) {
        if ($before.Name -contains $item.Name) { continue }
        $image = [Drawing.Image]::FromFile($item.FullName)
        try {
            [pscustomobject]@{ Name=$item.Name; Bytes=$item.Length; Width=$image.Width; Height=$image.Height; Hash=(Get-FileHash $item.FullName).Hash }
        } finally { $image.Dispose() }
    }
    Event 'new_output_dimensions' @($outputs)
    Event 'screenshot_files_after_save_as' @{ Before=$before; After=$after; EditorStillVisible=[bool](@(Get-TopWindows $p.Id | Where-Object { $_.Hwnd -eq $editor.Hwnd.ToInt64() }).Count) }
}
catch {
    Event 'error' @{ Message=$_.Exception.Message; Position=$_.InvocationInfo.PositionMessage }
}
finally {
    if ($p -and -not $p.HasExited) {
        Close-ProcessWindows $p.Id
        if (-not $p.WaitForExit(10000)) {
            Start-Sleep -Milliseconds 500
            Close-ProcessWindows $p.Id
            if (-not $p.WaitForExit(5000)) { Stop-Process -Id $p.Id -Force; [void]$p.WaitForExit(3000) }
        }
    }
    if ($p) {
        $p.Refresh()
        Event 'process_final' @{ Id=$p.Id; HasExited=$p.HasExited; ExitCode=$(if ($p.HasExited) { $p.ExitCode } else { $null }) }
    }
    $events | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $runDir 'events.json') -Encoding UTF8
}
