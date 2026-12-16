# Installs RustMD for the current user, with no admin rights needed:
#   - in a copy of the source code, builds it first with build.ps1
#   - copies rustmd.exe to %LOCALAPPDATA%\Programs\RustMD, from this folder in a download, or
#     from dist\ in the source code
#   - adds RustMD to the Start menu
#   - adds it to the "Open with" menu for .md and .markdown files (a message box confirms)
#
#   .\install.ps1                 install, or update the installed copy (building it first
#                                 in the source code)
#   .\install.ps1 -Backend wgpu   build and install the Direct3D 12 version (source code only)
#   .\install.ps1 -NoBuild        install what's already in dist\, without building
#   .\install.ps1 -Uninstall
param(
    [switch]$Uninstall,
    [switch]$NoBuild,
    [ValidateSet('glow', 'wgpu')]
    [string]$Backend = 'glow'
)

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\RustMD'
$installed = Join-Path $installDir 'rustmd.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'RustMD.lnk'

# Windows won't replace or delete a program while it's running. Checked before anything else,
# so an uninstall isn't left half done and a long build doesn't end with "close RustMD".
if (Get-Process -Name rustmd -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $installed }) {
    throw "RustMD is running from $installDir. Close it, then run this again."
}

if ($Uninstall) {
    if (Test-Path $installed) {
        # Removes the "Open with" entry; waits so the exe isn't in use when it's deleted.
        Start-Process -FilePath $installed -ArgumentList '--unregister' -Wait
    }
    Remove-Item $shortcut -ErrorAction SilentlyContinue
    Remove-Item $installDir -Recurse -ErrorAction SilentlyContinue
    # Something else, such as antivirus, can still have a file there open.
    if (Test-Path $installDir) {
        throw "Couldn't delete everything in $installDir. Close anything using it, then run this again."
    }
    "RustMD is uninstalled. (Settings stay in $env:APPDATA\RustMD; delete that folder to remove them too.)"
    return
}

# build.ps1 names its output after the backend: rustmd.exe or rustmd-wgpu.exe.
$name = if ($Backend -eq 'glow') { 'rustmd.exe' } else { "rustmd-$Backend.exe" }

# The source code has Cargo.toml beside this script; a download has rustmd.exe instead.
if (Test-Path (Join-Path $PSScriptRoot 'Cargo.toml')) {
    $built = Join-Path $PSScriptRoot "dist\$name"
    if (-not $NoBuild) {
        # build.ps1 moves to this folder, so come back to where we started afterwards.
        Push-Location
        try { & (Join-Path $PSScriptRoot 'build.ps1') -Backend $Backend } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { throw "The build didn't finish, so nothing was installed." }
    }
    if (-not (Test-Path $built)) {
        throw "There's no dist\$name. Run .\install.ps1 without -NoBuild to build it."
    }
} else {
    $built = Join-Path $PSScriptRoot $name
    if (-not (Test-Path $built)) {
        $hint = if ($Backend -ne 'glow') { ' The download has only the OpenGL version; for wgpu, build RustMD from its source code.' } else { '' }
        throw "There's no $name in this folder.$hint"
    }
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
