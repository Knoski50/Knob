# Embedded in Knob. Invoked only when querying or changing startup registration.
$ErrorActionPreference = 'Stop'
try {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $sid = $identity.User.Value
    $taskName = "Knob Audio Startup-$sid"
    $mode = $env:KNOB_STARTUP_MODE
    $exe = $env:KNOB_STARTUP_EXE
    $installed = Join-Path $env:LOCALAPPDATA 'Knob\knob.exe'
    $tasks = Get-ScheduledTask | Where-Object TaskPath -eq '\'
    $task = $tasks | Where-Object TaskName -eq $taskName
    $legacyTask = $tasks | Where-Object {
        if ($_.TaskName -ne 'Knob Audio Startup' -or @($_.Actions).Count -ne 1) { return $false }
        $action = $_.Actions[0]
        if ($action.Execute.Trim('"') -notin @($exe, $installed) -or $action.Arguments -ne '--background') { return $false }

        # Task Scheduler can return either an account name or a SID.
        $owner = $_.Principal.UserId
        if ($owner -in @($identity.Name, $sid, [Environment]::UserName)) { return $true }
        try {
            return ([Security.Principal.NTAccount]::new($owner).Translate([Security.Principal.SecurityIdentifier])).Value -eq $sid
        } catch [Security.Principal.IdentityNotMappedException] {
            return $false
        }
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
