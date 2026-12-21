# Fixtures for the Windows PATH test

A stand-in release, signed with a throwaway key (`test-key.pem`), served from a local socket
so `tests/windows-path/run.ps1` needs no network.

`cudamgr-x86_64-pc-windows-msvc.exe` is not a binary. It is 92 bytes of text, because
`install.ps1` verifies and copies the asset and never executes it; what has to be real is the
relationship between the file, `SHA256SUMS` and `SHA256SUMS.sig`.

The private key is committed on purpose. It signs nothing but these fixtures, it is named
`test-key` so nobody mistakes it for the release key, and the real one lives in a GitHub
secret. `run.ps1` hands the public half to the installer through
`CUDAMGR_RELEASE_PUBKEY`.
