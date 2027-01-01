# Installs the JeoBts native binary for Windows into ~\.jeo-bot\bin.
#
#   irm https://github.com/akillness/jeo-bot/releases/latest/download/install.ps1 | iex
#
# Settings: JEO_BOT_HOME            state directory (default: ~\.jeo-bot)
#           JEO_BOT_DOWNLOAD_BASE   mirror of https://github.com/akillness/jeo-bot/releases/download
#
# render-install-scripts.mjs fills in the version and the hashes for each release.
# Errors use throw, because exit would close the window of someone who ran this through iex.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # the progress bar makes Windows PowerShell 5 very slow
    $version = '@VERSION@'
    $hashes = @{
        'win32-x64'   = '@SHA256:win32-x64@'
        'win32-arm64' = '@SHA256:win32-arm64@'
    }
    if ($version.StartsWith('@')) {
        throw 'This is the unreleased template; use install.ps1 from a GitHub release.'
    }

    # A 32-bit or emulated PowerShell reports its own architecture first.
    $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $target = switch ($arch) {
        'AMD64' { 'win32-x64' }
        'ARM64' { 'win32-arm64' }
        default { throw "There is no prebuilt JeoBts binary for Windows $arch." }
    }

    $base = if ($env:JEO_BOT_DOWNLOAD_BASE) { $env:JEO_BOT_DOWNLOAD_BASE.TrimEnd('/') }
            else { 'https://github.com/akillness/jeo-bot/releases/download' }
    if ($base -notmatch '^(https://|http://(localhost|127\.0\.0\.1)[:/])') {
        throw 'JEO_BOT_DOWNLOAD_BASE must start with https://'
    }
    $url = "$base/v$version/jbs-$target.exe"
    $stateDir = if ($env:JEO_BOT_HOME) { $env:JEO_BOT_HOME } else { Join-Path $HOME '.jeo-bot' }
    # The full path, because a relative directory must not get into PATH.
    $dir = (New-Item -ItemType Directory -Force (Join-Path $stateDir 'bin')).FullName
    $exe = Join-Path $dir 'jbs.exe'
    $tmp = Join-Path $dir ".jbs-$([guid]::NewGuid()).tmp"

    try {
        Write-Host "Downloading JeoBts v$version for $target"
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest $url -OutFile $tmp -UseBasicParsing
        $actual = (Get-FileHash $tmp -Algorithm SHA256).Hash
        if ($actual -ne $hashes[$target]) {
            throw "SHA-256 mismatch (expected $($hashes[$target]), got $actual). Nothing was installed."
        }
        Move-Item $tmp $exe -Force # fails with a clear message while jbs.exe is running
    }
    finally {
        Remove-Item $tmp -Force -ErrorAction SilentlyContinue
    }
    foreach ($alias in 'jb', 'jeobts') {
        Set-Content (Join-Path $dir "$alias.cmd") '@"%~dp0jbs.exe" %*' -Encoding Ascii
    }

    $bytes = [System.IO.File]::ReadAllBytes($exe)
    if ($bytes.Length -ge 2 -and $bytes[0] -eq 0x4D -and $bytes[1] -eq 0x5A) {
        $verOut = & $exe --version 2>&1
        if ($LASTEXITCODE -ne 0) {
            throw "Installed binary smoke check failed (jbs.exe --version exited with $LASTEXITCODE): $verOut"
        }
        Write-Host "Installed JeoBts v$version to $exe ($verOut)"
    } else {
        Write-Host "Installed JeoBts v$version to $exe"
    }
    if (($env:Path -split ';') -notcontains $dir) {
        $quoted = $dir.Replace("'", "''")
        Write-Host "To run it as 'jbs', add it to your PATH and open a new terminal:"
        Write-Host "  `$cur = [Environment]::GetEnvironmentVariable('Path', 'User'); `$next = if ([string]::IsNullOrWhiteSpace(`$cur)) { '$quoted' } else { (`$cur.TrimEnd(';') + ';$quoted') }; [Environment]::SetEnvironmentVariable('Path', `$next, 'User')"
    }
}
