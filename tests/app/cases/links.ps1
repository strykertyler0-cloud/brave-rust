param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Bookmarks and shortcuts that are dragged: to a new tab, into a tab, to another place.
function Send-Mouse([string]$Kind, $At, [int]$Buttons = 1) {
    Invoke-DevTools (Get-Page 'chrome-ui') 'Input.dispatchMouseEvent' @{ type = $Kind; x = $At[0]; y = $At[1]; button = 'left'; buttons = $Buttons; clickCount = 1 } | Out-Null
}
function Move-Link($From, $To) {
    Send-Mouse 'mousePressed' $From
    foreach ($part in 0.1, 0.5, 0.9, 1, 1) {
        Send-Mouse 'mouseMoved' @(($From[0] + ($To[0] - $From[0]) * $part), ($From[1] + ($To[1] - $From[1]) * $part))
        Start-Sleep -Milliseconds 140
    }
    Send-Mouse 'mouseReleased' $To 0
}
# Where in an element: 0 is its left edge, 1 its right one.
function Get-Place([string]$Element, [double]$Part = 0.5) {
    $place = In-Interface "((r) => [r.left + r.width * $Part, r.top + r.height / 2].join())(($Element).getBoundingClientRect())"
    , @($place -split ',' | ForEach-Object { [double]$_ })
}
function Find-Part([string]$Kind, [string]$Name) { Get-Bar | Where-Object { $_.Key -like "$Kind-*" -and $_.Name -eq $Name } | Select-Object -First 1 }
# A bookmark of the bar, to a part of it or to a place.
function Move-Mark([string]$Name, $To, [double]$Share = 0.5) {
    $mark = Find-Part 'bookmark' $Name
    Move-Held $mark.Window (Get-Middle $mark) $(if ($To -is [Part]) { Get-Middle $To $Share } else { $To })
}
$page = @(700, 420)

Start-Browser
Set-Settings @{ motion = 'on' }
foreach ($n in 1..4) { Send-Command @{ cmd = 'add_bookmark'; title = "Mark $n"; url = (Site $n) } }
Wait-Equal 'the bar shows the bookmarks' { Get-Marks } 'Mark 1,Mark 2,Mark 3,Mark 4'

Move-Mark 'Mark 1' @(900, 20)
Wait-Equal 'one that is dropped behind the tabs opens in a new one' { Get-Titles } 'New tab,Page 1'
Wait-Equal 'which is shown' { Get-Address } "http://127.0.0.1:$SitePort/page"
Move-Mark 'Mark 2' (Find-Part 'tab' 'Page 1') 0.08
Wait-Equal 'or between two of them' { Get-Titles } 'New tab,Page 2,Page 1'
Move-Mark 'Mark 3' (Find-Part 'tab' 'Page 1')
Wait-Equal 'on a tab it opens in there' { Get-Titles } 'New tab,Page 2,Page 3'
Move-Mark 'Mark 4' $page
Wait-Equal 'and on the page in this one' { Get-Titles } 'New tab,Page 2,Page 4'
Assert-Equal 'nothing of the drag is left' ([Bar]::Find($Browser.Id, 'BraveRustFloat').Count) 0
Start-Sleep -Milliseconds 700
$gap = Get-Middle (Find-Part 'tab' 'Page 2') 0; $gap[0] -= 1
Move-Mark 'Mark 3' $gap
Wait-Equal 'in the gap between two tabs it opens there' { Get-Titles } 'New tab,Page 3,Page 2,Page 4'
Send-Command @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 3') }
Wait-Equal 'and can be closed' { Get-Titles } 'New tab,Page 2,Page 4'
Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'Page 4') }

Move-Mark 'Mark 1' (Find-Part 'bookmark' 'Mark 3') 0.8
Wait-Equal 'in the bar it changes its place' { Get-Marks } 'Mark 2,Mark 3,Mark 1,Mark 4'
Move-Mark 'Mark 4' (Find-Part 'bookmark' 'Mark 2') 0.2
Wait-Equal 'in both directions' { Get-Marks } 'Mark 4,Mark 2,Mark 3,Mark 1'
Assert-Equal 'without opening anything' (Get-Titles) 'New tab,Page 2,Page 4'
Press-Bar (Find-Part 'bookmark' 'Mark 1').Key
Wait-Equal 'a plain click opens it here' { Get-Titles } 'New tab,Page 2,Page 1'

Send-Command @{ cmd = 'new_tab' }
Wait-Equal 'a new tab has the shortcuts' { In-Interface "document.querySelectorAll('.shortcut:not(.add)').length > 2" } True
$names = "[...document.querySelectorAll('.shortcut:not(.add) .name')].slice(0, 3).map((n) => n.textContent).join()"
Start-Sleep -Milliseconds 700
Move-Link (Get-Place "document.querySelectorAll('.shortcut')[0]") (Get-Place "document.querySelectorAll('.shortcut')[1]" 0.8)
Wait-Equal 'and they can be put in another order' { In-Interface $names } 'GitHub,YouTube,Wikipedia'
Start-Sleep -Milliseconds 400
Move-Link (Get-Place "document.querySelectorAll('.shortcut')[3]") @(900, 20)
Wait-Equal 'from the page one can be carried up to the tabs' { (Get-Tabs).Count } 5
Stop-Browser

Start-Browser
Wait-Equal 'the next start has the same order' { Get-Marks } 'Mark 4,Mark 2,Mark 3,Mark 1'
Stop-Browser
Complete-Test
