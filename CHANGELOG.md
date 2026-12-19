# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project uses
[semantic versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1]

### Fixed

- Installing a toolkit no longer aborts with `Permission denied` when two
  component archives contain the same file. NVIDIA ships `LICENSE` as mode
  `0444`, and an owner cannot reopen a read-only file for writing, so the second
  component failed halfway through. Files are now replaced rather than
  overwritten in place, which fixes `cudamgr install 11.8` and every other
  version whose components share a path.
- A failed install now removes the partially extracted toolkit instead of
  leaving it on disk, so a retry starts from a clean target and a broken tree is
  never mistaken for an installed version.

## [0.1.0]

First public release: install, pin and switch CUDA toolkits without root.

### Added

- `cudamgr install` downloads NVIDIA's official CUDA redistributables, verifies
  every artifact against the SHA256 published in the redist manifest, and
  extracts them under `~/.cudamgr/versions`.
- `cudamgr env` prints shell code that activates a version, for bash, zsh, fish
  and PowerShell. It sets `CUDA_HOME`, `CUDA_PATH`, `PATH` and
  `LD_LIBRARY_PATH`, and removes previously activated versions so they cannot
  stack.
- `cudamgr pin` writes a `.cuda-version` file, and `cudamgr init` prints a shell
  hook that applies it automatically on `cd` — per-project toolkits, like
  `.nvmrc`.
- `cudamgr current` reports the active version, why it was selected, and whether
  `nvcc` is reachable.
- `cudamgr list --available` lists installable versions from the compatibility
  registry; `cudamgr list --verbose` shows size and path per install.
- Install profiles: `--minimal` (compiler, runtime, headers), the default
  toolkit profile (plus core maths libraries), and `--full`. GPU driver
  libraries, Nsight, docs and demo suites are never installed into a user
  prefix.
- `install --dry-run` prints the plan — version, location, profile, download
  size — without downloading anything, and `install` confirms before starting a
  large download and refuses when the target filesystem is too small.
- `cudamgr doctor` reports GPU, driver, compiler, storage and the newest CUDA
  version your driver supports, with a suggested fix rather than a bare failure.
- `cudamgr uninstall` removes a version, refusing to delete anything outside the
  install directory.

### Security

- `cudamgr` builds against rustls, so it needs no system OpenSSL and cannot be
  broken by an OpenSSL version the TLS binding does not support.
- Archive extraction rejects absolute paths, `..` components and symlink
  entries, and enforces a ceiling on extracted bytes.
- HTTP is HTTPS-only, with connect and read timeouts and a bounded redirect
  policy; a redirect may not downgrade to plain HTTP.
- Partial downloads are deleted on failure, and state files are written
  atomically so an interrupted run cannot corrupt the registry.

### Known limitations

- x86_64 only. NVIDIA's redistributables are resolved for `x86_64`; other
  architectures are refused with a clear message instead of downloading
  binaries that cannot run.
- macOS is not supported; NVIDIA stopped shipping a modern CUDA toolkit for it
  after 10.2.
- `cudamgr download` does not resume an interrupted transfer.
- No cuDNN or TensorRT installation yet.

[Unreleased]: https://github.com/cudamgr/cudamgr/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/cudamgr/cudamgr/releases/tag/v0.1.0
