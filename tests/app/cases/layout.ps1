param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Looks for cut text, things that overlap or leave the window, weak contrast and buttons
# without a name: every page of the browser, in three sizes and two looks.
$audit = [IO.File]::ReadAllText("$PSScriptRoot\..\audit.js")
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
$sections = 'overview', 'appearance', 'tabs', 'newtab', 'startup', 'search', 'downloads', 'privacy', 'security', 'permissions', 'passwords', 'performance', 'shortcuts', 'data', 'about'

Start-Browser
2..4 | ForEach-Object { Open-Tab $_ }
foreach ($look in @{ theme = 'dark'; tab_layout = 'top' }, @{ theme = 'light'; tab_layout = 'vertical' }) {
    Set-Settings $look
    foreach ($size in @(1360, 860), @(900, 640), @(660, 440)) {
        Set-Size $size[0] $size[1]
        $where = "$($look.theme), $($size[0]) wide"
        foreach ($section in $sections) { Send-Command @{ cmd = 'open_builtin'; page = 'settings'; section = $section }; Look "$section, $where" }
        foreach ($page in 'history', 'downloads', 'extensions') { Send-Command @{ cmd = 'open_builtin'; page = $page; section = '' }; Look "$page, $where" }
        Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'New tab') }; Look "new tab, $where"
        Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'Page 2') }
        foreach ($button in 'menu', 'shields', 'extensions') {
            In-Interface "document.getElementById('btn-$button').click(); 1" | Out-Null
            Look "$button, $where"
            In-Interface "document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); 1" | Out-Null
        }
    }
}
Assert-Equal 'the last size was really that small' ((In-Interface 'innerWidth') -lt 700) True
Assert-Equal 'no flaws' ($found.Values -join "`n                ") ''
Stop-Browser
Complete-Test
