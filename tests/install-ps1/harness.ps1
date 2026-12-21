# Harness that executes install.ps1 off Windows.
#
# The installer is the only entry point a Windows user touches, and it is the one
# file in this repository that cannot be exercised by `cargo test`. This runs it
# under PowerShell 7 on Linux: the network and the registry are the only things
# mocked, because neither exists outside Windows. Version resolution, the
# SHA256SUMS lookup, `Get-FileHash`, the move and the PATH bookkeeping are the
# installer's own code, executed for real.
#
# Nothing here reimplements the installer's logic — a harness that reimplements
# what it tests proves only that the reimplementation agrees with itself.
#
# Environment:
#   FIXTURES              directory holding the release files to serve (required)
#   INSTALLER             path to install.ps1 (default /work/install.ps1)
#   CUDAMGR_INSTALL_DIR   where the installer should place the binary
#   NO_SUMS               when set, downloading SHA256SUMS fails
#   NO_SIG                when set, downloading SHA256SUMS.sig fails
#   BAD_ASSET             when set, the served asset does not match its hash
$ErrorActionPreference = 'Stop'

$global:registryCalls = @()

$fixtures = $env:FIXTURES
if (-not $fixtures) { throw 'FIXTURES is not set' }
$installer = if ($env:INSTALLER) { $env:INSTALLER } else { "/work/install.ps1" }
$installDir = if ($env:CUDAMGR_INSTALL_DIR) { $env:CUDAMGR_INSTALL_DIR } else { '/tmp/cudamgr-install' }

function Invoke-RestMethod {
    param($Uri, $Headers)
    # Pretend the API answered. The version itself is irrelevant: every file the
    # installer asks for afterwards comes from FIXTURES.
    @{ tag_name = 'v0.0.0-fixtures' }
}

function Invoke-WebRequest {
    param($Uri, $OutFile, [switch]$UseBasicParsing)
    $name = Split-Path $Uri -Leaf
    if ($name -eq 'SHA256SUMS' -and $env:NO_SUMS) { throw "404 for $Uri" }
    if ($name -eq 'SHA256SUMS.sig' -and $env:NO_SIG) { throw "404 for $Uri" }
    $src = Join-Path $fixtures $name
    if (-not (Test-Path $src)) { throw "404 for $Uri" }
    Copy-Item $src $OutFile
}

# The registry provider does not exist off Windows. Report ExpandString so the
# installer takes its own ExpandString branch, which is the delicate one: writing
# a user PATH back as REG_SZ silently strips every %VAR% reference from it.
function Get-Item {
    param($Path)
    if ("$Path" -eq 'HKCU:\Environment') {
        $value = [pscustomobject]@{ Kind = 'ExpandString' }
        $value | Add-Member -MemberType ScriptMethod -Name GetValueKind `
            -Value { param($n) 'ExpandString' } -PassThru |
            Add-Member -MemberType ScriptMethod -Name GetValue `
                -Value { param($n, $default, $options) '%USERPROFILE%\tools' } -PassThru
    }
    else {
        throw "no registry here: $Path"
    }
}

function Set-ItemProperty {
    param($Path, $Name, $Value, $Type)
    $global:registryCalls += ('SetItemProperty:' + $Type + ':' + $Value)
}

# Both are read by the installer before it does anything.
$env:PROCESSOR_ARCHITECTURE = 'AMD64'
$env:CUDAMGR_INSTALL_DIR = $installDir
# A pinned version is left alone when the caller sets one, which is how the signed-release
# cases run: they need a version at or above 0.7.0 for the installer to check a signature.
# When it is unset, the mock API answers and the "latest release" path runs.

& $installer

Write-Host 'HARNESS-OK'
Write-Host ('registry-calls: ' + ($global:registryCalls -join ' | '))
