#requires -Version 7.0
# The probe: can this machine do at all what the other checks need? A hook and a hotkey of the driver's own hear a
# sent key, clipboard text it only promised is asked for, and typed and pasted text arrive in testpad. No code of
# Dhvani's is asked.
# Prove: another program is in front instead of testpad.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }

Build-Tools
Start-Testpad @()
if (Test-Breaking) { Start-Other }
$probe = Invoke-Drive @('probe')
$text = Read-Pad

$problems = @()
if ($probe.Code -ne 0) { $problems += "the probe ended with $($probe.Code): $($probe.Lines -join '; ')" }
if (-not $text.Contains('probe typed ')) { $problems += 'typed text did not arrive in testpad' }
if (-not $text.Contains('probe pasted')) { $problems += 'pasted text did not arrive in testpad' }
if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
Ok 'a hook and a hotkey hear sent keys, promised clipboard text is asked for, typed and pasted text arrive'
