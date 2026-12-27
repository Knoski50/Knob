# Leaves settings.ini untouched; never uninstalls Voicemeeter or Spotify.
$ErrorActionPreference = 'Stop'
Get-Process knob -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $env:LOCALAPPDATA 'Knob\knob.exe') } | Stop-Process
$task = Get-ScheduledTask -TaskName 'Knob Audio Startup' -ErrorAction SilentlyContinue
if ($task) { Unregister-ScheduledTask -TaskName 'Knob Audio Startup' -Confirm:$false }
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Knob.lnk'
if (Test-Path $shortcut) { Remove-Item $shortcut }
$exe=Join-Path $env:LOCALAPPDATA 'Knob\knob.exe'
if(Test-Path $exe){Remove-Item $exe}
Write-Host 'Knob removed. Audio configuration and preferences were retained.'
