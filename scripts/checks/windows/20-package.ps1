#requires -Version 7.0
# The zip holds the five files; Dhvani.exe starts from it, has its icon and version, and every line of its menu
# was added. Run scripts\package-windows.ps1 first. Meant for a machine with no Dhvani on it.
# Prove: a zip without the licence, and the menu's complaint in a copy of the log. Both must be caught.
. (Join-Path $PSScriptRoot 'lib.ps1')
trap { Broke "$_" }
Add-Type -AssemblyName System.IO.Compression.FileSystem

$zip = Get-Zip
if (-not $zip) { Blocked 'there is no zip: run scripts\package-windows.ps1 first' }
if (Get-Process -Name Dhvani -ErrorAction SilentlyContinue) { Blocked 'a Dhvani is running already' }
$folder = Expand-Shipped
Push-Location $root
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { Broke 'cargo could not describe the project' }
}
finally { Pop-Location }
$version = ($metadata.packages | Where-Object { $_.name -eq 'dhvani-app' }).version

# What is wrong with the names in a zip.
function Test-Names([string]$path) {
    $wanted = @('Dhvani/CHANGELOG.md', 'Dhvani/Dhvani.exe', 'Dhvani/LICENSE.txt', 'Dhvani/READ ME FIRST.txt',
        'Dhvani/THIRD-PARTY.md')
    $archive = [IO.Compression.ZipFile]::OpenRead($path)
    try { $found = @($archive.Entries | ForEach-Object { $_.FullName -replace '\\', '/' }) }
    finally { $archive.Dispose() }
    $missing = @($wanted | Where-Object { $found -notcontains $_ })
    $more = @($found | Where-Object { $wanted -notcontains $_ })
    if ($missing.Count -or $more.Count) {
        return "the zip is missing [$($missing -join ', ')] and holds besides [$($more -join ', ')]"
    }
    return $null
}

$program = Join-Path $folder 'Dhvani.exe'
$problems = @()
$info = (Get-Item $program).VersionInfo
if ($info.ProductName -ne 'Dhvani') { $problems += "the product is '$($info.ProductName)'" }
if ($info.ProductVersion -ne $version -or $info.FileVersion -ne $version) {
    $problems += "the version is '$($info.FileVersion)' and '$($info.ProductVersion)', not $version"
}
if ([Desk]::ExtractIconEx($program, -1, $null, $null, 0) -lt 1) { $problems += 'it has no icon' }

# The log is appended to, so only what this start writes is read.
$log = Join-Path $env:LOCALAPPDATA 'Dhvani\logs\dhvani.log'
$before = if (Test-Path $log) { [IO.File]::ReadAllText($log).Length } else { 0 }
$process = Start-Dhvani $program
Start-Sleep -Seconds 8
if ($process.HasExited) { $problems += "it ended by itself with $($process.ExitCode)" }
else { Stop-Process -Id $process.Id -Force }
$null = $process.WaitForExit(5000)
if (-not (Test-Path $log)) { Fail "it wrote no log. $($problems -join ' | ')" }
$all = [IO.File]::ReadAllText($log)
$written = if ($all.Length -ge $before) { $all.Substring($before) } else { $all }

$complaint = 'a menu line could not be added'
if (-not $written.Contains("starting $version")) { $problems += "its log does not say 'starting $version'" }

if (Test-Breaking) {
    $without = Join-Path $tmp 'without.zip'
    Copy-Item $zip $without
    $archive = [IO.Compression.ZipFile]::Open($without, 'Update')
    try {
        @($archive.Entries | Where-Object { $_.FullName -replace '\\', '/' -eq 'Dhvani/LICENSE.txt' }) |
            ForEach-Object { $_.Delete() }
    }
    finally { $archive.Dispose() }
    $zip = $without
    $written += "`n  WARN $complaint`: planted`n"
}

$caught = 0
$names = Test-Names $zip
if ($names) { $problems += $names; $caught++ }
if ($written.Contains($complaint)) { $problems += 'a line of the menu could not be added'; $caught++ }

if ((Test-Breaking) -and $caught -lt 2) {
    Complete-Check 0 "prove: only $caught of 2 spoiled copies were caught: $($problems -join ' | ')"
}
if ($problems.Count -gt 0) { Fail ($problems -join ' | ') }
Ok "the zip holds the five files, and Dhvani $version starts with its icon and its whole menu"
