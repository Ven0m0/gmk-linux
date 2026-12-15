#Requires -Version 5.1
# Starts the gmk-linux scheduled task (registered by install.ps1). Safe to run when already running.
$ErrorActionPreference = 'Stop'

# Two copies fighting over the stick breaks input, so close the vendor app first.
Get-Process -Name 'GMKDriverNetUI' -ErrorAction SilentlyContinue | Stop-Process

if (-not (Get-ScheduledTask -TaskName 'gmk-linux' -ErrorAction SilentlyContinue)) {
  throw "Scheduled task 'gmk-linux' not found. Run install.ps1 first."
}
# Stop-ScheduledTask alone leaves the headless process alive, so kill it too (restart semantics).
Stop-ScheduledTask -TaskName 'gmk-linux' -ErrorAction SilentlyContinue
Get-Process -Name 'gmk-linux' -ErrorAction SilentlyContinue | Stop-Process -Force
Start-ScheduledTask -TaskName 'gmk-linux'
Start-Sleep -Seconds 2
if (Get-Process -Name 'gmk-linux' -ErrorAction SilentlyContinue) { 'gmk-linux running' } else { throw 'gmk-linux did not start' }
