#requires -Version 7.0
# Opening Dhvani again shows the setup window of the copy that runs: it is closed, a second copy is started, and
# the window is back, from the first copy. Needs the zip, and a machine with no Dhvani running.
# Prove: instead of a second copy, an event of another name is set.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }

$folder = Expand-Shipped
if (-not $folder) { Blocked 'there is no zip: run scripts\package-windows.ps1 first' }
if (Get-Process -Name Dhvani -ErrorAction SilentlyContinue) { Blocked 'a Dhvani is running already' }
$program = Join-Path $folder 'Dhvani.exe'
$first = Start-Dhvani $program

$window = Wait-Window 'DhvaniSetup' 15
if ($window) {
    $WM_CLOSE = 0x10
    [void][Desk]::PostMessage($window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Seconds 1
    if ([Desk]::IsWindowVisible($window)) { Broke 'the setup window would not close' }
}
else { Write-Host '  no setup window at the first start: this machine was set up before' }

if (Test-Breaking) {
    $other = [Threading.EventWaitHandle]::new($false, [Threading.EventResetMode]::AutoReset,
        'Local\dev.dhvani.app.other')
    [void]$other.Set()
}
else {
    $second = Start-Dhvani $program
    if (-not $second.WaitForExit(10000)) { Fail 'the second copy did not end' }
}

$window = Wait-Window 'DhvaniSetup' 10
if (-not $window) { Fail 'the first copy did not show its setup window again' }
$owner = [uint32]0
[void][Desk]::GetWindowThreadProcessId($window, [ref]$owner)
if ($owner -ne $first.Id) { Fail 'the setup window is not the first copy''s' }
# Said, not judged: a program started by a script may not be allowed to the front.
Write-Host "  in front: $([Desk]::GetForegroundWindow() -eq $window)"
Ok 'a second start shows the setup window of the first copy again'
