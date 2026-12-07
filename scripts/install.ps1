# Installs Pulse on Windows:  irm https://github.com/NoelRevotn/Pulse/releases/latest/download/install.ps1 | iex
#
# Downloads the latest release to ~/.pulse/bin, checks it against the
# release's SHA256SUMS, then opens Pulse's setup window. This script never
# touches Claude Code's settings: the window shows that change and asks first.
#
# PULSE_DOWNLOAD: another place to download from (a folder or URL holding the
# same files), for testing before a release exists.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$asset = 'pulse-windows-x64.exe'
$base = if ($env:PULSE_DOWNLOAD) { $env:PULSE_DOWNLOAD } else { 'https://github.com/NoelRevotn/Pulse/releases/latest/download' }
$bin = Join-Path $HOME '.pulse\bin'
$exe = Join-Path $bin 'pulse.exe'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("pulse-" + [Guid]::NewGuid())
New-Item -ItemType Directory -Force $tmp | Out-Null

function Get-PulseFile($name) {
    $to = Join-Path $tmp $name
    if (Test-Path -LiteralPath $base) { Copy-Item -LiteralPath (Join-Path $base $name) $to }
    else { Invoke-WebRequest -UseBasicParsing "$base/$name" -OutFile $to }
    $to
}

try {
    Write-Host 'Downloading Pulse...'
    $file = Get-PulseFile $asset
    $sums = Get-Content (Get-PulseFile 'SHA256SUMS')
    $line = $sums | Where-Object { ($_ -split '\s+')[-1].TrimStart('*') -eq $asset } | Select-Object -First 1
    if (-not $line) { throw "SHA256SUMS has no line for $asset." }
    $want = ($line -split '\s+')[0].ToLower()
    $got = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLower()
    if ($got -ne $want) { throw "The download does not match its checksum; nothing was installed." }

    New-Item -ItemType Directory -Force $bin | Out-Null
    # A running bar keeps the old copy open: move it aside, then replace it.
    if (Test-Path $exe) {
        Remove-Item -Force "$exe.old" -ErrorAction SilentlyContinue
        try { Move-Item -Force $exe "$exe.old" } catch { }
    }
    Copy-Item -Force $file $exe
    Write-Host "Pulse is installed in $bin. Opening setup..."
    Start-Process $exe -ArgumentList 'setup'
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
