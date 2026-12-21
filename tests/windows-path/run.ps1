# The Windows PATH write, measured on Windows.
#
# `install.ps1` prepends its directory to the user PATH, and the delicate part is the value
# kind: a user PATH that holds `%VAR%` references is stored as REG_EXPAND_SZ, and writing it
# back through `SetEnvironmentVariable` stores REG_SZ, which turns every reference into a
# literal directory name and quietly removes those tools from the user's PATH. That bug
# shipped once, in 0.2.0, and the fix has only ever been tested through a shim that pretends
# to be the registry.
#
# This runs on the Windows runner, against the real registry, and asserts four things:
# the value stays ExpandString, the `%VAR%` text survives, the new directory is first, and
# a second run does not add it twice. Everything it touches is restored in `finally`.
#
# Hermetic on purpose: a local HTTP server serves fixtures signed with the throwaway key in
# this directory, so the run needs no network and no published release.
$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$fixtures = Join-Path $PSScriptRoot 'fixtures'
$installer = Join-Path $repo 'install.ps1'
$fixtureKey = Get-Content -Raw (Join-Path $fixtures 'test-key-pub.pem')

if (-not $IsWindows) {
    Write-Host 'SKIP  the registry only exists on Windows'
    exit 0
}

$failures = 0
function Check([string]$Label, [bool]$Actual, [bool]$Expected) {
    if ($Actual -eq $Expected) {
        Write-Host ("PASS  {0}" -f $Label)
    }
    else {
        Write-Host ("FAIL  {0}  (expected {1})" -f $Label, $Expected)
        $script:failures++
    }
}

$work = Join-Path $env:RUNNER_TEMP ('cudamgr-winpath-' + [guid]::NewGuid().ToString('N'))
$installDir = Join-Path $work 'bin'
New-Item -ItemType Directory -Path $work -Force | Out-Null

# A port the server can have. Small race between closing the probe and the job binding it,
# which is acceptable for a test that runs once.
$probe = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
$probe.Start()
$port = $probe.LocalEndpoint.Port
$probe.Stop()

$server = Start-Job -ScriptBlock {
    param($Root, $Port)
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Port)
    $listener.Start()
    try {
        while ($true) {
            $client = $listener.AcceptTcpClient()
            try {
                $stream = $client.GetStream()
                $reader = [System.IO.StreamReader]::new($stream)
                $requestLine = $reader.ReadLine()
                if ([string]::IsNullOrWhiteSpace($requestLine)) { continue }
                while (($line = $reader.ReadLine()) -ne '') { }
                $name = ($requestLine -split ' ')[1].TrimStart('/')
                $path = Join-Path $Root $name
                if (Test-Path -LiteralPath $path -PathType Leaf) {
                    $bytes = [System.IO.File]::ReadAllBytes($path)
                    $header = "HTTP/1.0 200 OK`r`nContent-Length: $($bytes.Length)`r`nConnection: close`r`n`r`n"
                }
                else {
                    $bytes = [System.Text.Encoding]::ASCII.GetBytes('not found')
                    $header = "HTTP/1.0 404 Not Found`r`nContent-Length: $($bytes.Length)`r`nConnection: close`r`n`r`n"
                }
                $headerBytes = [System.Text.Encoding]::ASCII.GetBytes($header)
                $stream.Write($headerBytes, 0, $headerBytes.Length)
                $stream.Write($bytes, 0, $bytes.Length)
                $stream.Flush()
            }
            finally {
                $client.Close()
            }
        }
    }
    finally {
        $listener.Stop()
    }
} -ArgumentList $fixtures, $port

# Save the user PATH exactly as it is, kind included, so this can be undone.
$key = Get-Item 'HKCU:\Environment'
$hadPath = $null -ne $key.GetValue('Path', $null)
$originalKind = if ($hadPath) { $key.GetValueKind('Path') } else { 'String' }
$noExpand = [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames
$originalValue = if ($hadPath) { $key.GetValue('Path', $null, $noExpand) } else { '' }

function Invoke-Installer {
    # A child process, because install.ps1 sets strict mode and a preference for throwing,
    # and a test that inherits those is testing the wrong thing.
    $pwsh = (Get-Process -Id $PID).Path
    $log = Join-Path $work ('install-' + [guid]::NewGuid().ToString('N') + '.log')
    $env:CUDAMGR_VERSION = 'v9.9.9'
    $env:CUDAMGR_BASE_URL = "http://127.0.0.1:$port"
    $env:CUDAMGR_INSTALL_DIR = $installDir
    $env:CUDAMGR_RELEASE_PUBKEY = $fixtureKey
    & $pwsh -NoLogo -NoProfile -File $installer *> $log
    $code = $LASTEXITCODE
    return @{ Code = $code; Log = (Get-Content -Raw $log) }
}

try {
    # A value with an unexpanded reference, stored the way Windows stores such values.
    $seeded = '%USERPROFILE%\tools;' + $originalValue.TrimEnd(';')
    if (-not $hadPath) { $seeded = '%USERPROFILE%\tools' }
    New-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -Value $seeded -PropertyType ExpandString -Force | Out-Null

    $first = Invoke-Installer
    Check 'the installer exits 0' ($first.Code -eq 0) $true
    if ($first.Code -ne 0) { Write-Host $first.Log }
    Check 'it reports the signature' ($first.Log -match 'signature ok') $true
    Check 'the asset was installed' (Test-Path (Join-Path $installDir 'cudamgr.exe')) $true

    $after = Get-Item 'HKCU:\Environment'
    $kind = $after.GetValueKind('Path').ToString()
    $value = $after.GetValue('Path', $null, $noExpand)

    Check 'the value is still REG_EXPAND_SZ' ($kind -eq 'ExpandString') $true
    Check 'the %VAR% reference is still literal' ($value -like '*%USERPROFILE%*') $true
    Check 'the install directory is first' (($value -split ';')[0] -eq $installDir) $true

    $second = Invoke-Installer
    Check 'a second run exits 0' ($second.Code -eq 0) $true
    $again = (Get-Item 'HKCU:\Environment').GetValue('Path', $null, $noExpand)
    $count = ([regex]::Matches($again, [regex]::Escape($installDir))).Count
    Check 'a second run does not add it twice' ($count -eq 1) $true
}
finally {
    Stop-Job $server -ErrorAction SilentlyContinue
    Remove-Job $server -Force -ErrorAction SilentlyContinue
    if ($hadPath) {
        Set-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -Value $originalValue -Type $originalKind
    }
    else {
        Remove-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host ''
if ($failures -ne 0) {
    Write-Host ("{0} case(s) failed" -f $failures)
    exit 1
}
Write-Host 'the user PATH is written back as an expandable string, and only once.'
