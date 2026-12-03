$ErrorActionPreference='Stop'
# 同一受验证任务增加独立的周期触发器，无GUI也能在登录触发漏掉时恢复。
$recoveryTriggerId='AgentNotifyRecovery'
$recoveryInterval='PT5M'
$restartInterval='PT1M'
$restartCount=3
[Console]::InputEncoding=[System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)
function Resolve-AccountSid([string]$identity) {
    if ([string]::IsNullOrWhiteSpace($identity)) { throw 'identity_missing' }
    if ($identity -match '^S-1-') {
        return [System.Security.Principal.SecurityIdentifier]::new($identity).Value
    }
    return [System.Security.Principal.NTAccount]::new($identity).Translate([System.Security.Principal.SecurityIdentifier]).Value
}
function Same-AbsolutePath([string]$left,[string]$right) {
    # Only rooted paths are accepted; separator and drive-letter case are representation details.
    if ($left -match '\A\\\\[?.][\\/]' -or $right -match '\A\\\\[?.][\\/]') { return $false }
    if ($left -match '(?:\A|[\\/])\.\.(?:[\\/]|\z)' -or $right -match '(?:\A|[\\/])\.\.(?:[\\/]|\z)') { return $false }
    $absolute='\A(?:[A-Za-z]:[\\/]|\\\\[^\\/]+[\\/][^\\/]+(?:[\\/]|\z))'
    if ([string]::IsNullOrWhiteSpace($left) -or [string]::IsNullOrWhiteSpace($right) -or $left -notmatch $absolute -or $right -notmatch $absolute) { return $false }
    return [string]::Equals([IO.Path]::GetFullPath($left).TrimEnd('\','/'),[IO.Path]::GetFullPath($right).TrimEnd('\','/'),[StringComparison]::OrdinalIgnoreCase)
}
function Same-DaemonArguments([string]$actual,[string]$expected) {
    # Preserve the exact command grammar. Only its quoted absolute data path can normalize.
    $pattern='\A--data-dir "([^"\r\n]+)" launch-daemon\z'
    $a=[regex]::Match($actual,$pattern);$e=[regex]::Match($expected,$pattern)
    if (!$a.Success -or !$e.Success) { return $false }
    # A trailing backslash escapes the closing quote under Windows argv parsing.
    if ($a.Groups[1].Value.EndsWith('\') -or $e.Groups[1].Value.EndsWith('\')) { return $false }
    return (Same-AbsolutePath $a.Groups[1].Value $e.Groups[1].Value)
}
function Ensure-RecoveryTrigger($d,[bool]$enabled) {
    if ($d.Triggers.Count -eq 1) {
        $t=$d.Triggers.Create(1);$t.Id=$recoveryTriggerId
        $t.StartBoundary=(Get-Date).AddMinutes(5).ToString('yyyy-MM-ddTHH:mm:ss')
    } else { $t=$d.Triggers.Item(2) }
    $t.Repetition.Interval=$recoveryInterval;$t.Repetition.Duration='';$t.Repetition.StopAtDurationEnd=$false
    $t.Enabled=$enabled
}
try {
    $r=[Console]::In.ReadToEnd()|ConvertFrom-Json
    $name='AgentNotify.'+$r.sid
    $svc=New-Object -ComObject 'Schedule.Service'
    $svc.Connect()
    $folder=$svc.GetFolder('\')
    $task=$null
    try {$task=$folder.GetTask($name)} catch {if ($_.Exception.HResult -ne -2147024894){throw}}
    # Missing manifest is first-use only when no current-user task exists; never adopt it.
    if ($r.action -eq 'probe-uninstalled') {
        if ($task) { throw 'unowned_task' }
        @{installed=$false;running=$false;unsupported=$false;failed=$false;code='not_installed'}|ConvertTo-Json -Compress
        exit 0
    }
    if ($task) {
        $d=$task.Definition
        $sd=[System.Security.AccessControl.RawSecurityDescriptor]::new($task.GetSecurityDescriptor(7))
        if ($sd.Owner.Value -ne $r.sid) {throw 'owner_conflict'}
        foreach($ace in $sd.DiscretionaryAcl){
            if ($ace -isnot [System.Security.AccessControl.CommonAce]){throw 'unsupported_acl'}
            if ($ace.AceQualifier -eq [System.Security.AccessControl.AceQualifier]::AccessAllowed -and $ace.SecurityIdentifier.Value -notin @($r.sid,'S-1-5-18','S-1-5-32-544')){throw 'acl_conflict'}
        }
        if ($null -eq $sd.DiscretionaryAcl -or $d.Data -ne ('AgentNotify/v1/'+$r.id) -or (Resolve-AccountSid $d.Principal.UserId) -ne $r.sid -or $d.Principal.LogonType -ne 3 -or $d.Principal.RunLevel -ne 0 -or $d.Actions.Count -ne 1 -or $d.Actions.Item(1).Type -ne 0 -or !(Same-AbsolutePath $d.Actions.Item(1).Path $r.launcher) -or !(Same-DaemonArguments $d.Actions.Item(1).Arguments $r.arguments) -or !(Same-AbsolutePath $d.Actions.Item(1).WorkingDirectory $r.root) -or $d.Triggers.Count -notin @(1,2) -or $d.Triggers.Item(1).Type -ne 9 -or (Resolve-AccountSid $d.Triggers.Item(1).UserId) -ne $r.sid){throw 'definition_conflict'}
        if ($d.Triggers.Count -eq 2 -and ($d.Triggers.Item(2).Type -ne 1 -or $d.Triggers.Item(2).Id -ne $recoveryTriggerId)) {throw 'definition_conflict'}
    }
    if ($r.action -eq 'install' -and !$task){
        $d=$svc.NewTask(0);$d.Data='AgentNotify/v1/'+$r.id
        $d.RegistrationInfo.Author='AgentNotify'
        $d.Principal.UserId=$r.sid;$d.Principal.LogonType=3;$d.Principal.RunLevel=0
        $trigger=$d.Triggers.Create(9);$trigger.UserId=$r.sid;$trigger.Enabled=$true
        Ensure-RecoveryTrigger $d $true
        $a=$d.Actions.Create(0);$a.Path=$r.launcher;$a.Arguments=$r.arguments;$a.WorkingDirectory=$r.root
        $d.Settings.Enabled=$true;$d.Settings.AllowDemandStart=$true;$d.Settings.StartWhenAvailable=$true
        $d.Settings.ExecutionTimeLimit='PT0S';$d.Settings.MultipleInstances=2
        $d.Settings.DisallowStartIfOnBatteries=$false;$d.Settings.StopIfGoingOnBatteries=$false
        $d.Settings.RestartInterval=$restartInterval;$d.Settings.RestartCount=$restartCount
        $sddl='O:'+$r.sid+'D:P(A;;FA;;;'+$r.sid+')(A;;FA;;;SY)(A;;FA;;;BA)'
        $task=$folder.RegisterTaskDefinition($name,$d,2,$r.sid,$null,3,$sddl)
    }
    # 只修改已验证归属的登录触发；保留任务以允许手动启动和事件唤醒。
    if ($r.action -in @('autostart-on','autostart-off')) {
        if (!$task) {throw 'not_installed'}
        $enabled=($r.action -eq 'autostart-on')
        $d.Triggers.Item(1).Enabled=$enabled
        Ensure-RecoveryTrigger $d $enabled
        if ($enabled) {$d.Settings.Enabled=$true;$d.Settings.RestartInterval=$restartInterval;$d.Settings.RestartCount=$restartCount}
        else {$d.Settings.RestartCount=0;$d.Settings.RestartInterval=''}
        $originalSecurity=$task.GetSecurityDescriptor(7)
        $task=$folder.RegisterTaskDefinition($name,$d,4,$r.sid,$null,3,$originalSecurity)
        if ($task.Definition.Triggers.Item(1).Enabled -ne $enabled -or $task.Definition.Triggers.Item(2).Enabled -ne $enabled -or ($enabled -and !$task.Enabled)) {throw 'autostart_update_unconfirmed'}
    }
    # 已开启自启的旧安装沿用同一个受验证任务；只在策略缺失时更新，不循环注册。
    if ($r.action -eq 'recovery-settings' -and $task -and $task.Enabled -and $d.Triggers.Item(1).Enabled -and ($d.Triggers.Count -eq 1 -or !$d.Triggers.Item(2).Enabled -or $d.Triggers.Item(2).Repetition.Interval -ne $recoveryInterval -or $d.Triggers.Item(2).Repetition.Duration -ne '' -or $d.Settings.RestartCount -ne $restartCount -or $d.Settings.RestartInterval -ne $restartInterval)) {
        Ensure-RecoveryTrigger $d $true
        $d.Settings.RestartInterval=$restartInterval;$d.Settings.RestartCount=$restartCount
        $task=$folder.RegisterTaskDefinition($name,$d,4,$r.sid,$null,3,$task.GetSecurityDescriptor(7))
    }
    if ($r.action -eq 'start') {if (!$task){throw 'not_installed'};if($task.State -ne 4){$null=$task.Run($null)}}
    if ($r.action -eq 'uninstall' -and $task){$folder.DeleteTask($name,0);$task=$null}
    $autostart=if ($task) {[bool]($task.Enabled -and $task.Definition.Triggers.Item(1).Enabled)} else {$null}
    $code='ok'
    if ($r.action -eq 'status' -and $task -and $task.State -ne 4 -and $task.LastTaskResult -ne 0) {
        # Windows 结果码用于诊断，不把计划任务的运行状态伪装成 IPC 健康。
        $code='scheduler_last_result_'+[string]$task.LastTaskResult
    }
    @{installed=($null -ne $task);autostart=$autostart;running=$false;unsupported=$false;failed=$false;code=$code}|ConvertTo-Json -Compress
} catch {
    @{installed=$false;running=$false;unsupported=$false;failed=$true;code='scheduler_failed_or_ownership_conflict'}|ConvertTo-Json -Compress
}
