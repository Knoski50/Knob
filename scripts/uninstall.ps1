# Leaves settings.ini untouched; never uninstalls Voicemeeter or Spotify.
$ErrorActionPreference = 'Stop'
Get-Process knob -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $env:LOCALAPPDATA 'Knob\knob.exe') } | Stop-Process
$exe = Join-Path $env:LOCALAPPDATA 'Knob\knob.exe'
if (Test-Path $exe) {
    $result = Start-Process $exe -ArgumentList '--disable-startup' -Wait -PassThru
    if ($result.ExitCode -ne 0) { throw 'Could not remove Knob startup registration.' }
}
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Knob.lnk'
if (Test-Path $shortcut) { Remove-Item $shortcut }
if(Test-Path $exe){Remove-Item $exe}
Write-Host 'Knob removed. Audio configuration and preferences were retained.'
