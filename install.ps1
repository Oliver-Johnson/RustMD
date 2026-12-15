# Installs RustMD for the current user, with no admin rights needed:
#   - copies dist\rustmd.exe to %LOCALAPPDATA%\Programs\RustMD
#   - adds RustMD to the Start menu
#   - adds it to the "Open with" menu for .md and .markdown files (a message box confirms)
#
#   .\build.ps1          build first
#   .\install.ps1        install, or update the installed copy after rebuilding
#   .\install.ps1 -Uninstall
param([switch]$Uninstall)

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\RustMD'
$installed = Join-Path $installDir 'rustmd.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'RustMD.lnk'

if ($Uninstall) {
    if (Test-Path $installed) {
        # Removes the "Open with" entry; waits so the exe isn't in use when it's deleted.
        Start-Process -FilePath $installed -ArgumentList '--unregister' -Wait
    }
    Remove-Item $shortcut -ErrorAction SilentlyContinue
    Remove-Item $installDir -Recurse -ErrorAction SilentlyContinue
    "RustMD is uninstalled. (Settings stay in $env:APPDATA\RustMD; delete that folder to remove them too.)"
    return
}

$built = Join-Path $PSScriptRoot 'dist\rustmd.exe'
if (-not (Test-Path $built)) {
    throw "There's no dist\rustmd.exe yet. Build it first with .\build.ps1"
}
if (Get-Process -Name rustmd -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $installed }) {
    throw "RustMD is running from $installDir. Close it, then run this again."
}

New-Item -ItemType Directory -Force $installDir | Out-Null
Copy-Item $built $installed -Force

$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($shortcut)
$link.TargetPath = $installed
$link.WorkingDirectory = $installDir
$link.IconLocation = "$installed,0"
$link.Description = 'RustMD: a small, fast Markdown viewer'
$link.Save()

# Points "Open with" at the installed copy rather than the build folder.
Start-Process -FilePath $installed -ArgumentList '--register'

"Installed RustMD to $installDir"
"Start menu shortcut: $shortcut"
