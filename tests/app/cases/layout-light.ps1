param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The light look with the tabs at the side.
$look = @{ theme = 'light'; tab_layout = 'vertical' }
. "$PSScriptRoot\..\look.ps1"
