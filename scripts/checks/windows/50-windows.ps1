#requires -Version 7.0
# The pill, on Windows itself (rows 51, 52, 54 and 55 of plan/status/S6.md): each state is drawn and pictured into
# target\windows-pictures, over testpad maximised and over testpad without a border on the whole screen, the focus
# stays in testpad, and a click where the pill is reaches the window beneath.
# A person looks at the pictures: whether they are right, and whether the Telugu and Hindi names have their letters,
# is not judged here. Not covered: row 56, the leaves standing still when animations are off, which would mean
# changing a setting of the machine.
# The setup window is check 51.
# Prove: another program comes to the front while the pill shows.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

Build-Tools
$pictures = Join-Path $root 'target\windows-pictures'
New-Item -ItemType Directory -Force $pictures | Out-Null
Start-Testpad @()
[void][Desk]::ShowWindow([Desk]::FindWindow('DhvaniTestpad', [NullString]::Value), 3)
Start-Sleep -Seconds 1
$problems = @()

function Get-Screen {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [Drawing.Bitmap]::new($area.Width, $area.Height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $graphics.Dispose()
    return $bitmap
}

# How many of every second pixel differ inside the rectangle.
function Get-Difference($one, $two, $rect) {
    $count = 0
    for ($y = [Math]::Max(0, $rect.Top); $y -lt [Math]::Min($one.Height, $rect.Bottom); $y += 2) {
        for ($x = [Math]::Max(0, $rect.Left); $x -lt [Math]::Min($one.Width, $rect.Right); $x += 2) {
            if ($one.GetPixel($x, $y) -ne $two.GetPixel($x, $y)) { $count++ }
        }
    }
    return $count
}

$states = 'starting', 'listening', 'hands-free', 'ending-soon', 'writing', 'done', 'cancelled', 'nothing-heard',
    'press-to-paste', 'earlier-replaced', 'downloading', 'mic-denied', 'mic-lost', 'problem'
$spoiled = $false
foreach ($state in $states) {
    Write-Host "rows 51 and 55: $state"
    $before = Get-Screen
    $pill = Start-Program $drive @('pill', $state, '--for', '4')
    if (-not (Wait-Line $pill '^shown: ' 8)) { $problems += "$state`: the pill did not show"; continue }
    if ((Test-Breaking) -and -not $spoiled) { Start-Other; $spoiled = $true }
    Start-Sleep -Milliseconds 700
    $window = Wait-Window 'DhvaniPill' 2
    if (-not $window) { $problems += "$state`: there is no pill window to be seen" }
    else {
        $rect = New-Object Desk+Rect
        [void][Desk]::GetWindowRect($window, [ref]$rect)
        $after = Get-Screen
        $after.Save((Join-Path $pictures "pill-$state.png"), [Drawing.Imaging.ImageFormat]::Png)
        if ((Get-Difference $before $after $rect) -lt 20) { $problems += "$state`: nothing was drawn where the pill is" }
        $after.Dispose()
        if ($state -eq 'listening') {
            Write-Host 'row 52: a click through the pill'
            $x = [int](($rect.Left + $rect.Right) / 2)
            $y = [int](($rect.Top + $rect.Bottom) / 2)
            Send-Keys @("click:$x,$y", 'wait:200', 'type:clicked')
            if (-not (Read-Pad).Contains('clicked')) { $problems += 'row 52: the click did not reach the window beneath' }
        }
    }
    $front = Get-Front
    if ($front -ne 'DhvaniTestpad') { $problems += "row 52, $state`: the window in front is $front" }
    $before.Dispose()
    $null = Wait-End $pill 10
}

$pill = Start-Program $drive @('pill', 'hidden', '--for', '2')
Start-Sleep -Seconds 1
if (Wait-Window 'DhvaniPill' 0) { $problems += 'hidden: the pill can be seen' }
$null = Wait-End $pill 10

Write-Host 'row 54: over a window without a border on the whole screen'
$padWindow = [Desk]::FindWindow('DhvaniTestpad', [NullString]::Value)
$area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
# Our own test window loses its frame and covers the screen: WS_POPUP and WS_VISIBLE for GWL_STYLE, then
# SWP_FRAMECHANGED and SWP_SHOWWINDOW.
# https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowlongptrw
# https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos
[void][Desk]::SetWindowLongPtr($padWindow, -16, [IntPtr][long]2415919104)
[void][Desk]::SetWindowPos($padWindow, [IntPtr]::Zero, 0, 0, $area.Width, $area.Height, 0x60)
Start-Sleep -Seconds 1
$covered = New-Object Desk+Rect
[void][Desk]::GetWindowRect($padWindow, [ref]$covered)
if ($covered.Left -ne 0 -or $covered.Top -ne 0 -or $covered.Right -ne $area.Width -or $covered.Bottom -ne $area.Height) {
    $problems += 'row 54: the test window does not cover the whole screen'
}
$before = Get-Screen
$pill = Start-Program $drive @('pill', 'listening', '--for', '4')
if (-not (Wait-Line $pill '^shown: ' 8)) { $problems += 'row 54: the pill did not show' }
else {
    Start-Sleep -Milliseconds 700
    $window = Wait-Window 'DhvaniPill' 2
    if (-not $window) { $problems += 'row 54: there is no pill window to be seen' }
    else {
        $rect = New-Object Desk+Rect
        [void][Desk]::GetWindowRect($window, [ref]$rect)
        $after = Get-Screen
        $after.Save((Join-Path $pictures 'pill-full-screen.png'), [Drawing.Imaging.ImageFormat]::Png)
        if ((Get-Difference $before $after $rect) -lt 20) { $problems += 'row 54: the pill is not on top' }
        $after.Dispose()
    }
    $front = Get-Front
    if ($front -ne 'DhvaniTestpad') { $problems += "row 54: the window in front is $front" }
}
$before.Dispose()
$null = Wait-End $pill 10

if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
Ok 'each state of the pill was drawn on top, left the focus alone and let a click through; the pictures are for a person'
