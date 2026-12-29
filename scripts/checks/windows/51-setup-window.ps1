#requires -Version 7.0
# The setup window, on Windows itself (rows 58 to 60, 64 and 67 of plan/status/S6.md): the driver shows it on made-up
# state, the pointer and the keys work it, and its pages are pictured into target\windows-pictures.
# A person looks at the pictures. Not judged here: whether the pages look as drawn (design/screens/4 to 7), whether
# flicker or leftovers stay, and whether a focus ring is seen. Not covered: that a key picked from the list then works,
# and a real download: the driver only moves the bar.
# Prove: every row gets its input spoiled, and each of them must be caught.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

# What this check needs from another program's window. GetGUIThreadInfo says which button has the keyboard.
# https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo
# https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumchildwindows
# https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-gettext
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Inside {
    // Public throughout: Add-Type stops at a compiler's warning, and a private field nobody writes to earns one.
    [StructLayout(LayoutKind.Sequential)] public struct GuiInfo {
        public int Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public int Left, Top, Right, Bottom;
    }
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")]
    static extern IntPtr GetText(IntPtr window, uint message, IntPtr room, StringBuilder text);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiInfo info);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();

    public static IntPtr[] Children(IntPtr parent) {
        var found = new List<IntPtr>();
        EnumChildWindows(parent, (window, data) => { found.Add(window); return true; }, IntPtr.Zero);
        return found.ToArray();
    }
    public static string Text(IntPtr window) {
        var text = new StringBuilder(256);
        GetText(window, 0x000D, (IntPtr)256, text);
        return text.ToString();
    }
    // The window that has the keyboard in the thread that owns this one, or zero.
    public static IntPtr Focus(IntPtr window) {
        uint process;
        var info = new GuiInfo();
        info.Size = Marshal.SizeOf(typeof(GuiInfo));
        if (!GetGUIThreadInfo(GetWindowThreadProcessId(window, out process), ref info)) return IntPtr.Zero;
        return info.Focus;
    }
}
'@
# So that the rectangles read here are in the pixels the driver clicks in.
[void][Inside]::SetProcessDPIAware()

# The window is found by its class, which a running Dhvani has too.
if (Get-Process -Name Dhvani -ErrorAction SilentlyContinue) { Blocked 'a Dhvani runs already: quit it first' }
# Row 60 and row 67 open a Notepad and end it by force. Asked first, so that no row is left out half way.
if (Get-Process -Name notepad -ErrorAction SilentlyContinue) {
    Blocked 'a Notepad is open: close it, the check opens its own and ends it by force'
}
Build-Tools
$pictures = Join-Path $root 'target\windows-pictures'
New-Item -ItemType Directory -Force $pictures | Out-Null
# What went wrong, by row.
$rows = @{}
$shown = $null

function Add-Problem([string]$row, [string]$what) {
    if (-not $rows.ContainsKey($row)) { $rows[$row] = @() }
    $rows[$row] += "row $row`: $what"
}

# For what every row needs. Spoiled or not, its absence is no proof that a row notices anything.
function Stop-Missing([string]$what) {
    if (Test-Breaking) { Broke $what }
    Fail $what
}

function Stop-Setup {
    if ($script:shown -and -not $script:shown.Run.Process.HasExited) {
        Stop-Process -Id $script:shown.Run.Process.Id -Force -ErrorAction SilentlyContinue
        $null = $script:shown.Run.Process.WaitForExit(3000)
    }
}

# A new setup window, in front.
function Show-Setup([string[]]$flags) {
    Stop-Setup
    $run = Start-Program $script:drive (@('setup', '--for', '60') + $flags)
    if (-not (Wait-Line $run '^shown: setup ' 10)) { Stop-Missing 'the driver did not show the setup window' }
    $window = Wait-Window 'DhvaniSetup' 5
    if (-not $window) { Stop-Missing 'there is no setup window to be seen' }
    if ((Get-Front) -ne 'DhvaniSetup') { Send-Keys @('activate:DhvaniSetup', 'wait:500') }
    $script:shown = [pscustomobject]@{ Run = $run; Window = $window }
}

# The first button whose name matches and that can be used, or $null after `seconds`.
function Find-Button([string]$pattern, [double]$seconds) {
    $until = (Get-Date).AddSeconds($seconds)
    while ($true) {
        foreach ($button in [Inside]::Children($script:shown.Window)) {
            if ([Inside]::Text($button) -match $pattern -and [Inside]::IsWindowEnabled($button)) { return $button }
        }
        if ((Get-Date) -gt $until) { return $null }
        Start-Sleep -Milliseconds 100
    }
}

function Get-Names {
    return @([Inside]::Children($script:shown.Window) | ForEach-Object { [Inside]::Text($_) })
}

# A click with the pointer in the middle of a button.
function Invoke-Button([string]$pattern, [double]$seconds = 5) {
    $button = Find-Button $pattern $seconds
    if (-not $button) { Stop-Missing "there is no button like $pattern among: $((Get-Names) -join '; ')" }
    $rect = New-Object Desk+Rect
    [void][Desk]::GetWindowRect($button, [ref]$rect)
    $x = [int](($rect.Left + $rect.Right) / 2)
    $y = [int](($rect.Top + $rect.Bottom) / 2)
    Send-Keys @("click:$x,$y", 'wait:400')
}

# The name of the button that has the keyboard, or ''.
function Get-Focused {
    $focus = [Inside]::Focus($script:shown.Window)
    if ([Inside]::Children($script:shown.Window) -contains $focus) { return [Inside]::Text($focus) }
    return ''
}

# Tab until that button has the keyboard.
function Set-Focused([string]$pattern) {
    foreach ($press in 0..8) {
        if ((Get-Focused) -match $pattern) { return $true }
        Send-Keys @('tap:tab', 'wait:200')
    }
    return $false
}

function Get-Count([string]$pattern) {
    return @(@(Read-Lines $script:shown.Run) -match $pattern).Count
}

function Test-Told([string]$row, [string]$pattern, [string]$what) {
    if (-not (Wait-Line $script:shown.Run $pattern 5)) { Add-Problem $row $what }
}

function Save-Page([string]$name) {
    Start-Sleep -Milliseconds 300
    $rect = New-Object Desk+Rect
    [void][Desk]::GetWindowRect($script:shown.Window, [ref]$rect)
    $bitmap = [Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
    $graphics.Dispose()
    $bitmap.Save((Join-Path $pictures "$name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}

# ---- 58: the three steps with the mouse ----------------------------------------------------------------------
Write-Host 'row 58: the three steps with the mouse'
Show-Setup @()
Save-Page 'setup-1-languages'
Invoke-Button '^English,'
Test-Told '58' '^event: Setup\(Tick\(.*, false\)\)' 'a click on a ticked language did not untick it'
Invoke-Button '^English,'
Test-Told '58' '^event: Setup\(Tick\(.*, true\)\)' 'a second click did not tick it again'
Invoke-Button '^Download '
Test-Told '58' '^event: Setup\(Download\)' 'Download was not told'
Save-Page 'setup-2-downloading'
Invoke-Button '^Start Now$' 15
Test-Told '58' '^event: Setup\(StartNow\)' 'Start Now was not told'
if (-not (Find-Button '^Continue$' 5)) { Stop-Missing 'the second step did not come' }
Save-Page 'setup-3-first-words'
Invoke-Button '^Continue$'
Test-Told '58' '^event: Setup\(Continue\)' 'Continue was not told'
if (-not (Find-Button '^Done$' 5)) { Stop-Missing 'the third step did not come' }
Save-Page 'setup-4-pasting'
# Spoiled: the last button is left alone.
if (-not (Test-Breaking)) { Invoke-Button '^Done$' }
Test-Told '58' '^event: Setup\(Done\)' 'Done was not told'

# ---- 59: the keyboard ----------------------------------------------------------------------------------------
Write-Host 'row 59: Tab, Shift+Tab, Space, Esc'
Show-Setup @('--step', 'pasting')
if (-not (Set-Focused '^Done$')) { Add-Problem '59' 'Tab did not reach Done' }
Send-Keys @('down:shift', 'tap:tab', 'up:shift', 'wait:300')
if ((Get-Focused) -notmatch '^Put back') { Add-Problem '59' 'Shift+Tab did not go back to the box' }
Save-Page 'setup-focus'
Send-Keys @('tap:space', 'wait:500')
Test-Told '59' '^event: Setup\(PutBackClipboard\(false\)\)' 'Space did not untick the box'
Send-Keys @('tap:tab', 'wait:300')
if ((Get-Focused) -notmatch '^Done$') { Add-Problem '59' 'Tab did not go on to Done' }
Send-Keys @('tap:esc', 'wait:500')
Test-Told '59' '^event: Setup\(Closed\)' 'Esc did not close the window'
if ([Desk]::IsWindowVisible($shown.Window)) { Add-Problem '59' 'the window can still be seen after Esc' }

Write-Host 'row 59: Enter held down'
Show-Setup @('--step', 'first-words')
if (-not (Set-Focused '^Continue$')) { Add-Problem '59' 'Tab did not reach Continue' }
# A held key sends "down" again and again with no "up" between.
Send-Keys @('down:enter', 'wait:300', 'down:enter', 'wait:300', 'down:enter', 'wait:300', 'up:enter')
# Spoiled: the key is let go and pressed once more, which does go on.
if (Test-Breaking) { Send-Keys @('wait:300', 'tap:enter') }
Start-Sleep -Seconds 1
if ((Get-Count '^event: Setup\(Continue\)') -ne 1 -or (Get-Count '^event: Setup\(Done\)') -ne 0) {
    Add-Problem '59' 'a held Enter did not go on by exactly one step'
}

# ---- 64: choose another key ----------------------------------------------------------------------------------
Write-Host 'row 64: choose another key, Back, pick one'
Show-Setup @('--step', 'first-words')
Invoke-Button '^Choose another key$'
if (-not (Find-Button '^Back$' 5)) { Stop-Missing 'the list of keys did not open' }
if (@(Get-Names | Where-Object { $_ -ne 'Back' }).Count -lt 4) { Add-Problem '64' 'fewer than four keys are offered' }
Save-Page 'setup-choose-key'
Invoke-Button '^Back$'
if (-not (Find-Button '^Continue$' 5) -or (Get-Names) -contains 'Back') { Add-Problem '64' 'Back did not close the list' }
Invoke-Button '^Choose another key$'
if (-not (Find-Button '^Back$' 5)) { Stop-Missing 'the list of keys did not open again' }
$first = @(Get-Names | Where-Object { $_ -ne 'Back' })[0]
# Spoiled: Back is pressed in place of a key.
$wanted = if (Test-Breaking) { 'Back' } else { $first }
Invoke-Button ('^' + [regex]::Escape($wanted) + '$')
Test-Told '64' '^event: Setup\(UseHotkey\(' 'picking a key was not told'
if ((Get-Names) -contains 'Back') { Add-Problem '64' 'the list stayed open' }

# ---- 60: away and back ---------------------------------------------------------------------------------------
Write-Host 'row 60: Alt+Tab away and back, then Tab'
Show-Setup @('--step', 'pasting')
if (-not (Set-Focused '^Done$')) { Add-Problem '60' 'Tab did not reach Done' }
Start-Other
# Spoiled: nothing brings the window back.
if (-not (Test-Breaking)) { Send-Keys @('down:alt', 'tap:tab', 'wait:300', 'up:alt', 'wait:700') }
if ((Get-Front) -ne 'DhvaniSetup') { Add-Problem '60' 'Alt+Tab did not bring the window back' }
Send-Keys @('tap:tab', 'wait:300')
if (-not (Get-Focused)) { Add-Problem '60' 'no button has the keyboard after Tab' }

# ---- 67: another program while the download moves ------------------------------------------------------------
Write-Host 'row 67: another program in front while the download moves'
Show-Setup @('--download')
Start-Other
if ((Get-Front) -ne 'Notepad') { Stop-Missing 'Notepad did not come to the front' }
# Past half way, where Start Now comes to life and the buttons are made anew.
if (-not (Wait-Line $shown.Run '^download: (5|6|7|8|9)\d$' 15)) { Add-Problem '67' 'the download did not move' }
Start-Sleep -Milliseconds 500
# Spoiled: the window is brought to the front.
if (Test-Breaking) { Send-Keys @('activate:DhvaniSetup', 'wait:500') }
if ((Get-Front) -ne 'Notepad') { Add-Problem '67' 'the window took the focus while the download moved' }
Stop-Setup

# ---- the verdict ---------------------------------------------------------------------------------------------
$found = @($rows.Keys | Sort-Object | ForEach-Object { $rows[$_] })
if (Test-Breaking) {
    $missed = @('58', '59', '60', '64', '67' | Where-Object { -not $rows.ContainsKey($_) })
    if ($missed.Count -gt 0) {
        Complete-Check 0 "prove: the spoil of row $($missed -join ', ') was not caught. $($found -join ' | ')"
    }
}
if ($found.Count -gt 0) { Fail ($found -join ' | ') }
Ok 'the setup window followed the mouse and the keys; its pictures are for a person to look at'
