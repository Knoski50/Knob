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
if ($Startup) {
    $current = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
    $action = New-ScheduledTaskAction -Execute $exe -Argument '--background' -WorkingDirectory $dest
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $current
    $principal = New-ScheduledTaskPrincipal -UserId $current -LogonType Interactive -RunLevel Limited
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
    Register-ScheduledTask -TaskName 'Knob Audio Startup' -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    Write-Host 'Knob will start at sign-in. Disable the existing Banana startup entry manually if it duplicates this task.'
}
Start-Process $exe
