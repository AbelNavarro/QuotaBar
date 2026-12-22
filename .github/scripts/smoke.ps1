# Runs the demo on real Windows, checks where the strip lives and takes a picture.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Picture)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][Win]::SetProcessDPIAware()
function Find($parent, $class) { [Win]::FindWindowEx($parent, [IntPtr]::Zero, $class, [NullString]::Value) }
function Describe($name, $window) {
    $r = New-Object Win+Rect
    [void][Win]::GetWindowRect($window, [ref]$r)
    "$name visible=$([Win]::IsWindowVisible($window)) at $($r.Left),$($r.Top) size $($r.Right - $r.Left)x$($r.Bottom - $r.Top)"
}

$process = Start-Process -FilePath $Exe -ArgumentList '--demo' -PassThru
try {
    # Long enough to fall back to a floating window if there is no taskbar.
    Start-Sleep -Seconds 14
    if ($process.HasExited) { throw "quotabar.exe exited with code $($process.ExitCode)" }
    $taskbar = Find ([IntPtr]::Zero) 'Shell_TrayWnd'
    $strip = [IntPtr]::Zero
    if ($taskbar -ne [IntPtr]::Zero) {
        Write-Host "::notice title=Taskbar::$(Describe 'taskbar' $taskbar)"
        $strip = Find $taskbar 'Colluvio.QuotaBar'
    }
    $mode = 'taskbar'
    if ($strip -eq [IntPtr]::Zero) {
        $mode = 'floating'
        $strip = Find ([IntPtr]::Zero) 'Colluvio.QuotaBar'
    }
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
    $graphics = [System.Drawing.Graphics]::FromImage($image)
    try { $graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size) }
    catch { Write-Host "::warning::No screenshot: $_" }
    $image.Save($Picture)
    if ($strip -eq [IntPtr]::Zero) { throw 'QuotaBar runs but its strip does not exist' }
    Write-Host "::notice title=Strip::$mode, $(Describe 'strip' $strip)"
    if (-not [Win]::IsWindowVisible($strip)) { throw 'The strip is hidden' }
    if ($taskbar -ne [IntPtr]::Zero -and $mode -ne 'taskbar') { throw 'The strip did not attach to the taskbar' }
}
finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id }
}
