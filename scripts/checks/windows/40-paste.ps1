#requires -Version 7.0
# Pasting, on Windows itself (rows 23 testpad, 24, 27, 31 to 34, 38 and 39 of plan/status/S6.md): the words arrive
# once, what was copied before comes back, and 50 of 50.
# Not covered: other programs than testpad, a picture from the Snipping Tool, clipboard history (Win+V).
# Prove: testpad refuses every paste.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }
Add-Type -AssemblyName System.Windows.Forms

Build-Tools
$problems = @()
# Telugu and Hindi, built from numbers so that this file stays plain ASCII.
$telugu = -join [char[]](0x0C24, 0x0C46, 0x0C32, 0x0C41, 0x0C17, 0x0C41)
$hindi = -join [char[]](0x0939, 0x093F, 0x0928, 0x094D, 0x0926, 0x0940)
$words = "Check one $telugu $hindi."

function New-Pad([string[]]$flags) {
    if (Test-Breaking) { $flags = @($flags) + '--refuse-paste' }
    Start-Testpad $flags
}

function Test-Arrived([string]$row, [string]$wanted) {
    $text = Read-Pad
    if ($text -cne $wanted) {
        $script:problems += "row $row`: testpad holds $($text.Length) characters, not the $($wanted.Length) wanted"
    }
}

function Test-Clipboard([string]$row, [string]$wanted) {
    $now = Get-Clipboard -Raw
    if ($now -cne $wanted) { $script:problems += "row $row`: the clipboard does not hold what it should" }
}

Write-Host 'rows 23 and 24: the words once, the old clipboard back'
New-Pad @()
Set-Clipboard -Value 'copied before'
$result = Invoke-Drive @('paste', '--text', $words, '--for', '20')
Test-Arrived '23' $words
Test-Clipboard '24' 'copied before'

Write-Host 'row 27: copied files'
New-Pad @()
$files = [Collections.Specialized.StringCollection]::new()
foreach ($name in 'one.txt', 'two.txt') {
    $file = Join-Path $tmp $name
    Set-Content $file $name
    [void]$files.Add($file)
}
[Windows.Forms.Clipboard]::SetFileDropList($files)
$null = Invoke-Drive @('paste', '--text', $words, '--for', '20')
Test-Arrived '27' $words
if ([Windows.Forms.Clipboard]::GetFileDropList().Count -ne 2) { $problems += 'row 27: the two copied files are gone' }

Write-Host 'row 31: something else is copied right after the paste'
New-Pad @()
Set-Clipboard -Value 'copied before'
$paste = Start-Program $drive @('paste', '--text', $words, '--for', '20', '--stay', '2000')
if (Wait-Line $paste 'Inserted\(1, Read\)' 15) { Set-Clipboard -Value 'copied since' }
else { $problems += 'row 31: the text was never read' }
$null = Wait-End $paste 30
Test-Clipboard '31' 'copied since'

Write-Host 'row 32: two dictations into a slow program'
New-Pad @('--slow-paste', '700')
$null = Invoke-Drive @('paste', '--together', '--count', '2', '--gap', '50', '--text', 'First.', '--text', 'Second.',
    '--for', '30')
$text = Read-Pad
if ($text -cne 'First.Second.' -and $text -cne 'First. Second.') {
    $problems += 'row 32: not both sentences, once each, in order'
}

Write-Host 'row 33: fifty in a row'
New-Pad @()
$result = Invoke-Drive @('paste', '--count', '50', '--gap', '50', '--for', '200')
if (@($result.Lines -match '^pasted: 50 of 50$').Count -ne 1) { $problems += 'row 33: not 50 of 50 pasted' }
$fifty = -join (1..50 | ForEach-Object { "Made-up words number $_." })
Test-Arrived '33' $fifty

Write-Host 'row 34: the desktop is in front'
New-Pad @()
$shell = New-Object -ComObject Shell.Application
$shell.MinimizeAll()
Start-Sleep -Seconds 1
$paste = Start-Program $drive @('paste', '--text', $words, '--for', '12')
if (-not (Wait-Line $paste 'Waiting\(' 8)) { $problems += 'row 34: nothing said that the words wait' }
$window = [Desk]::FindWindow('DhvaniTestpad', [NullString]::Value)
[void][Desk]::ShowWindow($window, 9)
Send-Keys @('activate:DhvaniTestpad', 'wait:300', 'down:ctrl', 'tap:v', 'up:ctrl')
$null = Wait-End $paste 20
Test-Arrived '34' $words

Write-Host 'row 38: copy the last text'
New-Pad @()
Set-Clipboard -Value 'copied before'
$copy = Start-Program $drive @('paste', '--copy', '--text', $words, '--stay', '4000')
if (-not (Wait-Line $copy '^copied$' 10)) { Broke 'the driver did not copy' }
Start-Sleep -Milliseconds 500
Send-Keys @('activate:DhvaniTestpad', 'down:ctrl', 'tap:v', 'up:ctrl')
$null = Wait-End $copy 15
Test-Arrived '38' $words

Write-Host 'row 39: nothing is put back'
New-Pad @()
Set-Clipboard -Value 'copied before'
$null = Invoke-Drive @('paste', '--no-restore', '--text', $words, '--for', '20')
Test-Arrived '39' $words
Test-Clipboard '39' $words

if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
Ok 'the words arrive once, 50 of 50, and the clipboard is as it should be afterwards'
