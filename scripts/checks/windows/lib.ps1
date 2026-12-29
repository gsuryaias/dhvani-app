# Shared by the Windows checks. Dot-source it; it only defines things and makes a temporary folder.
#
# A check ends in exactly one of these ways, as the checks for the Mac do (../lib.sh):
#   Ok "..."       exit 0    passed
#   Fail "..."     exit 1    the thing under test is wrong
#   Blocked "..."  exit 77   it could not run
#   Broke "..."    exit 2    the check itself broke
# With BREAK set (verify-windows.ps1 -Break) a check spoils its own input, and must then end with Fail.
#
# These checks open windows, move the pointer, press keys and change the clipboard: run them on a machine that is
# there for it, such as the workflow's, never on a PC somebody is using.
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$script:root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$script:tmp = Join-Path ([IO.Path]::GetTempPath()) ('dhvani-check-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $script:tmp | Out-Null
$script:processes = New-Object System.Collections.ArrayList
$script:pad = $null
$script:drive = $null
$script:testpad = $null
$script:padText = $null
$script:notepads = @()

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Desk {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")]
    public static extern IntPtr SetWindowLongPtr(IntPtr window, int index, IntPtr value);
    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int wide, int high, uint flags);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint count);
}
'@

# ---- ending a check ------------------------------------------------------------------------------------------

function Stop-Everything {
    foreach ($process in $script:processes) {
        if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue }
    }
    # Only the Notepad that Start-Other opened: it opens none when one was open already.
    foreach ($id in $script:notepads) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    # No key may stay down for whoever comes next.
    if ($script:drive -and (Test-Path $script:drive)) {
        & $script:drive send up:ctrl up:rctrl up:alt up:ralt up:shift up:win up:space 2>&1 | Out-Null
    }
    Remove-Item -Recurse -Force $script:tmp -ErrorAction SilentlyContinue
}

function Complete-Check([int]$code, [string]$line) {
    Stop-Everything
    # One line: the runner reads the verdict from the last one.
    Write-Host ($line -replace '\s*[\r\n]+\s*', ' ')
    exit $code
}
function Ok([string]$why) { Complete-Check 0 "ok: $why" }
function Fail([string]$why) { Complete-Check 1 "fail: $why" }
function Blocked([string]$why) { Complete-Check 77 "blocked: $why" }
function Broke([string]$why) { Complete-Check 2 "error: $why" }
function Test-Breaking { return [bool]$env:BREAK }

# ---- programs ------------------------------------------------------------------------------------------------

# The test window and the driver, built as the checkout is.
function Build-Tools {
    Push-Location $script:root
    try {
        cargo build --locked -p dhvani-testpad | Out-Host
        if ($LASTEXITCODE -ne 0) { Broke 'testpad does not build' }
        cargo build --locked -p dhvani-platform --example drive_windows | Out-Host
        if ($LASTEXITCODE -ne 0) { Broke 'drive_windows does not build' }
        $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0) { Broke 'cargo could not describe the project' }
    }
    finally { Pop-Location }
    $script:pad = Join-Path $metadata.target_directory 'debug\dhvani-testpad.exe'
    $script:drive = Join-Path $metadata.target_directory 'debug\examples\drive_windows.exe'
}

# Start-Process joins its arguments with spaces and quotes nothing.
function Join-Arguments([string[]]$list) {
    $quoted = foreach ($item in $list) {
        if ($item -eq '' -or $item -match '[\s"]') { '"' + ($item -replace '"', '\"') + '"' } else { $item }
    }
    return ($quoted -join ' ')
}

# Starts a program that runs beside the check, with what it prints in a file. No new console window, which would
# take the focus.
function Start-Program([string]$program, [string[]]$arguments) {
    $out = Join-Path $script:tmp ([guid]::NewGuid().ToString('N') + '.out')
    $parameters = @{
        FilePath = $program; PassThru = $true; NoNewWindow = $true
        RedirectStandardOutput = $out; RedirectStandardError = "$out.err"
    }
    if ($arguments) { $parameters.ArgumentList = Join-Arguments $arguments }
    $process = Start-Process @parameters
    # Without this the exit code cannot be read later.
    $null = $process.Handle
    [void]$script:processes.Add($process)
    return [pscustomobject]@{ Process = $process; Out = $out }
}

function Read-Lines($started) {
    if (Test-Path $started.Out) { return @(Get-Content $started.Out -Encoding utf8) }
    return @()
}

# The first line that matches, or $null after `seconds`, or once the program has ended without it.
function Wait-Line($started, [string]$pattern, [double]$seconds) {
    $until = (Get-Date).AddSeconds($seconds)
    while ($true) {
        $ended = $started.Process.HasExited
        $found = @(Read-Lines $started) -match $pattern
        if (@($found).Count -gt 0) { return @($found)[0] }
        if ($ended -or (Get-Date) -gt $until) { return $null }
        Start-Sleep -Milliseconds 100
    }
}

# Waits for it to end, ends it if it does not, and gives what it printed.
function Wait-End($started, [int]$seconds) {
    if (-not $started.Process.WaitForExit($seconds * 1000)) {
        Stop-Process -Id $started.Process.Id -Force -ErrorAction SilentlyContinue
        Write-Host "  it did not end within $seconds s"
    }
    $lines = @(Read-Lines $started)
    foreach ($line in $lines) { Write-Host "  $line" }
    return $lines
}

# ---- the driver ----------------------------------------------------------------------------------------------

# Runs the driver to its end.
function Invoke-Drive([string[]]$arguments) {
    $lines = @(& $script:drive @arguments 2>&1 | ForEach-Object { "$_" })
    $code = $LASTEXITCODE
    foreach ($line in $lines) { Write-Host "  $line" }
    return [pscustomobject]@{ Code = $code; Lines = $lines }
}

function Send-Keys([string[]]$steps) {
    $result = Invoke-Drive (@('send') + $steps)
    if ($result.Code -ne 0) { Broke "keys could not be sent: $($result.Lines -join '; ')" }
}

function Get-Front {
    $result = Invoke-Drive @('front')
    $line = @($result.Lines -match '^front: ')
    if ($line.Count -eq 0) { Broke 'the driver did not say which window is in front' }
    return $line[0].Substring(7)
}

# Another program in front, for the checks that want one, and to spoil others: Notepad, on an empty file of the
# check's own. It is ended by force afterwards, so none is opened while somebody's Notepad is open. The file is
# named so that a Notepad that brings old tabs back has the check's own in front.
function Start-Other {
    if ($script:notepads.Count -eq 0) {
        if (Get-Process -Name notepad -ErrorAction SilentlyContinue) {
            Blocked 'a Notepad is open: close it, the check opens its own and ends it by force'
        }
        $file = Join-Path $script:tmp 'other.txt'
        $null = New-Item -ItemType File -Path $file -Force
        Start-Process notepad -ArgumentList (Join-Arguments @($file))
        Start-Sleep -Seconds 2
        # None ran before, so each that runs now is this one.
        $script:notepads = @(Get-Process -Name notepad -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
    }
    # Windows does not let every new program to the front by itself.
    Send-Keys @('activate:Notepad', 'wait:500')
}

# ---- testpad -------------------------------------------------------------------------------------------------

function Stop-Testpad {
    if ($script:testpad -and -not $script:testpad.Process.HasExited) {
        Stop-Process -Id $script:testpad.Process.Id -Force -ErrorAction SilentlyContinue
        $null = $script:testpad.Process.WaitForExit(3000)
    }
}

# A new, empty test window in front.
function Start-Testpad([string[]]$flags) {
    Stop-Testpad
    $script:padText = Join-Path $script:tmp ('pad-' + [guid]::NewGuid().ToString('N') + '.txt')
    $arguments = @('--out', $script:padText, '--quit-after', '300')
    if ($flags) { $arguments += $flags }
    $script:testpad = Start-Program $script:pad $arguments
    if (-not (Wait-Line $script:testpad '^ready pid=' 10)) {
        Blocked 'testpad did not come to the front: there is no desktop, or another window holds it'
    }
}

# What the text box holds now.
function Read-Pad {
    Start-Sleep -Milliseconds 300
    if (-not (Test-Path $script:padText)) { return '' }
    for ($attempt = 1; ; $attempt++) {
        try { return [IO.File]::ReadAllText($script:padText, [Text.Encoding]::UTF8) }
        catch [IO.IOException] {
            if ($attempt -ge 20) { throw }
            Start-Sleep -Milliseconds 50
        }
    }
}

# ---- the program that is handed out --------------------------------------------------------------------------

function Get-Zip {
    $zip = Get-ChildItem (Join-Path $script:root 'target\package\Dhvani-*-windows-msvc.zip') -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime | Select-Object -Last 1
    if ($zip) { return $zip.FullName }
    return $null
}

# Unpacks the zip and gives the folder with Dhvani.exe, or $null when there is no zip.
function Expand-Shipped {
    $zip = Get-Zip
    if (-not $zip) { return $null }
    $folder = Join-Path $script:tmp 'shipped'
    Expand-Archive -Path $zip -DestinationPath $folder -Force
    return (Join-Path $folder 'Dhvani')
}

function Start-Dhvani([string]$program) {
    $process = Start-Process $program -PassThru
    $null = $process.Handle
    [void]$script:processes.Add($process)
    return $process
}

# The window of this class once it can be seen, or $null after `seconds`.
function Wait-Window([string]$class, [double]$seconds) {
    $until = (Get-Date).AddSeconds($seconds)
    while ($true) {
        $window = [Desk]::FindWindow($class, [NullString]::Value)
        if ($window -ne [IntPtr]::Zero -and [Desk]::IsWindowVisible($window)) { return $window }
        if ((Get-Date) -gt $until) { return $null }
        Start-Sleep -Milliseconds 100
    }
}
