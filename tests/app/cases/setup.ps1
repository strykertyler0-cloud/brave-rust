param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The installer's window. It only rehearses: nothing is installed. It is read and used the
# way a screen reader does it.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Look {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr on, uint how);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
}
'@
$ui = [Windows.Automation.AutomationElement]
function Start-Setup([string[]]$With) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $script:Browser = Start-Process $Exe -ArgumentList $With -WorkingDirectory $Folder -PassThru
    $null = $Browser.Handle
    while ($clock.Elapsed.TotalSeconds -lt 30 -and -not $Browser.HasExited) {
        $script:Window = [Native]::FindWindow([NullString]::Value, $(if ($With -contains '--uninstall') { 'Remove Brave Rust' } else { 'Brave Rust Setup' }))
        if ($Window -ne 0 -and [Native]::IsWindowVisible($Window)) { break }
        Start-Sleep -Milliseconds 2
    }
    $script:Opened = $clock.ElapsedMilliseconds
    # As it looks the moment it is there.
    $script:First = Get-Colors
    $script:Root = $ui::FromHandle($Window)
}
function Get-All { @($Root.FindAll('Children', [Windows.Automation.Condition]::TrueCondition)) }
function Get-Node([string]$Id) { $Root.FindFirst('Children', [Windows.Automation.PropertyCondition]::new($ui::AutomationIdProperty, $Id)) }
function Get-Title { $title = Get-All | Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Text' } | Select-Object -First 1; if ($title) { $title.Current.Name } }
function Get-Buttons { (Get-All | Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' } | ForEach-Object { $_.Current.Name }) -join ', ' }
function Press([string]$Id) { (Get-Node $Id).GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
function Switch-Check([string]$Id) { $box = (Get-Node $Id).GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern); $box.Toggle(); Start-Sleep -Milliseconds 300; "$($box.Current.ToggleState)" }
function Get-Picture {
    $size = $Root.Current.BoundingRectangle
    $picture = New-Object Drawing.Bitmap ([int]$size.Width), ([int]$size.Height)
    $on = [Drawing.Graphics]::FromImage($picture); $dc = $on.GetHdc()
    $null = [Look]::PrintWindow($Window, $dc, 0); $on.ReleaseHdc($dc); $on.Dispose()
    $picture
}
# The stage, the page, its top and the main button.
function Get-Colors {
    $script:Root = $ui::FromHandle($Window)
    $picture = Get-Picture
    $scale = $picture.Width / 860
    $colors = foreach ($at in @(4, 4), @(330, 300), @(600, 5), @(680, 480)) { '{0:x6}' -f ($picture.GetPixel([int]($at[0] * $scale), [int]($at[1] * $scale)).ToArgb() -band 0xffffff) }
    $picture.Dispose()
    $colors -join ' '
}
function Close-Setup([string]$With, [int]$Code) { Press $With; Assert-Equal "'$With' closes it" ($Browser.WaitForExit(10000)) True; Assert-Equal 'and it says how it ended' $Browser.ExitCode $Code }

Start-Setup '--install', '--rehearse=0.0.1'
Write-Host "  opened after $Opened ms"
$paper = if ($First -match ' (1a1715) \1 c2451a') { '1a1715' } else { 'f7f3f0' }
Assert-Equal 'the first picture has all its colors' ($First -replace '^\w+') " $paper $paper c2451a"
$stage = [Convert]::ToInt32($First.Substring(0, 6), 16)
Assert-Equal 'and the brand is rust, not purple' (($stage -shr 16) -gt ($stage -shr 8 -band 255) -and ($stage -shr 8 -band 255) -gt ($stage -band 255)) True
Assert-Equal 'it needs no web engine' (@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($Browser.Id)").Count + @((Get-Process -Id $Browser.Id).Modules | Where-Object { $_.ModuleName -match 'EmbeddedBrowserWebView' }).Count) 0
Assert-Equal 'an update is offered' (Get-Title) 'A new version is here'
Assert-Equal 'with its buttons' (Get-Buttons) 'Not now, Update, Minimize, Close'
Assert-Equal 'and what is new' ((Get-Node 'text-200').Current.Name.Length -gt 40) True
Start-Sleep -Milliseconds 700
Assert-Equal 'a moment later it looks the same' ((Get-Colors) -replace '^\w+') ($First -replace '^\w+')
Press 'Begin'
Wait-Equal 'it shows how far it is' { $bar = Get-Node 'text-201'; if ($bar) { $bar.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).Current.Value -gt 0 } } True
$null = [Look]::PostMessage($Window, 0x10, 0, 0) # WM_CLOSE
Start-Sleep -Milliseconds 300
Assert-Equal 'it does not stop halfway' $Browser.HasExited False
Wait-Equal 'it gets there' { Get-Title } 'You now have version *'.Replace('*', (Get-Item $Exe).VersionInfo.ProductVersion)
Assert-Equal 'it can be opened then' (Get-Buttons) 'Open Brave Rust, Minimize, Close'
Close-Setup 'Open' 0

Start-Setup '--install', '--rehearse='
Assert-Equal 'a first installation is offered' (Get-Title) 'Install Brave Rust'
Assert-Equal 'with a shortcut' (Switch-Check 'Desktop') Off
Assert-Equal 'which can be ticked again' (Switch-Check 'Desktop') On
Press 'Where'
Wait-Equal 'it says where to' { [bool](Get-All | Where-Object { $_.Current.Name -like '*\BraveRust' }) } True
$size = $Root.Current.BoundingRectangle
Assert-Equal 'every part is inside the window' (@(Get-All | Where-Object { -not $size.Contains($_.Current.BoundingRectangle) }).Count) 0
Press 'Begin'
Wait-Equal 'it is installed' { Get-Title } 'Ready when you are'
Close-Setup 'Close' 0

Start-Setup '--uninstall', '--rehearse=0.0.1'
Assert-Equal 'removing asks first' (Get-Title) 'Remove Brave Rust?'
Assert-Equal 'and keeps the data' ((Get-Node 'Data').GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState.ToString()) Off
Close-Setup 'Leave' 2
Complete-Test
