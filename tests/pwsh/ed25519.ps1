# Ed25519 signature verification, in PowerShell, with no external binary.
#
# This exists because Windows has no ed25519 anywhere in the box: .NET has no API for it,
# certutil cannot do it, and the only common tool that can is openssl, which arrives with
# Git for Windows rather than with Windows. install.ps1 used to verify the release signature
# when it found openssl and print a warning when it did not, which meant the machines least
# likely to have a dev toolchain were the ones installing an unverified binary.
#
# The maths is the standard reference construction: decode the public key from its
# compressed Edwards form, compute [S]B and R + [k]A in extended coordinates, and compare
# the encodings. It is slow by cryptographic standards and it runs once per install.
#
# Functions only. `install.ps1` embeds this file between the two markers below and calls
# Test-Ed25519Signature; `tests/pwsh/ed25519.ps1` extracts the same bytes and checks them
# against a real release signature, so the copy that ships is the copy that was tested.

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
