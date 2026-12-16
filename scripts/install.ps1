# Installs the stdf-tools command line program on Windows, from the latest release.
#
#   irm https://raw.githubusercontent.com/wafertools/stdf-tools/main/scripts/install.ps1 | iex
#
# It is put in %LOCALAPPDATA%\Programs\stdf-tools, which is added to your PATH. INSTALL_DIR chooses another folder, and
# STDF_TOOLS_VERSION (such as 0.2.0) another release. STDF_TOOLS_URL takes the files from another place: a web address or a folder.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$repo = 'https://github.com/wafertools/stdf-tools'
$version = $env:STDF_TOOLS_VERSION
if (-not $version) {
    $release = Invoke-RestMethod 'https://api.github.com/repos/wafertools/stdf-tools/releases/latest'
    $version = $release.tag_name.TrimStart('v')
}
$base = if ($env:STDF_TOOLS_URL) { $env:STDF_TOOLS_URL } else { "$repo/releases/download/v$version" }
$file = "stdf-tools-cli-$version-windows-x64.zip"

$tmp = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName())
New-Item -ItemType Directory $tmp | Out-Null
try {
    foreach ($name in $file, 'SHA256SUMS') {
        if (Test-Path -LiteralPath $base) { Copy-Item (Join-Path $base $name) (Join-Path $tmp $name) }
        else { Invoke-WebRequest "$base/$name" -OutFile (Join-Path $tmp $name) -UseBasicParsing }
    }
    $line = Get-Content (Join-Path $tmp 'SHA256SUMS') | Where-Object { ($_ -split '\s+')[1] -eq $file }
    $want = if ($line) { ($line -split '\s+')[0] } else { '' }
    $got = (Get-FileHash -Algorithm SHA256 (Join-Path $tmp $file)).Hash
    if ($got -ne $want) { throw 'The download does not match its checksum; nothing was installed.' }

    $dir = if ($env:INSTALL_DIR) { $env:INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\stdf-tools' }
    New-Item -ItemType Directory -Force $dir | Out-Null
    Expand-Archive -Force (Join-Path $tmp $file) $tmp
    Copy-Item -Force (Join-Path $tmp 'stdf-tools.exe') $dir

    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($path -split ';') -notcontains $dir) {
        [Environment]::SetEnvironmentVariable('Path', ((@($path, $dir) | Where-Object { $_ }) -join ';'), 'User')
        Write-Host "$dir was added to your PATH. Open a new terminal to use it."
    }
    Write-Host "stdf-tools $version is in $dir"
}
finally {
    Remove-Item -Recurse -Force $tmp
}
