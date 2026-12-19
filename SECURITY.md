# Security policy

CudaMgr downloads multi-gigabyte archives from the network, extracts them, and
changes your shell's environment. Those are exactly the operations where a bug
becomes a compromise, so security reports are welcome and taken seriously.

## Supported versions

| Version | Supported |
|---|---|
| 0.1.x | ✅ |

## Reporting a vulnerability

Please **do not open a public issue**. Use either:

- GitHub's [private vulnerability reporting](https://github.com/cudamgr/cudamgr/security/advisories/new), or
- email `security@cudamgr.dev` (PGP key on request).

Include the version (`cudamgr --version`), your platform, and a reproduction. We
will acknowledge within 72 hours and aim to ship a fix within 30 days for
anything that can be triggered by a user running normal commands.

## Scope

In scope:

- **Download and verification**: bypassing or weakening the SHA256 check, a
  redirect that escapes HTTPS, artifact paths that write outside the install
  directory.
- **Archive extraction**: path traversal, symlink attacks, decompression bombs.
- **PATH and shell handling**: command injection through `cudamgr env` or
  `cudamgr init`, writing outside the user's own configuration.
- **State files**: privilege escalation or data loss via `~/.cudamgr` or the
  version registry.
- **Supply chain**: vulnerable or malicious dependencies.

Out of scope:

- Anything requiring an attacker to already control the user's account or their
  `~/.cudamgr` directory.
- Vulnerabilities in the CUDA toolkit or GPU driver themselves — report those to
  NVIDIA.
- The fact that installing a toolkit downloads code from NVIDIA; that is the
  product, and every download is checksum-verified against NVIDIA's published
  manifest.

## What we already do

- Every artifact is verified against the SHA256 from NVIDIA's redist manifest
  before extraction; a mismatch aborts and deletes the partial file.
- Extraction rejects absolute paths, `..` components and symlink entries.
- HTTPS only, with timeouts and a bounded redirect policy.
- No sudo, no system-wide writes; everything lives under `~/.cudamgr`.
