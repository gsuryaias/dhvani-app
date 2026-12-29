#requires -Version 7.0
# Runs the checks in scripts\checks\windows. verify.sh is for the Mac; this is its small counterpart.
#
#   ./scripts/verify-windows.ps1                  every check
#   ./scripts/verify-windows.ps1 -Only 10,30      those whose names begin so
#   ./scripts/verify-windows.ps1 -Break           every check spoils its input, and must then fail
#
# Exit 0: everything ran and passed. 1: something failed. 77: something could not run. 2: a check broke, and the
# checks after it were not run. With -Break a check passes only by failing.
#
# The checks press keys, move the pointer and change the clipboard: not for a PC somebody is using.
[CmdletBinding()]
param(
    [string[]]$Only = @(),
    [switch]$Break
)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$folder = Join-Path $PSScriptRoot 'checks\windows'
$checks = @(Get-ChildItem (Join-Path $folder '[0-9]*.ps1') | Sort-Object Name)
# `pwsh -File` hands "10,30" over as one word.
$wanted = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
if ($wanted.Count -gt 0) {
    $checks = @($checks | Where-Object { $name = $_.Name; @($wanted | Where-Object { $name.StartsWith($_) }).Count })
}
if ($checks.Count -eq 0) { Write-Host 'there is no such check'; exit 2 }

# BREAK spoils inputs. It must come from this script alone.
if ($Break) { $env:BREAK = '1' } else { Remove-Item Env:BREAK -ErrorAction SilentlyContinue }
$shell = (Get-Process -Id $PID).Path

# A check's exit code counts only with the last line it printed (standard output, where its verdict goes): a script
# that cannot be read, or one that breaks half way, ends with 1 as a failed check does.
function Get-Verdict([int]$code, [string]$last, [bool]$spoiled) {
    if ($code -eq 0 -and $last -cmatch '^ok: ') {
        if ($spoiled) { return 'NOT CAUGHT' }
        return 'pass'
    }
    # A check with several spoils says so when one of them was not caught.
    if ($code -eq 0 -and $spoiled -and $last -cmatch '^prove: ') { return 'NOT CAUGHT' }
    if ($code -eq 1 -and $last -cmatch '^fail: ') {
        if ($spoiled) { return 'caught' }
        return 'FAIL'
    }
    if ($code -eq 77 -and $last -cmatch '^blocked: ') { return 'blocked' }
    return "BROKE ($code)"
}

$results = @()
$stopped = $false
foreach ($check in $checks) {
    if ($stopped) {
        $results += [pscustomobject]@{ Check = $check.BaseName; Result = 'not run'; Seconds = 0 }
        continue
    }
    Write-Host "== $($check.Name)"
    $started = Get-Date
    $said = New-Object System.Collections.ArrayList
    # Its error stream goes straight to the screen: mixed in here, a late line of it could pass for the last one.
    & $shell -NoProfile -ExecutionPolicy Bypass -File $check.FullName | ForEach-Object {
        Write-Host "$_"
        [void]$said.Add("$_")
    }
    $code = $LASTEXITCODE
    $seconds = [int]((Get-Date) - $started).TotalSeconds
    $last = "$(@($said | Where-Object { $_.Trim() }) | Select-Object -Last 1)"
    $result = Get-Verdict $code $last ([bool]$Break)
    $results += [pscustomobject]@{ Check = $check.BaseName; Result = $result; Seconds = $seconds }
    if ($result -like 'BROKE*') {
        Write-Host "$($check.Name) is broken: the run stops here"
        $stopped = $true
    }
}
Remove-Item Env:BREAK -ErrorAction SilentlyContinue
$results | Format-Table -AutoSize | Out-String | Write-Host

if (@($results | Where-Object { $_.Result -like 'BROKE*' }).Count) { exit 2 }
if (@($results | Where-Object { $_.Result -ceq 'FAIL' -or $_.Result -ceq 'NOT CAUGHT' }).Count) { exit 1 }
if (@($results | Where-Object { $_.Result -eq 'blocked' }).Count) { exit 77 }
exit 0
