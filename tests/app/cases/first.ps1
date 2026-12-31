param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The first moment of a start: the picture of the last one, and what is typed meanwhile.
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Runtime.InteropServices;
public static class First {
    [StructLayout(LayoutKind.Sequential)] struct Box { public int left, top, right, bottom; }
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr to, uint how);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Box box);

    /// How many colors a window shows along a line through the background picture.
    public static int Colors(IntPtr window, string file) {
        Box box;
        if (!GetClientRect(window, out box) || box.right < 300) return -1;
        using (var image = new Bitmap(box.right, box.bottom)) {
            using (var canvas = Graphics.FromImage(image)) {
                var dc = canvas.GetHdc();
                PrintWindow(window, dc, 1);
                canvas.ReleaseHdc(dc);
            }
            if (!string.IsNullOrEmpty(file)) image.Save(file);
            var found = new HashSet<int>();
            for (int i = 0; i <= 60; i++) found.Add(image.GetPixel((box.right - 1) * i / 60, box.bottom * 8 / 10).ToArgb());
            return found.Count;
        }
    }
}
'@
$picture = "$Data\start.picture"
$typed = "document.getElementById('omnibox').value"

# Starts the browser; `Early` runs with its window before the engine has drawn anything.
function Start-Early([scriptblock]$Early) {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$ToolsPort --remote-allow-origins=*"
    $script:Browser = Start-Process $Exe -ArgumentList '--portable', '--no-first-run' -WorkingDirectory $Folder -PassThru
    $null = $Browser.Handle
    $end = [DateTime]::Now.AddSeconds(10)
    while (($Browser.MainWindowHandle -eq 0 -or [First]::Colors($Browser.MainWindowHandle, '') -lt 0) -and [DateTime]::Now -lt $end) { $Browser.Refresh() }
    & $Early $Browser.MainWindowHandle
    $null = Get-Page 'chrome-ui' 30
    Wait-Equal 'the browser is there' { In-Interface "!!document.querySelector('.tab')" } True
}
function Get-Colors([IntPtr]$Window) { [First]::Colors($Window, $env:SHOT) }

Start-Early { param($window) $script:colors = Get-Colors $window }
Assert-Equal 'the first start has no picture yet' ($colors -in 1, 2) True
Wait-Equal 'but keeps one for the next' { Test-Path $picture } True 20
Wait-Equal 'and shows the time then' { In-Interface "getComputedStyle(document.getElementById('ntp-clock')).visibility" } 'visible'
Stop-Browser
$written = (Get-Item $picture).LastWriteTime

Start-Early { param($window)
    foreach ($key in 0x52, 0x55, 0x53, 0x54) { [void][First]::PostMessage($window, 0x100, [IntPtr]$key, [IntPtr]1) }
    $script:colors = Get-Colors $window
}
Assert-Equal 'the second one shows it at once' ($colors -gt 10) True
Wait-Equal 'what was typed by then is in the address bar' { In-Interface $typed } 'rust'
Start-Sleep -Milliseconds 1500
Assert-Equal 'the picture still fits' ((Get-Item $picture).LastWriteTime -eq $written) True
Send-Command @{ cmd = 'add_bookmark'; title = 'Mark'; url = (Site 1) }
Start-Sleep -Milliseconds 300
Stop-Browser

$site = Site 1
Start-Early { param($window)
    foreach ($letter in "http".ToUpper().ToCharArray()) { [void][First]::PostMessage($window, 0x100, [IntPtr][int]$letter, [IntPtr]1) }
    [void][First]::PostMessage($window, 0x100, [IntPtr]0x0D, [IntPtr]1)
}
Wait-Equal 'with Enter it is looked up' { (Get-Address) -match 'google' } True
Stop-Browser

Set-Content $picture 'damaged'
Start-Early { param($window) $script:colors = Get-Colors $window }
Assert-Equal 'a damaged picture is left out' ($colors -in 1, 2) True
Wait-Equal 'and made again' { (Get-Item $picture).Length -gt 100000 } True 20
Stop-Browser
Complete-Test
