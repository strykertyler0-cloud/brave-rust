param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The dark look with the tabs on top.
$look = @{ theme = 'dark'; tab_layout = 'top' }
. "$PSScriptRoot\..\look.ps1"
