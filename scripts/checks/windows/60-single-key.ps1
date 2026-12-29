#requires -Version 7.0
# One key, on Windows itself (rows 10 to 12, 14 and Esc of row 15 of plan/status/S6.md), in two halves.
# Not covered: that Ctrl+C still copies (row 10), that no Start menu or menu bar opens (rows 11, 12), that the
# letter or shortcut still works (row 14), and that the app in front gets no Esc (row 15).
# The driver half needs the cargo feature `injected-keys`, which lets the hook take keys a program sends; without
# it this half is blocked. The shipped half: the Dhvani.exe that is handed out does not have it, so a sent key
# shows nothing. That half needs the zip.
# Prove: each half gets the other's program, and both must be caught. Without the feature the shipped half gets the
# driver showing the pill, which is what a program that took the key would do.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }

Build-Tools
$problems = @()
$blocked = @()
# The halves that ran with their input spoiled, and how many of them noticed.
$spoiled = 0
$caught = 0
$has = [bool](Select-String -Path (Join-Path $root 'crates\platform\Cargo.toml') -Pattern '^injected-keys' -Quiet)
$switched = $null
if ($has) {
    Push-Location $root
    try {
        $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
        $place = Join-Path $metadata.target_directory 'injected'
        cargo build --locked -p dhvani-platform --example drive_windows --features injected-keys --target-dir $place |
            Out-Host
        if ($LASTEXITCODE -ne 0) { Broke 'the driver with injected-keys does not build' }
    }
    finally { Pop-Location }
    $switched = Join-Path $place 'debug\examples\drive_windows.exe'
}

# ---- the shipped program -------------------------------------------------------------------------------------
$folder = Expand-Shipped
if (-not $folder) { $blocked += 'the shipped half: there is no zip' }
elseif (Get-Process -Name Dhvani -ErrorAction SilentlyContinue) { $blocked += 'the shipped half: a Dhvani runs already' }
else {
    Write-Host 'the shipped program and a sent Right Ctrl'
    $settings = Join-Path $env:APPDATA 'Dhvani\config.toml'
    $kept = if (Test-Path $settings) { [IO.File]::ReadAllBytes($settings) } else { $null }
    $dhvani = $null
    $before = $problems.Count
    try {
        New-Item -ItemType Directory -Force (Split-Path $settings) | Out-Null
        Set-Content -Path $settings -Value 'hotkey = "RightControl"'
        $seen = $false
        if (Test-Breaking) {
            $other = if ($switched) {
                Start-Program $switched @('keys', '--chord', 'RightControl', '--for', '6')
            }
            else { Start-Program $drive @('pill', 'listening', '--for', '6') }
        }
        else {
            $dhvani = Start-Dhvani (Join-Path $folder 'Dhvani.exe')
            Start-Sleep -Seconds 6
            if ($dhvani.HasExited) { $problems += 'the shipped program ended by itself' }
        }
        Start-Sleep -Seconds 1
        Send-Keys @('down:rctrl')
        foreach ($moment in 1..10) {
            if (Wait-Window 'DhvaniPill' 0) { $seen = $true }
            Start-Sleep -Milliseconds 200
        }
        Send-Keys @('up:rctrl')
        if ((Test-Breaking) -and $switched) { $seen = @(@(Wait-End $other 10) -match '^event: KeyDown').Count -gt 0 }
        if ($seen) { $problems += 'the shipped program answered a key that a program sent' }
    }
    finally {
        # It must not answer in the other half, nor write its settings again.
        if ($dhvani -and -not $dhvani.HasExited) {
            Stop-Process -Id $dhvani.Id -Force -ErrorAction SilentlyContinue
            $null = $dhvani.WaitForExit(5000)
        }
        if ($null -eq $kept) { Remove-Item $settings -ErrorAction SilentlyContinue }
        else { [IO.File]::WriteAllBytes($settings, $kept) }
    }
    if (Test-Breaking) {
        $spoiled++
        if ($problems.Count -gt $before) { $caught++ }
    }
}

# ---- the driver with the switch ------------------------------------------------------------------------------
if (-not $switched) { $blocked += 'the driver half: there is no injected-keys feature yet' }
else {
    Start-Testpad @()
    $before = $problems.Count
    $program = $switched
    if ((Test-Breaking) -and $folder) { $program = Join-Path $folder 'Dhvani.exe' }

    # The events of one run in which `steps` are sent.
    function Get-Events([string]$chord, [string[]]$steps, [string[]]$flags = @()) {
        $keys = Start-Program $program (@('keys', '--chord', $chord, '--for', '5') + $flags)
        if (-not (Wait-Line $keys '^ready$' 8)) {
            $script:problems += "$chord`: the program with the switch did not bind it"
            $null = Wait-End $keys 1
            return @()
        }
        Send-Keys $steps
        return @(@(Wait-End $keys 10) -match '^event: ')
    }
    function Test-OnePress([string]$row, $events) {
        if (@(@($events) -match 'KeyDown').Count -ne 1 -or @(@($events) -match 'KeyUp').Count -ne 1) {
            $script:problems += "row $row`: not one press and one release"
        }
    }

    Write-Host 'row 10: Right Ctrl, then Left Ctrl'
    Test-OnePress '10' (Get-Events 'RightControl' @('down:rctrl', 'wait:1000', 'up:rctrl'))
    if (@(Get-Events 'RightControl' @('down:ctrl', 'wait:500', 'up:ctrl')).Count -ne 0) {
        $problems += 'row 10: Left Ctrl was taken for Right Ctrl'
    }
    Write-Host 'row 11: Ctrl+Win, either key let go first'
    Test-OnePress '11' (Get-Events 'Ctrl+Meta' @('down:ctrl', 'down:win', 'wait:1000', 'up:win', 'up:ctrl'))
    Test-OnePress '11' (Get-Events 'Ctrl+Meta' @('down:ctrl', 'down:win', 'wait:1000', 'up:ctrl', 'up:win'))
    Write-Host 'row 12: Right Alt'
    Test-OnePress '12' (Get-Events 'RightAlt' @('down:ralt', 'wait:1000', 'up:ralt'))
    Write-Host 'row 14: a letter while the key is held'
    $events = Get-Events 'RightControl' @('down:rctrl', 'wait:300', 'tap:a', 'wait:300', 'up:rctrl')
    if (@(@($events) -match 'Typed').Count -ne 1) { $problems += 'row 14: typing while the key is held was not told once' }
    Write-Host 'row 15: Esc with the key held, and with nothing held, as in hands-free'
    $events = Get-Events 'RightControl' @('down:rctrl', 'wait:300', 'tap:esc', 'wait:300', 'up:rctrl') @('--cancel')
    if (@(@($events) -match '^event: Cancel').Count -ne 1) { $problems += 'row 15: Esc with the key held did not cancel once' }
    $events = Get-Events 'RightControl' @('tap:esc') @('--hands-free')
    if (@(@($events) -match '^event: Cancel').Count -ne 1) { $problems += 'row 15: Esc in hands-free did not cancel once' }
    if (Test-Breaking) {
        if (-not $folder) { $blocked += 'the driver half cannot be spoiled without the zip' }
        else {
            $spoiled++
            if ($problems.Count -gt $before) { $caught++ }
        }
    }
}

if (Test-Breaking) {
    if ($caught -lt $spoiled) {
        Complete-Check 0 "prove: only $caught of $spoiled spoiled halves were caught: $($problems -join ' | ')"
    }
    if ($spoiled -lt 2) { Blocked "only $spoiled of 2 halves could be spoiled: $($blocked -join '; ')" }
}
if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
if ($blocked.Count -gt 0) { Blocked ($blocked -join '; ') }
Ok 'one key is heard when the switch lets a sent one in, and the shipped program takes none'
