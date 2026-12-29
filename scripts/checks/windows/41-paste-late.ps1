#requires -Version 7.0
# Pasting when it cannot be done at once (rows 36, 37 and 40 to 43 of plan/status/S6.md): Shift held, another
# program holding the clipboard, a very large picture, another program in front.
# Not covered: rows 40 with Shift held or while quitting.
# Prove: Shift is let go at once.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

Build-Tools
$problems = @()
$words = 'Words that had to wait.'

function Hold-Shift {
    Send-Keys @('down:shift')
    if (Test-Breaking) { Send-Keys @('up:shift') }
}

function Count-Lines($lines, [string]$pattern) { return @(@($lines) -match $pattern).Count }

function Test-Arrived([string]$row, [string]$wanted) {
    $text = Read-Pad
    if ($text -cne $wanted) {
        $script:problems += "row $row`: testpad holds $($text.Length) characters, not the $($wanted.Length) wanted"
    }
}

Write-Host 'row 36: Shift held while the words arrive'
Start-Testpad @()
Hold-Shift
$paste = Start-Program $drive @('paste', '--text', $words, '--for', '15')
Start-Sleep -Seconds 3
Send-Keys @('up:shift')
$lines = Wait-End $paste 20
if ((Count-Lines $lines 'Waiting\(KeysHeld\)') -ne 1) { $problems += 'row 36: it did not wait for Shift' }
Test-Arrived '36' $words

Write-Host 'row 37: quit while the words wait'
Start-Testpad @()
Hold-Shift
$null = Invoke-Drive @('paste', '--text', $words, '--finish-after', '2500', '--for', '10')
Send-Keys @('up:shift', 'wait:500', 'down:ctrl', 'tap:v', 'up:ctrl')
Test-Arrived '37' $words

foreach ($time in 100, 1000, 5000) {
    Write-Host "row 40: the clipboard held for $time ms"
    Start-Testpad @()
    $holder = Start-Program $drive @('clip-hold', '--ms', "$time")
    if (-not (Wait-Line $holder '^holding$' 5)) { Broke 'the clipboard could not be held' }
    $result = Invoke-Drive @('paste', '--text', $words, '--for', '15')
    $null = Wait-End $holder 10
    $text = Read-Pad
    if ($time -le 1000) { Test-Arrived '40' $words }
    elseif ($text -cne '' -and $text -cne $words) { $problems += 'row 40: pasted more than once, or in part' }
    if (@($result.Lines -match '^event: ').Count -eq 0) { $problems += 'row 40: nothing was said' }
}

Write-Host 'row 41: a very large picture on the clipboard'
Start-Testpad @()
$picture = [Drawing.Bitmap]::new(4000, 4000)
[Windows.Forms.Clipboard]::SetImage($picture)
$picture.Dispose()
$result = Invoke-Drive @('paste', '--text', $words, '--for', '30')
Test-Arrived '41' $words
$over = @($result.Lines -match 'Pasted\(.* at ')
if ($over.Count -ne 1) { $problems += 'row 41: the paste was not reported' }
else { Write-Host "  metric: paste_with_large_picture_ms $($over[0] -replace '.* at ', '')" }
Write-Host "  the picture is back: $([Windows.Forms.Clipboard]::ContainsImage())"

Write-Host 'row 42: a second sentence while the first waits'
Start-Testpad @()
Hold-Shift
$paste = Start-Program $drive @('paste', '--together', '--count', '2', '--gap', '1500', '--text', 'One.', '--text',
    'Two.', '--for', '15')
Start-Sleep -Seconds 3
Send-Keys @('up:shift')
$null = Wait-End $paste 20
Test-Arrived '42' 'One. Two.'

Write-Host 'row 43: another program comes to the front while the words wait'
Start-Testpad @()
Hold-Shift
$paste = Start-Program $drive @('paste', '--text', $words, '--for', '8')
Start-Sleep -Milliseconds 300
Start-Other
Send-Keys @('up:shift')
$lines = Wait-End $paste 15
if ((Count-Lines $lines 'Pasted\(|, Read\)') -ne 0) { $problems += 'row 43: something was typed into another program' }
if ((Read-Pad) -cne '') { $problems += 'row 43: testpad got words before it was asked' }
Send-Keys @('activate:DhvaniTestpad', 'down:ctrl', 'tap:v', 'up:ctrl')
Test-Arrived '43' $words

if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
Ok 'late words arrive once and in order, and never in another program'
