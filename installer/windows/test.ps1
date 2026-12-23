<#
.SYNOPSIS
Proves on a computer for tests that the installer installs, repairs, keeps and removes. Nobody has to be there.
.DESCRIPTION
Runs as administrator with Windows PowerShell 5.1. IT DELETES THE DATA OF BLICKHOLM VMS at the end, so it refuses to
start where anything of the product is already there. One line for each step; at the first failure it says what was
expected and what was found, shows the logs and ends with 1.
.EXAMPLE
.\test.ps1 -Bundle dist\BlickholmVMS-0.1.0-x64.exe -Logs logs
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)] [string] $Bundle,
    [Parameter(Mandatory = $true)] [string] $Logs
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Bundle = (Resolve-Path -LiteralPath $Bundle).Path
[void](New-Item -ItemType Directory -Force -Path $Logs)
$Logs = (Resolve-Path -LiteralPath $Logs).Path

$programFolder = Join-Path $env:ProgramFiles 'Blickholm VMS'
$dataFolder = Join-Path $env:ProgramData 'Blickholm VMS'
$startup = [Environment]::GetFolderPath('CommonStartup')
$menu = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Blickholm VMS'
$titles = 'Blickholm VMS Management Server', 'Blickholm VMS Recording Server'
$ours = 'BlickholmManagement', 'BlickholmRecording'
$postgres = 'blickholm-vms-postgres'
$services = $ours + $postgres
$uninstallKeys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
$system32 = Join-Path $env:SystemRoot 'System32'

$installWithin = 900
$removeWithin = 600
$answerWithin = 120
# What later steps compare with, and the log of the installer that belongs to the step.
$seen = @{}
$script:setupLog = $null

function Stop-Because([string] $Expected, [string] $Found) { throw "expected: $Expected`n        found:    $Found" }

# --- Programs with a time limit ---------------------------------------------------------------------------------
function Invoke-Limited([string] $Program, [string] $Arguments, [int] $Seconds) {
    $start = New-Object Diagnostics.ProcessStartInfo $Program, $Arguments
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $process = [Diagnostics.Process]::Start($start)
    try {
        # Both are read at the same time: a full pipe that nobody reads would stop the program.
        $out = $process.StandardOutput.ReadToEndAsync()
        $err = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit($Seconds * 1000)) {
            & (Join-Path $system32 'taskkill.exe') /PID $process.Id /T /F | Out-Null
            Stop-Because "$(Split-Path -Leaf $Program) $Arguments ends within $Seconds s" 'it still ran and was ended'
        }
        # A child that lives on can hold the pipes open.
        [void][Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($out, $err), 5000)
        $said = @($out, $err) | ForEach-Object { if ($_.IsCompleted) { $_.Result.Trim() } else { '' } }
        return New-Object PSObject -Property @{ Code = $process.ExitCode; Out = $said[0]; Err = $said[1] }
    } finally { $process.Dispose() }
}

# The answer of bh-ctl as an object. For `status`, 1 and 2 are answers too: a part works on something or failed.
function Get-Answer([string] $Words, [int[]] $Good = @(0), [int] $Seconds = 40) {
    $answer = Invoke-Limited (Join-Path $programFolder 'bh-ctl.exe') "$Words --json" $Seconds
    if ($Good -notcontains $answer.Code) { Stop-Because "bh-ctl $Words ends with $($Good -join ' or ')" "$($answer.Code): $($answer.Err) $($answer.Out)" }
    return $answer.Out | ConvertFrom-Json
}

# Runs $Look again and again. It gives nothing when all is well, else what was found.
function Wait-Until([string] $Expected, [int] $Seconds, [scriptblock] $Look) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        try { $found = (@(& $Look) -join '; ') } catch { $found = $_.Exception.Message }
        if (-not $found) { return }
        Start-Sleep -Milliseconds 1000
    } while ($clock.Elapsed.TotalSeconds -lt $Seconds)
    Stop-Because "$Expected within $Seconds s" $found
}

# Runs the bundle and waits for it. Its MSI writes a log of its own beside this one. /xlog is /log with every detail,
# also which actions were passed over because their condition was false.
function Invoke-Bundle([string] $LogName, [string] $Arguments, [int] $Seconds) {
    $script:setupLog = Join-Path $Logs "$LogName.log"
    $answer = Invoke-Limited $Bundle "$Arguments /quiet /norestart /xlog `"$($script:setupLog)`"" $Seconds
    switch ($answer.Code) {
        0 { return }
        3010 { Write-Host 'FINDING  the installer says that Windows must be restarted (3010). The test goes on without.'; return }
        1641 { Write-Host 'FINDING  the installer says that it has started a restart of Windows (1641).'; return }
        default { Stop-Because 'exit code 0 of the installer (3010 or 1641: a restart is needed)' ('{0} (0x{0:X8}) {1}' -f $answer.Code, $answer.Err) }
    }
}

# --- What is looked at ------------------------------------------------------------------------------------------
function Get-OurService([string] $Name) { Get-CimInstance Win32_Service -Filter "Name='$Name'" }

function Get-UninstallEntry {
    Get-ItemProperty -Path $uninstallKeys -ErrorAction SilentlyContinue |
        Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -like 'Blickholm VMS*' }
}

function Get-Hash([string] $Path) {
    if (-not (Test-Path -LiteralPath $Path)) { Stop-Because "the file $Path" 'it is not there' }
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}

# Everything that must be the same after a repair, and after removing and installing again with the data kept.
function Get-Kept {
    $kept = [ordered]@{}
    foreach ($service in 'management', 'recording') {
        foreach ($file in 'certificate\cert.pem', 'certificate\key.pem', 'settings.json') {
            $kept["$service\$file"] = Get-Hash (Join-Path $dataFolder "$service\$file")
        }
    }
    $kept['port of the database'] = (Get-Answer 'management database').database.port
    $link = Get-Answer 'recording management'
    $kept['management server of the recording server'] = $link.address
    $kept['registration'] = if ($link.registration) { $link.registration.id } else { 'none' }
    return $kept
}

function Assert-Kept {
    $now = Get-Kept
    $changed = foreach ($name in $seen.Kept.Keys) {
        if ($now[$name] -ne $seen.Kept[$name]) { "$name was $($seen.Kept[$name]) and is $($now[$name])" }
    }
    if ($changed) { Stop-Because 'settings, certificates, database and registration as before' ($changed -join '; ') }
}

function Assert-Installed {
    $missing = foreach ($path in 'bh-management.exe', 'bh-recording.exe', 'bh-worker.exe', 'bh-tray.exe', 'bh-ctl.exe', 'bh-setup.exe', 'LICENSE.md',
        'web\app\index.html', 'web\tray\index.html', 'web\lang\de.json', 'postgres\bin\postgres.exe',
        'ffmpeg\avutil-59.dll', 'ffmpeg\swscale-8.dll', 'ffmpeg\avcodec-61.dll', 'ffmpeg\COPYING.LGPLv2.1', 'ffmpeg\LICENSE.md', 'ffmpeg\SOURCE.txt') {
        if (-not (Test-Path -LiteralPath (Join-Path $programFolder $path))) { $path }
    }
    if ($missing) { Stop-Because "all programs and the page in $programFolder" "missing: $($missing -join ', ')" }
    $extra = Get-ChildItem -LiteralPath (Join-Path $programFolder 'web') -Recurse -Directory -Filter 'fake'
    if ($extra) { Stop-Because 'no fake data in web' ($extra.FullName -join ', ') }

    Wait-Until 'three services, automatic and running' $answerWithin {
        foreach ($name in $services) {
            $service = Get-OurService $name
            if (-not $service) { "$name is not there" }
            elseif ($service.StartMode -ne 'Auto' -or $service.State -ne 'Running') { "$name is $($service.StartMode), $($service.State)" }
        }
    }
    foreach ($name in $ours) {
        $actions = (Invoke-Limited (Join-Path $system32 'sc.exe') "qfailure $name" 20).Out
        if ([regex]::Matches($actions, 'RESTART -- ').Count -ne 3) { Stop-Because "three times RESTART as failure action of $name" $actions }
        $flag = (Invoke-Limited (Join-Path $system32 'sc.exe') "qfailureflag $name" 20).Out
        if ($flag -notmatch 'FAILURE_ACTIONS_ON_NONCRASH_FAILURES\s*:\s*TRUE') { Stop-Because "the failure flag TRUE of $name" $flag }
    }

    foreach ($title in $titles) {
        $program = if ($title -like '*Management*') { 'bh-management.exe' } else { 'bh-recording.exe' }
        $rules = @(Get-NetFirewallRule -DisplayName $title -ErrorAction SilentlyContinue)
        if ($rules.Count -ne 1) { Stop-Because "one firewall rule '$title'" "$($rules.Count)" }
        $for = ($rules[0] | Get-NetFirewallApplicationFilter).Program
        $what = "$($rules[0].Enabled), $($rules[0].Direction), $($rules[0].Action), $for"
        if ($what -notlike "True, Inbound, Allow, *\$program") { Stop-Because "the rule '$title' allows what comes in for $program" $what }
        foreach ($shortcut in (Join-Path $startup "$title.lnk"), (Join-Path $menu "$title.lnk")) {
            if (-not (Test-Path -LiteralPath $shortcut)) { Stop-Because "the shortcut $shortcut" 'it is not there' }
        }
    }

    $cameraRule = @(Get-NetFirewallRule -DisplayName 'Blickholm VMS recording server: video from cameras (UDP)' -ErrorAction SilentlyContinue)
    if ($cameraRule.Count -ne 1) { Stop-Because 'one firewall rule for video from cameras' "$($cameraRule.Count)" }
    $ports = $cameraRule[0] | Get-NetFirewallPortFilter
    $what = "$($cameraRule[0].Enabled), $($cameraRule[0].Direction), $($cameraRule[0].Action), $($ports.Protocol), $($ports.LocalPort), $(($cameraRule[0] | Get-NetFirewallApplicationFilter).Program)"
    if ($what -notlike 'True, Inbound, Allow, UDP, Any, *\bh-recording.exe') { Stop-Because 'UDP on any port allowed for bh-recording.exe' $what }

    # A person sees one product in the list of apps: the bundle, not the MSI inside it.
    $visible = @(Get-UninstallEntry | Where-Object { -not ($_.PSObject.Properties['SystemComponent'] -and $_.SystemComponent -eq 1) })
    if ($visible.Count -ne 1) { Stop-Because 'one visible entry in the list of apps' "$($visible.Count)" }

    # SYSTEM and the administrators, and for the database the account of its service. By number: names are translated.
    $allowed = @{ management = 'S-1-5-18', 'S-1-5-32-544'; recording = 'S-1-5-18', 'S-1-5-32-544'; postgres = 'S-1-5-18', 'S-1-5-32-544', 'S-1-5-20' }
    foreach ($name in $allowed.Keys) {
        $folder = Join-Path $dataFolder $name
        if (-not (Test-Path -LiteralPath $folder)) { Stop-Because "the folder $folder" 'it is not there' }
        $others = (Get-Acl -LiteralPath $folder).GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) |
            Where-Object { $_.AccessControlType -eq 'Allow' -and $allowed[$name] -notcontains $_.IdentityReference.Value }
        if ($others) { Stop-Because "$folder open to the services and administrators only" (Invoke-Limited (Join-Path $system32 'icacls.exe') "`"$folder`"" 20).Out }
    }
    foreach ($name in 'management', 'recording') { [void](Get-Hash (Join-Path $dataFolder "$name\settings.json")) }
}

function Assert-Answers {
    Wait-Until 'every part of the management server is ok' $answerWithin {
        $status = Get-Answer 'management status' @(0, 1, 2)
        if (@($status.parts | Where-Object { $_.name -eq 'database' }).Count -ne 1) { 'no part named database' }
        foreach ($part in $status.parts) { if ($part.state -ne 'ok') { $part | ConvertTo-Json -Compress -Depth 5 } }
    }
    Wait-Until 'certificate and port of the recording server are ok' $answerWithin {
        $status = Get-Answer 'recording status' @(0, 1, 2)
        foreach ($name in 'certificate', 'listener') {
            $part = $status.parts | Where-Object { $_.name -eq $name }
            if (-not $part -or $part.state -ne 'ok') { "$name`: $($part | ConvertTo-Json -Compress -Depth 5)" }
        }
        if ($status.info.role -ne 'active') { "role $($status.info.role)" }
    }
}

function Get-Page([string] $Path) {
    $url = "https://127.0.0.1:$($seen.Port)$Path"
    # The certificate is self-signed; it is not checked for this call only.
    return (Invoke-Limited (Join-Path $system32 'curl.exe') "--insecure --silent --show-error --max-time 20 --output NUL --write-out `"%{http_code} %{redirect_url}`" $url" 30)
}

function Assert-Pending {
    Wait-Until 'the recording server is registered and pending' $answerWithin {
        $link = Get-Answer 'recording management'
        if ($link.state -ne 'pending' -or -not $link.registration) { $link | ConvertTo-Json -Compress -Depth 6 }
    }
}

# What must be gone after every removal. A service that is being deleted disappears a moment later.
function Get-ProgramLeftover {
    foreach ($name in $services) { if (Get-OurService $name) { "service $name" } }
    foreach ($process in Get-Process -Name 'bh-*' -ErrorAction SilentlyContinue) { "process $($process.ProcessName)" }
    foreach ($path in $programFolder, $menu, 'HKLM:\SOFTWARE\Blickholm VMS') { if (Test-Path -LiteralPath $path) { $path } }
    foreach ($title in $titles) {
        if (Test-Path -LiteralPath (Join-Path $startup "$title.lnk")) { Join-Path $startup "$title.lnk" }
    }
    foreach ($rule in Get-NetFirewallRule -DisplayName 'Blickholm VMS*' -ErrorAction SilentlyContinue) { "firewall rule $($rule.DisplayName)" }
    foreach ($entry in Get-UninstallEntry) { "uninstall entry $($entry.PSChildName) ($($entry.DisplayName))" }
    $cache = Join-Path $env:ProgramData 'Package Cache'
    if (Test-Path -LiteralPath $cache) {
        foreach ($file in Get-ChildItem -LiteralPath $cache -Recurse -File -Filter 'BlickholmVMS*' -ErrorAction SilentlyContinue) { $file.FullName }
    }
}

function Get-DataLeftover {
    foreach ($path in $dataFolder, (Join-Path $env:LOCALAPPDATA 'Blickholm VMS')) {
        if (Test-Path -LiteralPath $path) {
            $path
            Get-ChildItem -LiteralPath $path -Recurse -Force -ErrorAction SilentlyContinue | Select-Object -First 20 | ForEach-Object { $_.FullName }
        }
    }
}

# --- Steps and what is shown when one fails ---------------------------------------------------------------------
function Show-Tail([string] $Title, [string] $Path, [int] $Lines) {
    Write-Host "--- ${Title}: $Path"
    try { Get-Content -LiteralPath $Path -Tail $Lines | ForEach-Object { Write-Host "    $_" } } catch { Write-Host "    not readable: $($_.Exception.Message)" }
}

function Show-Everything {
    if ($script:setupLog) {
        $name = [IO.Path]::GetFileNameWithoutExtension($script:setupLog)
        foreach ($log in Get-ChildItem -LiteralPath $Logs -Filter "$name*.log" | Sort-Object LastWriteTime) {
            # What the programs said, and which of our actions Windows Installer ran or passed over.
            $said = @(Select-String -LiteralPath $log.FullName -Pattern 'WixQuietExec:' | Select-Object -Last 60)
            $did = @(Select-String -LiteralPath $log.FullName -Pattern '^(Action start|MSI .*(Skipping|Doing) action).*(Prepare|Undo|Halt|Forget|Return|Flag|Remove)(Management|Recording|Database|Role|Tray)')
            if ($said.Count) {
                Write-Host "--- what bh-setup and other programs said: $($log.FullName)"
                $said | ForEach-Object { Write-Host "    $($_.Line)" }
            } else { Write-Host "--- no bh-setup line in this log: $($log.FullName)" }
            if ($did.Count) {
                Write-Host '--- our actions in it'
                $did | ForEach-Object { Write-Host "    $($_.Line)" }
            }
            Show-Tail 'end of the log of the installer' $log.FullName 40
        }
    }
    Write-Host '--- services'
    foreach ($name in $services) {
        $service = Get-OurService $name
        $text = if ($service) { "$($service.State), $($service.StartMode), exit code $($service.ExitCode) / $($service.ServiceSpecificExitCode), as $($service.StartName)" } else { 'not there' }
        Write-Host "    ${name}: $text"
    }
    foreach ($folder in 'management\log', 'recording\log', 'postgres\log') {
        $path = Join-Path $dataFolder $folder
        if (-not (Test-Path -LiteralPath $path)) { continue }
        foreach ($log in Get-ChildItem -LiteralPath $path -File -Filter '*.log') {
            Show-Tail 'log of a service' $log.FullName 40
            Copy-Item -LiteralPath $log.FullName -Destination (Join-Path $Logs "$($folder.Replace('\', '-'))-$($log.Name)") -ErrorAction SilentlyContinue
        }
    }
}

function Step([string] $Name, [scriptblock] $Work) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
        & $Work | Out-Null
        Write-Host ('ok      {0}  {1:N0} s' -f $Name, $clock.Elapsed.TotalSeconds)
    } catch {
        Write-Host ('FAILED  {0}  {1:N0} s' -f $Name, $clock.Elapsed.TotalSeconds)
        Write-Host "        $($_.Exception.Message)"
        $_.ScriptStackTrace -split "`n" | Select-Object -First 4 | ForEach-Object { Write-Host "        $_" }
        try { Show-Everything } catch { Write-Host "The logs could not all be shown: $($_.Exception.Message)" }
        exit 1
    }
}

# --- Before -----------------------------------------------------------------------------------------------------
$me = New-Object Security.Principal.WindowsPrincipal ([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { Write-Host 'Run this as administrator: it installs services.'; exit 1 }
$there = @(Get-ProgramLeftover) + @(Get-DataLeftover)
if ($there) {
    Write-Host "Nothing was done: this test deletes the data of Blickholm VMS, and something of it is on this computer:`n  $($there -join "`n  ")"
    exit 1
}

# --- The steps --------------------------------------------------------------------------------------------------
Step 'install management and recording' { Invoke-Bundle '1-install' 'BH_ROLES=management,recording' $installWithin }
Step 'programs, services, firewall, shortcuts and folders are in place' { Assert-Installed }
Step 'both services answer, the database is in order' { Assert-Answers }
Step 'the first administrator is still to be created' {
    $setup = Get-Answer 'management setup'
    if ($setup.needed -ne $true) { Stop-Because 'needed: true' ($setup | ConvertTo-Json -Compress) }
}
Step 'the web page answers' {
    $seen.Port = (Get-Answer 'management status' @(0, 1, 2)).port
    $page = Get-Page '/'
    if ($page.Out -ne "303 https://127.0.0.1:$($seen.Port)/app/") { Stop-Because "303 to /app/ on port $($seen.Port)" "$($page.Out) $($page.Err)" }
    $page = Get-Page '/app/'
    if ($page.Out -notmatch '^200( |$)') { Stop-Because '200 for /app/' "$($page.Out) $($page.Err)" }
}
Step 'the recording server registers and waits to be accepted' {
    [void](Get-Answer "recording management set 127.0.0.1:$($seen.Port)")
    Assert-Pending
    $seen.Kept = Get-Kept
}
Step 'restart as the tray app does it' {
    $before = (Get-Answer 'management status' @(0, 1, 2)).running_since
    # bh-ctl itself waits up to 60 seconds.
    [void](Get-Answer 'management restart --wait' @(0) 90)
    $after = (Get-Answer 'management status' @(0, 1, 2)).running_since
    if ($after -le $before) { Stop-Because "running since later than $before" "$after" }
    Assert-Answers
}
Step 'the same installer again changes nothing' {
    Invoke-Bundle '2-again' 'BH_ROLES=management,recording' $installWithin
    Assert-Installed; Assert-Answers; Assert-Pending; Assert-Kept
}
# The call above may find nothing to do. This one makes Windows Installer do all of its work, bh-setup included.
Step 'repair keeps settings, certificates and database' {
    Invoke-Bundle '3-repair' '/repair' $installWithin
    Assert-Installed; Assert-Answers; Assert-Pending; Assert-Kept
}
Step 'uninstall and keep the data' {
    Invoke-Bundle '4-uninstall-keep' '/uninstall' $removeWithin
    Wait-Until 'nothing left but the data' 60 { Get-ProgramLeftover }
    foreach ($file in 'management\settings.json', 'management\certificate\cert.pem', 'recording\settings.json', 'recording\certificate\cert.pem', 'postgres\PG_VERSION') {
        [void](Get-Hash (Join-Path $dataFolder $file))
    }
}
Step 'install again: the old data is used' {
    Invoke-Bundle '5-install-again' 'BH_ROLES=management,recording' $installWithin
    Assert-Installed; Assert-Answers; Assert-Pending; Assert-Kept
}
Step 'uninstall and remove the data: nothing is left' {
    Invoke-Bundle '6-uninstall-remove' '/uninstall BH_REMOVE_DATA=1' $removeWithin
    Wait-Until 'nothing of Blickholm VMS on the computer' 60 { Get-ProgramLeftover; Get-DataLeftover }
}
Write-Host 'Every step passed.'
exit 0
