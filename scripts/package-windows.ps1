# Builds Dhvani for Windows and puts it in a zip, under target\package. Run it on Windows:
#
#   powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
#
# The zip holds Dhvani.exe, LICENSE.txt, THIRD-PARTY.md, CHANGELOG.md and READ ME FIRST.txt.
#
# It needs the Rust toolchain, the Visual Studio C++ build tools and the Windows SDK. The program is not signed, so
# Windows warns or blocks it; READ ME FIRST.txt says so. The speech models are not in the zip: Dhvani downloads
# them. The read-me names the commit the program was built from, so uncommitted changes end the script, and the
# source archive passed on beside the zip must be made from the same commit (scripts/package-mac.sh makes it).
[CmdletBinding()]
param(
    [string]$Target = 'x86_64-pc-windows-msvc'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $root 'assets\windows\dhvani.manifest'
$flags = $env:RUSTFLAGS

# The commit the program is built from. The source archive has no .git and names it in COMMIT.txt instead.
function Get-Commit {
    if (Test-Path (Join-Path $root '.git')) {
        $changed = git status --porcelain
        if ($LASTEXITCODE -ne 0) { throw "git could not say whether anything is uncommitted (exit code $LASTEXITCODE)" }
        if ($changed) { throw 'there are uncommitted changes: the read-me names a commit, so commit them first' }
        $head = git rev-parse HEAD
        if ($LASTEXITCODE -ne 0) { throw "git could not name the commit (exit code $LASTEXITCODE)" }
        return "$head".Trim()
    }
    $file = Join-Path $root 'COMMIT.txt'
    if (-not (Test-Path $file)) { throw 'this is neither a git checkout nor the source archive with COMMIT.txt' }
    return (Get-Content $file -TotalCount 1).Trim()
}

# rc.exe, which comes with the Windows SDK and is on no PATH outside a developer prompt. The newest one.
function Get-ResourceCompiler {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = Get-ChildItem -Path (Join-Path $kits '10.*\x64\rc.exe') -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } |
        Select-Object -Last 1
    if (-not $found) { throw "rc.exe was not found under $kits. Install the Windows SDK." }
    return $found.FullName
}

Push-Location $root
try {
    $commit = Get-Commit

    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "cargo could not describe the project (exit code $LASTEXITCODE)" }
    $version = ($metadata.packages | Where-Object { $_.name -eq 'dhvani-app' }).version
    $out = Join-Path $metadata.target_directory 'package'
    New-Item -ItemType Directory -Force $out | Out-Null

    # The icon and the version block, compiled for the linker. rc.exe finds the icon beside the .rc file.
    # https://learn.microsoft.com/en-us/windows/win32/menurc/using-rc-the-rc-command-line-
    $compiled = Join-Path $out 'dhvani.res'
    $compiler = Get-ResourceCompiler
    Push-Location (Join-Path $root 'assets\windows')
    try {
        & $compiler /nologo /fo $compiled dhvani.rc
        if ($LASTEXITCODE -ne 0) { throw "rc.exe could not compile dhvani.rc (exit code $LASTEXITCODE)" }
    }
    finally { Pop-Location }
    # Cargo does not look into a file named to the linker. With the file's hash in its name, a changed icon or
    # version builds the program again.
    $hash = (Get-FileHash -Algorithm SHA256 $compiled).Hash.Substring(0, 16)
    $resource = Join-Path $out "dhvani-$hash.res"
    Move-Item -Force $compiled $resource

    # The C runtime goes into the program, so that a PC without the Visual C++ redistributable can run it.
    # With --target these flags reach only what is built for Windows, not the tools that run during the build.
    # https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes
    $env:RUSTFLAGS = "$flags -C target-feature=+crt-static".Trim()

    # The linker builds the manifest into the program, and takes the compiled resources as one more input. It would
    # add its own "who may run this" part to the manifest too, which ours already has.
    # https://learn.microsoft.com/en-us/cpp/build/reference/manifestinput-specify-manifest-input
    # https://learn.microsoft.com/en-us/cpp/build/reference/manifestuac-embeds-uac-information-in-manifest
    # https://learn.microsoft.com/en-us/cpp/build/reference/link-input-files
    cargo rustc --locked --release --target $Target -p dhvani-app --bin dhvani-app -- `
        -C link-arg=/MANIFEST:EMBED `
        -C "link-arg=/MANIFESTINPUT:$manifest" `
        -C link-arg=/MANIFESTUAC:NO `
        -C "link-arg=$resource"
    if ($LASTEXITCODE -ne 0) { throw "cargo could not build Dhvani (exit code $LASTEXITCODE)" }
    $built = Join-Path $metadata.target_directory "$Target\release\dhvani-app.exe"

    $folder = Join-Path $out 'Dhvani'
    if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item $built (Join-Path $folder 'Dhvani.exe')
    Copy-Item (Join-Path $root 'LICENSE') (Join-Path $folder 'LICENSE.txt')
    Copy-Item (Join-Path $root 'assets\windows\THIRD-PARTY.md') (Join-Path $folder 'THIRD-PARTY.md')
    Copy-Item (Join-Path $root 'CHANGELOG.md') (Join-Path $folder 'CHANGELOG.md')

    $sources = "Dhvani-$version-source.zip"
    $readMe = @(
        "Dhvani $version for Windows: speak, and your words are typed where the cursor is.",
        'What you say is turned into text on your PC.',
        '',
        'This version is not signed yet, so Windows is careful with it.',
        '1. Unzip the whole folder to where you want to keep it, then open Dhvani.exe.',
        '2. If Windows says "Windows protected your PC", choose "More info", then "Run anyway".',
        '   Windows asks this again for every new version.',
        '3. If Windows says that Smart App Control blocked it, this PC cannot run this version:',
        '   there is no exception for one program. Please do not switch Smart App Control off for it.',
        '',
        'Dhvani has no window of its own once it is set up. It is the sprout at the right end of the',
        'taskbar, perhaps behind the ^ arrow. Its menu has the choices, and Quit.',
        'The first time, it downloads the speech files for your languages.',
        '',
        "This program was built from commit $commit.",
        "Its source, with every library in it, is $sources, beside the place you got this zip.",
        'If you pass Dhvani on to anyone, pass on both files: this zip and the source zip.',
        'Dhvani is free software under the GNU General Public License, version 3 or later, and comes',
        'with no warranty. LICENSE.txt is that licence; THIRD-PARTY.md says whose work is inside.'
    )
    Set-Content -Path (Join-Path $folder 'READ ME FIRST.txt') -Value ($readMe -join "`r`n") -Encoding UTF8

    $zip = Join-Path $out "Dhvani-$version-$Target.zip"
    Compress-Archive -Path $folder -DestinationPath $zip -Force

    Get-ChildItem $folder | Select-Object Name, Length | Format-Table -AutoSize | Out-Host
    Get-Item $zip | Select-Object Name, Length | Format-Table -AutoSize | Out-Host
    Get-FileHash -Algorithm SHA256 $zip | Select-Object Hash | Format-List | Out-Host
    Write-Output $zip
}
finally {
    $env:RUSTFLAGS = $flags
    Pop-Location
}
