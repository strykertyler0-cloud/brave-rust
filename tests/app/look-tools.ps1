# Looks for cut text, things that overlap or leave the window, weak contrast and buttons
# without a name: every page of the browser, in three sizes.
$audit = [IO.File]::ReadAllText("$PSScriptRoot\audit.js")
$found = @{}
function Look([string]$Where) {
    Start-Sleep -Milliseconds 350
    foreach ($flaw in "$(In-Interface $audit)".Split("`n")) { if ($flaw) { $found[$flaw] = "$flaw   ($Where)" } }
}
function Set-Size([int]$Width, [int]$Height) {
    $Browser.Refresh()
    # A window that fills the screen has to be made a normal one first.
    [void][Native]::ShowWindow($Browser.MainWindowHandle, 9)
    [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, $Width, $Height, $true)
    Start-Sleep -Milliseconds 400
}
