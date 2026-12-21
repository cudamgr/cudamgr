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
#   CUDAMGR_RELEASE_PUBKEY  PEM of the key that signs SHA256SUMS. Only for a mirror that
#                         signs with its own key; the default is the cudamgr key below.
#   CUDAMGR_BASE_URL      download root, for a mirror or an air-gapped install. It has to
#                         serve <asset>, SHA256SUMS and SHA256SUMS.sig side by side, because
#                         a mirror cannot opt out of verification.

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

# The release signing key. The same 32 bytes are in install.sh, in the binary and in
# release-keys/cudamgr-release.pem, and a test fails when they disagree.
# `CUDAMGR_RELEASE_PUBKEY` replaces it, for a fleet that mirrors releases and signs them
# with its own key, and for `tests/windows-path/run.ps1`, which runs on the Windows runner
# with a throwaway key rather than the real one. install.sh has had the same seam since
# 0.7.0, and replacing this is a statement about who you trust, not a setting.
$ReleasePublicKey = if ($env:CUDAMGR_RELEASE_PUBKEY) {
    $env:CUDAMGR_RELEASE_PUBKEY
} else {
@'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAFIV0ajeE7BkNuLvTX4FIFH9CaHG6ykoAeXkSvURgjYE=
-----END PUBLIC KEY-----
'@
}
$InstallDir = if ($env:CUDAMGR_INSTALL_DIR) {
    $env:CUDAMGR_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA 'cudamgr\bin'
}

function Write-Info([string]$Message) { Write-Host $Message }
function Stop-WithError([string]$Message) { throw "error: $Message" }

# Ed25519 verification, inline because this file is fetched as text and executed: there is
# no second file to load. .NET has no ed25519 and Windows ships no openssl, so the choice
# was a bundled verifier or a warning, and a warning on the machines least likely to have a
# dev toolchain is not verification. tests/pwsh/ed25519-test.ps1 checks these functions
# against RFC 8032 and tests/pwsh/run.sh fails when this copy drifts from that one.
# >>> ed25519

$script:EdP = [System.Numerics.BigInteger]::Pow(2, 255) - 19
$script:EdL = [System.Numerics.BigInteger]::Pow(2, 252) + [System.Numerics.BigInteger]::Parse('27742317777372353535851937790883648493')

function Read-EdLittleEndian([byte[]]$Bytes) {
    # BigInteger already reads its argument as little endian two's complement, which is the
    # same order ed25519 uses. The only fix needed is a trailing zero byte so a key with the
    # top bit set is not read as a negative number.
    $copy = [byte[]]::new($Bytes.Length + 1)
    [Array]::Copy($Bytes, $copy, $Bytes.Length)
    return [System.Numerics.BigInteger]::new($copy)
}

function Write-EdLittleEndian([System.Numerics.BigInteger]$Value, [int]$Length) {
    $out = [byte[]]::new($Length)
    $current = $Value
    for ($i = 0; $i -lt $Length; $i++) {
        $out[$i] = [byte]($current -band 0xFF)
        $current = $current -shr 8
    }
    return $out
}

function Get-EdModPow([System.Numerics.BigInteger]$Base, [System.Numerics.BigInteger]$Exponent, [System.Numerics.BigInteger]$Modulus) {
    $result = [System.Numerics.BigInteger]::One
    $b = $Base % $Modulus
    if ($b -lt 0) { $b += $Modulus }
    $e = $Exponent
    while ($e -gt 0) {
        if (($e -band 1) -eq 1) {
            $result = ($result * $b) % $Modulus
        }
        $e = $e -shr 1
        if ($e -gt 0) {
            $b = ($b * $b) % $Modulus
        }
    }
    return $result
}

function Get-EdMod([System.Numerics.BigInteger]$Value) {
    # PowerShell's % keeps the sign of the dividend, so a subtraction that goes below zero
    # stays negative and every later comparison is silently wrong. Everything that feeds a
    # point coordinate goes through here.
    $r = $Value % $script:EdP
    if ($r -lt 0) { $r += $script:EdP }
    return $r
}

function Get-EdInverse([System.Numerics.BigInteger]$Value) {
    return Get-EdModPow $Value ($script:EdP - 2) $script:EdP
}

$script:EdD = Get-EdMod ([System.Numerics.BigInteger]::MinusOne * 121665 * (Get-EdInverse 121666))

# sqrt(-1) mod p, the value the decompression step multiplies by when the first square root
# is wrong.
$script:EdSqrtM1 = Get-EdModPow 2 (($script:EdP - 1) / 4) $script:EdP

function New-EdPoint([System.Numerics.BigInteger]$X, [System.Numerics.BigInteger]$Y) {
    # Extended coordinates: (X, Y, Z, T) with x = X/Z, y = Y/Z, T = XY/Z.
    return [pscustomobject]@{
        X = Get-EdMod $X
        Y = Get-EdMod $Y
        Z = [System.Numerics.BigInteger]::One
        T = Get-EdMod ($X * $Y)
    }
}

function Add-EdPoint($Left, $Right) {
    $a = Get-EdMod (($Left.Y - $Left.X) * ($Right.Y - $Right.X))
    $b = Get-EdMod (($Left.Y + $Left.X) * ($Right.Y + $Right.X))
    $c = Get-EdMod ($Left.T * 2 * $script:EdD * $Right.T)
    $d = Get-EdMod ($Left.Z * 2 * $Right.Z)
    $e = $b - $a
    $f = $d - $c
    $g = $d + $c
    $h = $b + $a
    return [pscustomobject]@{
        X = Get-EdMod ($e * $f)
        Y = Get-EdMod ($g * $h)
        Z = Get-EdMod ($f * $g)
        T = Get-EdMod ($e * $h)
    }
}

function Double-EdPoint($Point) {
    $a = Get-EdMod ($Point.X * $Point.X)
    $b = Get-EdMod ($Point.Y * $Point.Y)
    $c = Get-EdMod (2 * $Point.Z * $Point.Z)
    $d = Get-EdMod (-$a)
    $e = Get-EdMod ((($Point.X + $Point.Y) * ($Point.X + $Point.Y)) - $a - $b)
    $g = Get-EdMod ($d + $b)
    $f = Get-EdMod ($g - $c)
    $h = Get-EdMod ($d - $b)
    return [pscustomobject]@{
        X = Get-EdMod ($e * $f)
        Y = Get-EdMod ($g * $h)
        Z = Get-EdMod ($f * $g)
        T = Get-EdMod ($e * $h)
    }
}

function Multiply-EdPoint($Point, [System.Numerics.BigInteger]$Scalar) {
    $result = [pscustomobject]@{
        X = [System.Numerics.BigInteger]::Zero
        Y = [System.Numerics.BigInteger]::One
        Z = [System.Numerics.BigInteger]::One
        T = [System.Numerics.BigInteger]::Zero
    }
    $addend = $Point
    $e = $Scalar
    while ($e -gt 0) {
        if (($e -band 1) -eq 1) {
            $result = Add-EdPoint $result $addend
        }
        $e = $e -shr 1
        if ($e -gt 0) {
            $addend = Double-EdPoint $addend
        }
    }
    return $result
}

function Read-EdPoint([byte[]]$Bytes) {
    $y = Read-EdLittleEndian $Bytes
    $sign = ($y -band ([System.Numerics.BigInteger]::Pow(2, 255))) -ne 0
    $y = $y -band ([System.Numerics.BigInteger]::Pow(2, 255) - 1)
    if ($y -ge $script:EdP) { return $null }

    $y2 = Get-EdMod ($y * $y)
    $u = Get-EdMod ($y2 - 1)
    $v = Get-EdMod ($script:EdD * $y2 + 1)
    $x = Get-EdMod ($u * (Get-EdInverse $v))

    $x = Get-EdModPow $x (($script:EdP + 3) / 8) $script:EdP
    if ((Get-EdMod ($v * $x * $x - $u)) -ne 0) {
        $x = Get-EdMod ($x * $script:EdSqrtM1)
    }
    if ((Get-EdMod ($v * $x * $x - $u)) -ne 0) { return $null }

    if (($x -band 1) -ne [int]$sign) {
        $x = $script:EdP - $x
    }
    return New-EdPoint $x $y
}

function Write-EdPoint($Point) {
    $zInverse = Get-EdInverse $Point.Z
    $x = Get-EdMod ($Point.X * $zInverse)
    $y = Get-EdMod ($Point.Y * $zInverse)
    $bytes = Write-EdLittleEndian $y 32
    if (($x -band 1) -eq 1) {
        $bytes[31] = $bytes[31] -bor 0x80
    }
    return $bytes
}

function Get-EdBasePoint {
    $encoded = [byte[]]@(
        0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
        0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66
    )
    return Read-EdPoint $encoded
}

function Get-EdPublicKeyBytes([string]$Pem) {
    # An ed25519 SubjectPublicKeyInfo ends with the 32 byte key, and nothing else about the
    # DER matters here. The last 32 bytes of the decoded body are the key.
    $body = ($Pem -split "`n" | Where-Object { $_ -notmatch '-----' }) -join ''
    $der = [System.Convert]::FromBase64String($body.Trim())
    $key = [byte[]]::new(32)
    [Array]::Copy($der, $der.Length - 32, $key, 0, 32)
    return $key
}

function Test-Ed25519Signature {
    param(
        [Parameter(Mandatory)][byte[]]$PublicKey,
        # AllowEmptyCollection because RFC 8032's first test vector signs no bytes at all,
        # and that vector is the one that catches arithmetic mistakes.
        [Parameter(Mandatory)][AllowEmptyCollection()][byte[]]$Message,
        [Parameter(Mandatory)][byte[]]$Signature
    )

    if ($PublicKey.Length -ne 32) { throw "an ed25519 public key is 32 bytes, this is $($PublicKey.Length)" }
    if ($Signature.Length -ne 64) { throw "an ed25519 signature is 64 bytes, this is $($Signature.Length)" }

    $rBytes = [byte[]]::new(32)
    $sBytes = [byte[]]::new(32)
    [Array]::Copy($Signature, 0, $rBytes, 0, 32)
    [Array]::Copy($Signature, 32, $sBytes, 0, 32)

    $s = Read-EdLittleEndian $sBytes
    # A scalar past the group order is malleable, and refusing it is what the reference
    # implementation does.
    if ($s -ge $script:EdL) { return $false }

    $publicPoint = Read-EdPoint $PublicKey
    $rPoint = Read-EdPoint $rBytes
    if ($null -eq $publicPoint -or $null -eq $rPoint) { return $false }

    $hash = [System.Security.Cryptography.SHA512]::Create()
    try {
        $input = [byte[]]::new($rBytes.Length + $PublicKey.Length + $Message.Length)
        [Array]::Copy($rBytes, 0, $input, 0, 32)
        [Array]::Copy($PublicKey, 0, $input, 32, 32)
        [Array]::Copy($Message, 0, $input, 64, $Message.Length)
        $digest = $hash.ComputeHash($input)
    }
    finally {
        $hash.Dispose()
    }

    $k = (Read-EdLittleEndian $digest) % $script:EdL

    $left = Multiply-EdPoint (Get-EdBasePoint) $s
    $right = Add-EdPoint $rPoint (Multiply-EdPoint $publicPoint $k)

    $leftBytes = Write-EdPoint $left
    $rightBytes = Write-EdPoint $right

    for ($i = 0; $i -lt 32; $i++) {
        if ($leftBytes[$i] -ne $rightBytes[$i]) { return $false }
    }
    return $true
}

# <<< ed25519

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

$base = if ($env:CUDAMGR_BASE_URL) {
    $env:CUDAMGR_BASE_URL
} else {
    "https://github.com/$Repo/releases/download/$version"
}
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("cudamgr-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

try {
    Write-Info "Downloading $BinName $version ($target)..."
    $assetPath = Join-Path $tempDir $asset
    Invoke-WebRequest -Uri "$base/$asset" -OutFile $assetPath -UseBasicParsing

    Write-Info 'Verifying the download...'
    $sumsPath = Join-Path $tempDir 'SHA256SUMS'
    try {
        Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile $sumsPath -UseBasicParsing
    } catch {
        Stop-WithError 'could not download SHA256SUMS; refusing to install an unverified binary'
    }

    # 0.7.0 is the first signed release. Everything older has no .sig asset.
    $signedRelease = $false
    if ($version -match '^v?(\d+)\.(\d+)') {
        $major = [int]$Matches[1]
        $minor = [int]$Matches[2]
        $signedRelease = ($major -gt 0) -or ($minor -ge 7)
    }

    if ($signedRelease) {
        Write-Info '  checking the release signature'
        $sigPath = Join-Path $tempDir 'SHA256SUMS.sig'
        try {
            Invoke-WebRequest -Uri "$base/SHA256SUMS.sig" -OutFile $sigPath -UseBasicParsing
        } catch {
            Stop-WithError 'this release is signed and SHA256SUMS.sig could not be downloaded; refusing to install an unverified binary'
        }

        $signatureOk = Test-Ed25519Signature `
            -PublicKey (Get-EdPublicKeyBytes $ReleasePublicKey) `
            -Message ([System.IO.File]::ReadAllBytes($sumsPath)) `
            -Signature ([System.IO.File]::ReadAllBytes($sigPath))
        if (-not $signatureOk) {
            Stop-WithError 'the signature on SHA256SUMS does not verify against the cudamgr release key; refusing to install'
        }
        Write-Info '  signature ok'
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

    # Read the registry value raw, not through [Environment]::GetEnvironmentVariable.
    # That call expands REG_EXPAND_SZ, so `%USERPROFILE%\tools` comes back as
    # `C:\Users\someone\tools` and writing it back turns a reference into a literal path
    # that then never follows the profile. The value kind has to be read in the same place:
    # a user PATH holding references is ExpandString, and rewriting it as String removes
    # them just as thoroughly.
    #
    # tests/windows-path/run.ps1 caught this on a real registry, which is the only place it
    # could be caught: the mocked registry in tests/install-ps1 answers with whatever the
    # shim is told to answer.
    $expandable = $false
    $userPath = $null
    try {
        $environmentKey = Get-Item 'HKCU:\Environment'
        if ($null -ne $environmentKey.GetValue('Path', $null)) {
            $expandable = $environmentKey.GetValueKind('Path') -eq 'ExpandString'
            $userPath = $environmentKey.GetValue(
                'Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        }
    }
    catch {
        # No registry, or no such value: fall back to the process view and write through it.
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    }

    $entries = @()
    if ($userPath) { $entries = $userPath -split ';' | Where-Object { $_ } }
    if ($entries -notcontains $InstallDir) {
        $newPath = (@($InstallDir) + $entries) -join ';'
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
