# Test vectors for the ed25519 verifier that ships inside install.ps1.
#
# The first two are RFC 8032 section 7.1, so this implementation is checked against the
# standard rather than against itself. The rest are the ways a release can be wrong. A
# verifier that only ever says true is indistinguishable from a verifier that does nothing,
# which is why every case below asserts a specific outcome and not just "did not crash".

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'ed25519.ps1')

function Read-Hex([string]$Hex) {
    $bytes = [byte[]]::new($Hex.Length / 2)
    for ($i = 0; $i -lt $bytes.Length; $i++) {
        $bytes[$i] = [Convert]::ToByte($Hex.Substring($i * 2, 2), 16)
    }
    return $bytes
}

$failures = 0
function Check([string]$Label, [bool]$Actual, [bool]$Expected) {
    if ($Actual -eq $Expected) {
        Write-Host ("PASS  {0}" -f $Label)
    }
    else {
        Write-Host ("FAIL  {0}  (expected {1}, got {2})" -f $Label, $Expected, $Actual)
        $script:failures++
    }
}

# RFC 8032, section 7.1, test 1: empty message.
$publicKey = Read-Hex 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a'
$signature = Read-Hex 'e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b'
Check 'RFC 8032 test 1 verifies' (Test-Ed25519Signature -PublicKey $publicKey -Message ([byte[]]@()) -Signature $signature) $true

# RFC 8032, section 7.1, test 2: the one byte message 0x72.
$publicKey2 = Read-Hex '3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c'
$signature2 = Read-Hex '92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00'
$message2 = [byte[]]@(0x72)
Check 'RFC 8032 test 2 verifies' (Test-Ed25519Signature -PublicKey $publicKey2 -Message $message2 -Signature $signature2) $true

# One bit changed in the message.
$tampered = [byte[]]@(0x73)
Check 'a changed message is refused' (Test-Ed25519Signature -PublicKey $publicKey2 -Message $tampered -Signature $signature2) $false

# One bit changed in the signature.
$badSignature = $signature2.Clone()
$badSignature[0] = $badSignature[0] -bxor 0x01
Check 'a changed signature is refused' (Test-Ed25519Signature -PublicKey $publicKey2 -Message $message2 -Signature $badSignature) $false

# A signature from the first key checked against the second.
Check 'a signature under another key is refused' (Test-Ed25519Signature -PublicKey $publicKey -Message $message2 -Signature $signature2) $false

# S above the group order: ed25519 requires refusing it, or a signature can be re-encoded
# into a second valid form.
$malleable = $signature2.Clone()
for ($i = 32; $i -lt 64; $i++) { $malleable[$i] = 0xFF }
Check 'a scalar past the group order is refused' (Test-Ed25519Signature -PublicKey $publicKey2 -Message $message2 -Signature $malleable) $false

# The wrong length must be an error, not a false: a silent false here would be reported as
# a bad signature and send someone looking for the wrong problem.
$threw = $false
try { Test-Ed25519Signature -PublicKey $publicKey2 -Message $message2 -Signature $signature2[0..31] | Out-Null }
catch { $threw = $true }
Check 'a short signature is an error, not a refusal' $threw $true

# A public key that is not on the curve must be refused rather than throw.
$offCurve = [byte[]]::new(32)
$offCurve[0] = 0x02
Check 'a point off the curve is refused' (Test-Ed25519Signature -PublicKey $offCurve -Message $message2 -Signature $signature2) $false

# The PEM reader is what install.ps1 uses, so it is tested with the same file the repository
# publishes: an ed25519 SubjectPublicKeyInfo whose last 32 bytes are the key.
$pemPath = Join-Path (Join-Path (Join-Path $PSScriptRoot '..') '..') 'release-keys/cudamgr-release.pem'
if (Test-Path $pemPath) {
    $key = Get-EdPublicKeyBytes (Get-Content -Raw $pemPath)
    Check 'the published PEM yields 32 bytes' ($key.Length -eq 32) $true
    $hex = ($key | ForEach-Object { $_.ToString('x2') }) -join ''
    Check 'the published PEM is the pinned key' ($hex -eq '1485746a3784ec190db8bbd35f8148147f426871baca4a00797912bd44608d81') $true
}

Write-Host ''
if ($failures -ne 0) {
    Write-Host ("{0} case(s) failed" -f $failures)
    exit 1
}
Write-Host 'the ed25519 verifier agrees with RFC 8032 and refuses every broken signature.'
