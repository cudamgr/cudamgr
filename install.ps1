# CudaMgr installer for Windows PowerShell.
#
#   irm https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.ps1 -UseBasicParsing | iex
#
# Downloads a prebuilt binary from GitHub Releases, verifies its published
# SHA256, and installs it. No Rust toolchain required.
#
# `-UseBasicParsing` is not optional: Windows PowerShell 5.1 otherwise parses the
# response with the Internet Explorer engine, which fails on Server Core and on
# profiles where IE has never been launched.
#
# Environment variables:
#   CUDAMGR_VERSION       version to install (default: latest release)
#   CUDAMGR_INSTALL_DIR   destination directory (default: %LOCALAPPDATA%\cudamgr\bin)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# Windows PowerShell 5.1 inherits .NET Framework's legacy default protocol
# (TLS 1.0) on 4.6-era runtimes, and github.com requires TLS 1.2+. Ask for TLS
# 1.2 on top of whatever is already enabled, and never fail if this runtime or a
# hardened profile refuses the change.
try {
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
}
catch {
    Write-Verbose "cudamgr: could not raise the TLS floor: $($_.Exception.Message)"
}

$Repo = 'cudamgr/cudamgr'
$BinName = 'cudamgr'
$InstallDir = if ($env:CUDAMGR_INSTALL_DIR) {
    $env:CUDAMGR_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA 'cudamgr\bin'
}

function Write-Info([string]$Message) { Write-Host $Message }
function Stop-WithError([string]$Message) { throw "error: $Message" }

$architecture = $env:PROCESSOR_ARCHITECTURE
if ($architecture -ne 'AMD64' -and $architecture -ne 'x86_64') {
    Stop-WithError "unsupported architecture: $architecture (x86_64 only)"
}

$target = 'x86_64-pc-windows-msvc'
$asset = "$BinName-$target.exe"

$version = $env:CUDAMGR_VERSION
if (-not $version) {
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" `
        -Headers @{ 'User-Agent' = 'cudamgr-installer' }
    if (-not $release.tag_name) { Stop-WithError 'could not determine the latest release; set CUDAMGR_VERSION' }
    $version = $release.tag_name
}

$base = "https://github.com/$Repo/releases/download/$version"
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("cudamgr-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

try {
    Write-Info "Downloading $BinName $version ($target)..."
    $assetPath = Join-Path $tempDir $asset
    Invoke-WebRequest -Uri "$base/$asset" -OutFile $assetPath -UseBasicParsing

    Write-Info 'Verifying checksum...'
    $sumsPath = Join-Path $tempDir 'SHA256SUMS'
    try {
        Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile $sumsPath -UseBasicParsing
    } catch {
        Stop-WithError 'could not download SHA256SUMS; refusing to install an unverified binary'
    }

    $expected = Get-Content $sumsPath |
        Where-Object { $_ -match "\s$([regex]::Escape($asset))$" } |
        ForEach-Object { ($_ -split '\s+')[0] } |
        Select-Object -First 1
    if (-not $expected) { Stop-WithError "SHA256SUMS has no entry for $asset" }

    $actual = (Get-FileHash -Path $assetPath -Algorithm SHA256).Hash
    if ($actual -ne $expected.ToUpperInvariant()) {
        Stop-WithError "checksum mismatch for $asset`n  expected $expected`n  actual   $actual"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $finalPath = Join-Path $InstallDir "$BinName.exe"
    Move-Item -Path $assetPath -Destination $finalPath -Force

    Write-Info ''
    Write-Info "Installed $BinName $version to $finalPath"

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $entries = @()
    if ($userPath) { $entries = $userPath -split ';' | Where-Object { $_ } }
    if ($entries -notcontains $InstallDir) {
        $newPath = (@($InstallDir) + $entries) -join ';'
        # A user PATH that holds %VAR% references is stored as REG_EXPAND_SZ.
        # Writing it back through SetEnvironmentVariable would store it as
        # REG_SZ, turning every reference into a literal directory name and
        # silently removing those tools from the user's PATH.
        $expandable = $false
        try {
            $expandable = (Get-Item 'HKCU:\Environment').GetValueKind('Path') -eq 'ExpandString'
        }
        catch {
            $expandable = $false
        }
        if ($expandable -or $newPath -match '%[^%]+%') {
            Set-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -Value $newPath -Type ExpandString
        }
        else {
            [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        }
        Write-Info ''
        Write-Info "Added $InstallDir to your user PATH (new terminals only)."
    }

    Write-Info ''
    Write-Info 'Next:'
    Write-Info "  $BinName doctor"
    Write-Info "  $BinName install 12.6"
    Write-Info "  $BinName init powershell   # then add the printed lines to `$PROFILE"
} finally {
    Remove-Item -Path $tempDir -Recurse -Force -ErrorAction SilentlyContinue
}
