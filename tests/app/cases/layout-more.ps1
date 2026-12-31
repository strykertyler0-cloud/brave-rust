param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters
. "$PSScriptRoot\..\look-tools.ps1"

# The pages and arrangements that the other two do not come by, dark and light.
Start-Browser
2..3 | ForEach-Object { Open-Tab $_ }
Set-Settings @{ download_dir = $Folder; check_downloads = $false; https_upgrade_enabled = $false; tab_layout = 'top' }
Send-Command @{ cmd = 'download_addresses'; urls = @((Site 1 '/download?name=a file with quite a long name for a small window.txt&kb=40')) }
function Close-All { In-Interface "document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); 1" | Out-Null }
$rounds = @(@('dark', 1360, 860), @('light', 1360, 860), @('light', 900, 640), @('dark', 660, 440))
foreach ($round in $rounds) {
    Set-Settings @{ theme = $round[0]; wallpaper_preset = 'none' }
    Set-Size $round[1] $round[2]
    $where = "$($round[0]), $($round[1]) wide"
    foreach ($place in @('passwords', ''), @('passwords', 'checkup'), @('welcome', ''), @('downloads', '')) {
        Send-Command @{ cmd = 'open_builtin'; page = $place[0]; section = $place[1] }; Look "$($place -join '/'), $where"
    }
    In-Interface "document.getElementById('downloads-add').click(); 1" | Out-Null; Look "addresses, $where"
    In-Interface "document.getElementById('downloads-add').click(); document.querySelector('#downloads-list .download').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 200, clientY: 200 })); 1" | Out-Null; Look "download menu, $where"
    Wait-Equal 'its menu offers a check' { In-Interface "(() => { const has = () => [...document.querySelectorAll('#pop-tab button')].some((b) => b.textContent.includes('Check')); if (!has()) document.querySelector('#downloads-list .download').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 200, clientY: 200 })); return has(); })()" } True
    In-Interface "[...document.querySelectorAll('#pop-tab button')].find((b) => b.textContent.includes('Check')).click(); 1" | Out-Null; Look "checksum, $where"
    In-Interface "document.getElementById('check-dialog').close(); document.getElementById('btn-downloads').click(); 1" | Out-Null; Look "recent downloads, $where"
    Close-All
    Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'New tab') }
    foreach ($layout in 'center', 'wide', 'columns', 'cover') {
        Set-Settings @{ ntp = @{ layout = $layout }; wallpaper_preset = $(if ($layout -eq 'cover') { 'pines' } else { 'none' }) }; Look "new tab $layout, $where"
    }
    In-Interface "document.getElementById('ntp-customize').click(); 1" | Out-Null; Look "customize, $where"
    In-Interface "document.getElementById('ntp-customize').click(); 1" | Out-Null
    Send-Command @{ cmd = 'toggle_side_panel'; panel = 'tabs' }; Look "tab panel, $where"
    Send-Command @{ cmd = 'toggle_side_panel'; panel = 'tabs' }
}
Assert-Equal 'no flaws' ($found.Values -join "`n                ") ''
Stop-Browser
Complete-Test
