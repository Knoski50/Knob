# Embedded in Knob. Invoked only when querying or changing startup registration.
$ErrorActionPreference = 'Stop'
try {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $sid = $identity.User.Value
    $taskName = "Knob Audio Startup-$sid"
    $mode = $env:KNOB_STARTUP_MODE
    $exe = $env:KNOB_STARTUP_EXE
    $installed = Join-Path $env:LOCALAPPDATA 'Knob\knob.exe'
    $tasks = Get-ScheduledTask -TaskPath '\'
    $task = $tasks | Where-Object TaskName -eq $taskName
    $legacyTask = $tasks | Where-Object {
        $_.TaskName -eq 'Knob Audio Startup' -and
        $_.Principal.UserId -in @($identity.Name, $sid) -and
        $_.Actions.Count -eq 1 -and $_.Actions[0].Execute -in @($exe, $installed) -and
        $_.Actions[0].Arguments -eq '--background'
    }

    $shortcut = Join-Path ([Environment]::GetFolderPath('Startup')) 'Knob.lnk'
    $legacyShortcut = $false
    if (Test-Path -LiteralPath $shortcut) {
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut($shortcut)
        $legacyShortcut = $link.TargetPath -in @($exe, $installed) -and $link.Arguments -eq '--background'
    }

    if ($mode -eq 'status') {
        if (($task -and $task.Settings.Enabled) -or
            ($legacyTask -and $legacyTask.Settings.Enabled) -or $legacyShortcut) { exit 0 }
        exit 2
    }

    if ($mode -eq 'enable') {
        $action = New-ScheduledTaskAction -Execute $exe -Argument '--background' -WorkingDirectory (Split-Path -LiteralPath $exe)
        $trigger = New-ScheduledTaskTrigger -AtLogOn -User $sid
        $trigger.Delay = 'PT0S'
        $principal = New-ScheduledTaskPrincipal -UserId $sid -LogonType Interactive -RunLevel Limited
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
        Register-ScheduledTask -TaskName $taskName -TaskPath '\' -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    } elseif ($mode -eq 'disable') {
        if ($task) { Unregister-ScheduledTask -InputObject $task -Confirm:$false }
    } else {
        throw 'Unknown startup command'
    }

    if ($legacyTask) { Unregister-ScheduledTask -InputObject $legacyTask -Confirm:$false }
    if ($legacyShortcut) { Remove-Item -LiteralPath $shortcut }
    exit 0
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
}
