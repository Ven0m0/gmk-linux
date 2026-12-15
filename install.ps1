#Requires -Version 5.1
<#
.SYNOPSIS
  Install gmk-linux on Windows and set it up to run at logon.
.DESCRIPTION
  Builds and installs gmk-linux.exe with cargo, hides the raw stick with HidHide so
  games only see the virtual Xbox 360 pad, and registers a per-user scheduled task
  that runs `gmk-linux run` at logon. Safe to re-run. Needs ViGEmBus installed.
  HidHide changes need admin rights; the script asks for them once through UAC.
.EXAMPLE
  .\install.ps1
.EXAMPLE
  .\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
  # Skip the HidHide step (games may then see both the raw stick and the virtual pad).
  [switch]$SkipHidHide,
  # Skip the logon scheduled task.
  [switch]$SkipTask,
  # Remove the task, the HidHide entries and the installed binary.
  [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'

$TaskName = 'gmk-linux'
$DeviceMatch = 'VID_0483&PID_575[01]'
$Exe = Join-Path -Path $env:USERPROFILE -ChildPath '.cargo\bin\gmk-linux.exe'
$HidHideCli = Join-Path -Path $env:ProgramFiles `
  -ChildPath 'Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe'

function Test-Admin {
  $id = [Security.Principal.WindowsIdentity]::GetCurrent()
  ([Security.Principal.WindowsPrincipal]$id).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Stop-Driver {
  $task = Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
  if ($task) { Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue }
  Get-Process -Name 'gmk-linux' -ErrorAction SilentlyContinue | Stop-Process -Force
}

# Run HidHideCLI commands (each an argument array) elevated, once.
function Invoke-HidHide {
  param([Parameter(Mandatory)][string[][]]$Commands)
  $lines = foreach ($c in $Commands) {
    $quoted = ($c | ForEach-Object { "'" + $_.Replace("'", "''") + "'" }) -join ' '
    "& '$HidHideCli' $quoted; if (`$LASTEXITCODE) { exit `$LASTEXITCODE }"
  }
  $script = $lines -join '; '
  $shell = (Get-Process -Id $PID).Path
  if (Test-Admin) {
    & $shell -NoProfile -Command $script
    $code = $LASTEXITCODE
  } else {
    $p = Start-Process -FilePath $shell -Verb RunAs -Wait -PassThru `
      -ArgumentList '-NoProfile', '-Command', $script
    $code = $p.ExitCode
  }
  if ($code -ne 0) { throw "HidHideCLI failed with exit code $code" }
}

function Get-HidHideState {
  [pscustomobject]@{
    Apps    = @(& $HidHideCli --app-list) | ForEach-Object { ($_ -replace '^--app-reg\s+"|"$', '') }
    Devices = @(& $HidHideCli --dev-list) | ForEach-Object { ($_ -replace '^--dev-hide\s+"|"$', '') }
  }
}

function Get-StickInstancePath {
  $groups = & $HidHideCli --dev-gaming | ConvertFrom-Json
  $groups.devices |
    Where-Object { $_.deviceInstancePath -match $DeviceMatch } |
    ForEach-Object { $_.deviceInstancePath }
}

if ($Uninstall) {
  Stop-Driver
  if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
    Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
    Write-Host 'Removed scheduled task.'
  }
  if (-not $SkipHidHide -and (Test-Path -Path $HidHideCli)) {
    $state = Get-HidHideState
    $cmds = @()
    foreach ($d in ($state.Devices | Where-Object { $_ -match $DeviceMatch })) {
      $cmds += , @('--dev-unhide', $d)
    }
    if ($state.Apps -contains $Exe) { $cmds += , @('--app-unreg', $Exe) }
    if ($cmds.Count) { Invoke-HidHide -Commands $cmds; Write-Host 'Removed HidHide entries.' }
  }
  if (Test-Path -Path $Exe) { & cargo uninstall gmk-linux }
  Write-Host 'Uninstalled.'
  return
}

# Preflight
if (-not (Get-Command -Name cargo -ErrorAction SilentlyContinue)) {
  throw 'cargo not found. Install Rust from https://rustup.rs and re-run.'
}
if (-not (Get-Service -Name ViGEmBus -ErrorAction SilentlyContinue)) {
  throw 'ViGEmBus is not installed. Get it from https://github.com/nefarius/ViGEmBus/releases and re-run.'
}
if (-not $SkipHidHide -and -not (Test-Path -Path $HidHideCli)) {
  Write-Warning 'HidHide not found (https://github.com/nefarius/HidHide/releases); skipping the hide step.'
  $SkipHidHide = $true
}

# 1. Install the binary (the running copy locks the file, so stop it first)
Stop-Driver
& cargo install --path $PSScriptRoot --locked
if ($LASTEXITCODE -ne 0) { throw 'cargo install failed' }
& $Exe list

# 2. Hide the raw stick from games, whitelist our binary
if (-not $SkipHidHide) {
  $stick = @(Get-StickInstancePath)
  if (-not $stick) {
    Write-Warning 'GMK stick not found by HidHide (plugged in?); skipping the hide step.'
  } else {
    $state = Get-HidHideState
    $cmds = @()
    if ($state.Apps -notcontains $Exe) { $cmds += , @('--app-reg', $Exe) }
    foreach ($d in $stick) {
      if ($state.Devices -notcontains $d) { $cmds += , @('--dev-hide', $d) }
    }
    $cmds += , @('--cloak-on')
    Invoke-HidHide -Commands $cmds
    Write-Host "HidHide: whitelisted $Exe, hid $($stick -join ', ')."
  }
}

# 3. Start at logon without a console window
if (-not $SkipTask) {
  $user = "$env:USERDOMAIN\$env:USERNAME"
  $action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless `"$Exe`" run"
  $trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
  $settings = New-ScheduledTaskSettingsSet -RestartCount 999 `
    -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew
  $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
  $null = Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger `
    -Settings $settings -Principal $principal -Force
  Start-ScheduledTask -TaskName $TaskName
  Start-Sleep -Seconds 2
  $state = (Get-ScheduledTask -TaskName $TaskName).State
  Write-Host "Scheduled task '$TaskName' registered and started (state: $state)."
}

Write-Host 'Done. Check Fortnite > Settings > Controller for a single controller.'
