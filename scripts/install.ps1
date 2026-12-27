# Optional per-user installation. No admin rights or Windows priority changes.
param([switch]$Startup)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$source = Join-Path $root 'target\release\knob.exe'
if (-not (Test-Path $source)) { throw 'Build Knob first with scripts\build.ps1.' }
$dest = Join-Path $env:LOCALAPPDATA 'Knob'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
$exe = Join-Path $dest 'knob.exe'
Copy-Item $source $exe -Force
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Knob.lnk'
$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($shortcut)
$link.TargetPath = $exe
$link.WorkingDirectory = $dest
$link.Save()
$mode = if ($Startup) { '--enable-startup' } else { '--disable-startup' }
$result = Start-Process $exe -ArgumentList $mode -Wait -PassThru
if ($result.ExitCode -ne 0) { throw 'Could not update Knob startup registration.' }
Start-Process $exe
