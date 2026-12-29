#requires -Version 7.0
# A hotkey of several keys, on Windows itself (rows 7 to 9, 15, 16 and 22 of plan/status/S6.md): one press and one
# release however long it is held, another program's keys are refused and the old ones stay, Esc cancels only while
# a dictation is on, held or hands-free, and changing the hotkey while it is held ends the press.
# Not covered: that the app in front gets no Esc (rows 15 and 16), and Ctrl+Shift+Esc. A single key: check 60.
# Prove: the keys are never let go.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }

Build-Tools
Start-Testpad @()
$problems = @()
$down = @('down:ctrl', 'down:alt', 'down:space')
$up = @('up:space', 'up:alt', 'up:ctrl')

function Count-Lines($lines, [string]$pattern) { return @(@($lines) -match $pattern).Count }

function Start-Keys([string[]]$flags, [int]$seconds) {
    $keys = Start-Program $drive (@('keys', '--chord', 'Ctrl+Alt+Space', '--for', "$seconds") + $flags)
    if (-not (Wait-Line $keys '^ready$' 10)) {
        Fail "Ctrl+Alt+Space could not be bound: $(@(Read-Lines $keys) -join '; ')"
    }
    return $keys
}

Write-Host 'rows 7 and 8: held for 10 s'
$keys = Start-Keys @('--cancel') 14
Send-Keys ($down + 'wait:10000')
if (-not (Test-Breaking)) { Send-Keys $up }
$lines = Wait-End $keys 20
if ((Count-Lines $lines '^event: KeyDown') -ne 1 -or (Count-Lines $lines '^event: KeyUp') -ne 1) {
    $problems += 'row 8: not one press and one release for keys held 10 s'
}
Send-Keys $up

Write-Host 'row 9: keys another program holds'
$holder = Start-Program $drive @('hold', '--chord', 'Ctrl+Alt+J', '--for', '8')
if (-not (Wait-Line $holder '^held: ' 5)) { Broke 'the other program could not hold Ctrl+Alt+J' }
$keys = Start-Keys @('--rebind', 'Ctrl+Alt+J', '--after', '500') 5
Start-Sleep -Milliseconds 1500
Send-Keys ($down + 'wait:500' + $up)
$lines = Wait-End $keys 10
if ((Count-Lines $lines '^bind failed: another program holds') -ne 1) { $problems += 'row 9: taken keys were not refused' }
if ((Count-Lines $lines '^event: KeyDown') -ne 1) { $problems += 'row 9: the old hotkey stopped working' }
$null = Wait-End $holder 10

Write-Host 'row 15: Esc while held'
$keys = Start-Keys @('--cancel') 5
Send-Keys ($down + 'wait:300' + 'tap:esc' + 'wait:300' + $up)
$lines = Wait-End $keys 10
if ((Count-Lines $lines '^event: Cancel') -ne 1) { $problems += 'row 15: Esc while held did not cancel once' }

Write-Host 'row 15: Esc with nothing held, as in hands-free'
$keys = Start-Keys @('--hands-free') 4
Send-Keys @('tap:esc')
$lines = Wait-End $keys 10
if ((Count-Lines $lines '^event: Cancel') -ne 1) { $problems += 'row 15: Esc in hands-free did not cancel once' }

Write-Host 'row 16: Esc with nothing on'
$keys = Start-Keys @('--cancel') 4
Send-Keys @('tap:esc')
$lines = Wait-End $keys 10
if ((Count-Lines $lines '^event: ') -ne 0) { $problems += 'row 16: Esc with no dictation was taken' }

Write-Host 'row 22: the hotkey is changed while it is held'
$keys = Start-Keys @('--rebind', 'Ctrl+Alt+J', '--after', '2000') 6
Send-Keys ($down + 'wait:3000' + $up)
$lines = Wait-End $keys 10
$released = @(@($lines) -match '^event: KeyUp at ')
if ($released.Count -ne 1 -or [int]($released[0] -replace '.* at ', '') -ge 2900) {
    $problems += 'row 22: the press did not end when the hotkey was changed'
}

if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
Ok 'one press and one release, a taken chord refused, Esc only while recording, and a change ends the press'
