# Install Corrode 3D on Windows.
#
#   irm https://raw.githubusercontent.com/djynnius/corrode-3d/main/install.ps1 | iex
#
# Settings, all optional, as environment variables:
#   CORRODE_VERSION      release tag to install, for example v0.1.0 (default: latest)
#   CORRODE_INSTALL_DIR  where to put the programs (default: %LOCALAPPDATA%\corrode\bin)
#   CORRODE_REPO         GitHub repository to download from
#   CORRODE_BASE_URL     download releases from this address instead of GitHub

$ErrorActionPreference = 'Stop'

function Install-Corrode {
    $repo = if ($env:CORRODE_REPO) { $env:CORRODE_REPO } else { 'djynnius/corrode-3d' }
    $version = if ($env:CORRODE_VERSION) { $env:CORRODE_VERSION } else { 'latest' }
    $installDir = if ($env:CORRODE_INSTALL_DIR) { $env:CORRODE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'corrode\bin' }

    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
        throw "Unsupported processor: $env:PROCESSOR_ARCHITECTURE"
    }
    $target = 'x86_64-pc-windows-msvc'
    $archive = "corrode-$target.zip"

    if ($env:CORRODE_BASE_URL) {
        $base = $env:CORRODE_BASE_URL
    } elseif ($version -eq 'latest') {
        $base = "https://github.com/$repo/releases/latest/download"
    } else {
        $base = "https://github.com/$repo/releases/download/$version"
    }

    $work = Join-Path ([System.IO.Path]::GetTempPath()) ("corrode-" + [System.Guid]::NewGuid())
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        Write-Host "Downloading $archive ($version)"
        Invoke-WebRequest -Uri "$base/$archive" -OutFile (Join-Path $work $archive) -UseBasicParsing
        Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile (Join-Path $work 'SHA256SUMS') -UseBasicParsing

        $expected = $null
        foreach ($line in Get-Content (Join-Path $work 'SHA256SUMS')) {
            $parts = $line -split '\s+', 2
            if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $archive) {
                $expected = $parts[0]
            }
        }
        if (-not $expected) { throw "$archive is not listed in SHA256SUMS" }
        $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $work $archive)).Hash
        if ($expected -ne $actual) { throw "Checksum mismatch for $archive; the download may be corrupt" }

        Expand-Archive -Path (Join-Path $work $archive) -DestinationPath $work
        New-Item -ItemType Directory -Force -Path $installDir | Out-Null
        foreach ($program in 'corrode.exe', 'corrode-view.exe') {
            Copy-Item (Join-Path $work "corrode-$target\$program") (Join-Path $installDir $program) -Force
        }
    } finally {
        Remove-Item -Recurse -Force $work
    }

    Write-Host "Installed corrode and corrode-view to $installDir"
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($userPath -split ';') -notcontains $installDir) {
        [Environment]::SetEnvironmentVariable('Path', "$userPath;$installDir", 'User')
        Write-Host 'Added it to your PATH. Open a new terminal to use it.'
    }
    Write-Host "Run 'corrode doctor' to check that this machine can render."
}

Install-Corrode
