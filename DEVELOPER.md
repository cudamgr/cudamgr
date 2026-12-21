# CudaMgr Developer Guide

This document contains technical details, architecture information, and development guidelines for CudaMgr.

## 🏗️ Architecture Overview

CudaMgr is built using a modular architecture with clear separation of concerns:

```
┌─────────────────┐    ┌─────────────────┐    ┌─────────────────┐
│   CLI Layer     │    │  System Layer   │    │ Install Layer   │
│                 │    │                 │    │                 │
│ • Commands      │    │ • GPU Detection │    │ • Downloaders   │
│ • Validation    │    │ • Driver Check  │    │ • Installers    │
│ • Output        │    │ • Compatibility │    │ • Validators    │
│ • Interactive   │    │ • Security      │    │ • Cleanup       │
└─────────────────┘    └─────────────────┘    └─────────────────┘
         │                       │                       │
         └───────────────────────┼───────────────────────┘
                                 │
         ┌─────────────────┐    ┌─────────────────┐
         │ Version Layer   │    │ Config Layer    │
         │                 │    │                 │
         │ • Registry      │    │ • Environment   │
         │ • Switcher      │    │ • PATH Mgmt     │
         │ • Resolver      │    │ • Symlinks      │
         │ • Validation    │    │ • Shell Config  │
         └─────────────────┘    └─────────────────┘
```

## 🗺️ Who owns what

`MAINTAINERS` maps every source path to an area, an owner, a status and the
`docs/kb/` page to read first, the same way the Linux kernel does it:

```bash
./scripts/get-maintainer.sh src/install/lock.rs
```

Run it on the files you expect to touch before you start, and read the page it
prints. `tests/maintainers_test.rs` fails if a source file belongs to no area, so the
map cannot go stale without CI saying so. The process behind this, and what was
borrowed from the kernel, is in [docs/kb/process.md](docs/kb/process.md).

## 📁 Project Structure

```
src/
├── main.rs              # Binary entry point: logging setup, error rendering, exit codes
├── lib.rs               # Library root; the binary uses this, so the crate compiles once
├── error.rs             # Centralized error types (thiserror)
├── fsutil.rs            # Atomic state writes, corrupt-file quarantine
│
├── cli/                 # Command-line interface layer
│   ├── mod.rs           # Clap parser, top-level help text
│   ├── commands.rs      # Command definitions and handlers
│   ├── output.rs        # Formatted output utilities
│   ├── interactive.rs   # Confirmation prompts
│   └── tests.rs         # CLI unit tests
│
├── system/              # System detection and compatibility
│   ├── mod.rs           # System module exports
│   ├── gpu.rs           # GPU detection and info
│   ├── driver.rs        # Driver version detection
│   ├── compiler.rs      # Compiler detection (gcc, clang, MSVC)
│   ├── distro.rs        # OS/distribution detection
│   ├── compatibility.rs # Driver -> CUDA map, remote registry with cache
│   ├── cuda.rs          # Installed-toolkit discovery
│   ├── storage.rs       # Disk space
│   ├── security.rs      # Environment sanity checks
│   ├── report.rs        # Human-readable compatibility report
│   ├── tests.rs         # System unit tests
│   └── platform_tests.rs
│
├── install/             # Installation management
│   ├── mod.rs           # Install plan, archive extraction, SHA256 gate
│   ├── downloader.rs    # HTTP client, streaming download, checksum verification
│   └── redist.rs        # NVIDIA redist manifest, install profiles, version index
│
├── version/             # Version management
│   ├── mod.rs           # VersionInfo
│   └── registry.rs      # Installed-version registry (atomic persistence)
│
└── config/              # Configuration and activation
    ├── mod.rs           # Config module exports
    ├── types.rs         # CudaMgrConfig and paths
    ├── path.rs          # PATH manipulation (Windows registry)
    ├── session.rs       # Active-version resolution, .cuda-version, shell env rendering
    └── tests.rs         # Config unit tests
```

## 🔧 Dependencies

| Crate | Purpose |
|---|---|
| `clap` | CLI parsing (`derive`) |
| `tokio` | Async runtime (`rt-multi-thread`, `macros` only) |
| `serde`, `serde_json` | Manifest parsing, registry and config persistence |
| `thiserror` | Error types |
| `reqwest` | HTTP (`rustls-tls-native-roots`, no system OpenSSL) |
| `sha2` | SHA256 verification of downloaded artifacts |
| `tar`, `xz2`, `zip` | Archive extraction (zip limited to `deflate`) |
| `tracing`, `tracing-subscriber` | Logging to stderr, `RUST_LOG` controlled |
| `chrono` | Timestamps in the registry |
| `dirs` | Platform data directories |
| `async-trait` | Async trait methods |
| `once_cell` | Global compatibility registry |
| `libc` (unix) / `winreg`, `is_elevated` (windows) | Platform-specific calls |

There are no mock, benchmark or property-testing dependencies: the test suite
uses `std` and a `TempDir` helper rather than pulling in more crates.

### Why rustls

`reqwest`'s default TLS backend is `native-tls`, which links the system OpenSSL.
`openssl-sys` refuses to build against OpenSSL versions outside its supported
range, so a default-feature build fails outright on a modern distribution. The
`rustls` backend removes the system dependency and makes static binaries
possible.

## 🧪 Testing Strategy

### Layers

1. **Unit tests** (`src/**/tests.rs` and inline `#[cfg(test)]` modules) cover
   pure logic: version parsing and ordering, `.cuda-version` resolution,
   shell-script rendering, archive path validation, checksum verification,
   redist manifest parsing, install-profile selection.
2. **Integration tests** (`tests/`) run the real binary through
   `env!("CARGO_BIN_EXE_cudamgr")`. They assert behaviour, exit codes, help
   output for every subcommand, that an invalid version is rejected, not
   marketing strings.

### What a test must do

A test that would still pass if the implementation were deleted is not a test.
`assert!(true)` and "constructs a struct without panicking" are rejected in
review. Prefer asserting a value the code computed.

```rust
#[test]
fn dedupe_paths_collapses_symlinked_spellings() {
    // ...
    let deduped = CudaInstallation::dedupe_paths(vec![real.clone(), link.clone()]);
    assert_eq!(deduped.len(), 1, "got: {deduped:?}");
}
```

### Running tests

```bash
cargo test                       # everything
cargo test --lib                 # unit tests only
cargo test --test cli_integration_test
cargo test dedupe                # filter by name
RUST_LOG=debug cargo test -- --nocapture
```

### Not covered yet

TensorRT installation now ships for the runtime libraries, from the pip index
(`docs/kb/tensorrt.md`). The C++ headers and `trtexec` stay out of reach without
an NVIDIA account. The picker, the index parser and the merge have unit tests; the
4.1 GB download was verified by hand, not in CI. Resumable downloads have unit coverage on a
network-free transfer core and were verified by killing a real 710 MB download at
205 MB and resuming it; the interruption itself is not in CI. cuDNN installation
has unit coverage and was verified end to end by hand against the real archives;
it is not in CI because the smallest archive is 700 MB.

Two things used to be listed here and no longer are, because the claim had gone
stale rather than the gap being closed quietly:

- Proxy support needed no code at all: `reqwest` reads `HTTPS_PROXY`, `ALL_PROXY`
  and `NO_PROXY` itself. What was missing was evidence and documentation, so
  `docs/kb/network.md` now records what was measured against the released binary,
  including the trap that `HTTP_PROXY` alone does nothing for an https URL. The
  precedence and the credential redaction have unit tests.
- The Windows PATH registry code path is exercised by the Wine job against the
  shipped `.exe`, which checks the `REG_EXPAND_SZ` round trip in both directions.
  It needs a Windows-shaped registry, not a Windows kernel, so a real runner is
  not required.

## 🏗️ Development Workflow

### Building

```bash
# Debug build (fast compilation, includes debug info)
cargo build

# Release build (optimized, slower compilation)
cargo build --release

# Check without building (fastest)
cargo check

# Check all targets and features
cargo check --all-targets --all-features
```

### Code Quality

```bash
# Format code
cargo fmt

# Check formatting
cargo fmt --check

# Lint code
cargo clippy

# Lint with all targets
cargo clippy --all-targets --all-features

# Lint with warnings as errors
cargo clippy -- -D warnings

# Security audit
cargo audit

# Check for unused dependencies
cargo machete
```

### Debugging

```bash
# Debug logging
RUST_LOG=debug cargo run -- doctor --verbose

# Trace logging (very verbose)
RUST_LOG=trace cargo run -- install 11.8

# Module-specific logging
RUST_LOG=cudamgr::cli=debug cargo run -- --help
RUST_LOG=cudamgr::system=trace cargo run -- doctor

# Backtrace on panic
RUST_BACKTRACE=1 cargo run -- doctor

# Full backtrace
RUST_BACKTRACE=full cargo run -- doctor
```

## 🎯 Implementation Status

| Area | State |
|---|---|
| CLI surface (`doctor`, `install`, `use`, `list`, `download`, `uninstall`, `env`, `current`, `pin`, `init`) | ✅ |
| GPU, driver, compiler, distro, storage detection | ✅ |
| NVIDIA redist manifest resolution and install profiles | ✅ |
| Download with streaming SHA256 verification | ✅ |
| Archive extraction with traversal and size guards | ✅ |
| Version registry with atomic persistence | ✅ |
| Activation: `env`, `.cuda-version`, shell hooks (bash/zsh/fish/PowerShell) | ✅ |
| `doctor` driver → max CUDA advice | ✅ (data file dated, inferred remotely) |
| Windows PATH update | ✅ (user registry hive) |
| Resumable downloads (`Range`, `.part`, retry) | ✅ (verified by killing a real transfer) |
| Proxy configuration | ❌ (parsed but not applied) |
| cuDNN (`cudnn install`) | ✅ (verified against the real archive on Linux; not in CI) |
| TensorRT | ❌ |
| `logs` | ⚠️ hidden from help: no log file is written yet |
| Self-update | ❌ |

## 🔍 Code Patterns

### Error Handling Pattern

```rust
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CudaMgrError {
    #[error("System check failed: {0}")]
    System(#[from] SystemError),
    
    #[error("CLI error: {0}")]
    Cli(String),
}

pub type CudaMgrResult<T> = Result<T, CudaMgrError>;
```

### Command Handler Pattern

```rust
#[async_trait]
pub trait CommandHandler {
    async fn execute(&self) -> CudaMgrResult<()>;
    fn validate(&self) -> CudaMgrResult<()> {
        Ok(())
    }
}

pub struct InstallHandler {
    args: InstallArgs,
}

#[async_trait]
impl CommandHandler for InstallHandler {
    async fn execute(&self) -> CudaMgrResult<()> {
        // Implementation here
        Ok(())
    }
}
```

### Output Formatting Pattern

```rust
// Success message
OutputFormatter::success("Installation completed successfully");

// Progress tracking
let mut progress = ProgressBar::new(100, "Downloading CUDA 11.8".to_string());
progress.update(50);
progress.finish();

// Interactive confirmation
if Interactive::confirm("Install CUDA 11.8?")? {
    // Proceed with installation
}
```

## 📊 Performance Considerations

### Async Design
- All I/O operations are async to prevent blocking
- Command handlers use `async-trait` for consistency
- Tokio runtime handles concurrency

### Memory Management
- Streaming downloads to avoid loading large files in memory
- Progress tracking with minimal overhead
- Efficient string handling for version parsing

### Error Propagation
- `thiserror` for zero-cost error handling
- Early validation to fail fast
- Structured error types for better debugging

## 🔒 Security Considerations

These are implemented, not aspirational:

- **Checksum verification.** Every artifact is hashed while it streams and
  compared with the SHA256 NVIDIA publishes in the redist manifest
  (`install/downloader.rs`). A mismatch, a truncated body, or a missing checksum
  aborts the install and removes the partial file.
- **Path traversal protection.** `install/mod.rs::safe_relative_path` rejects
  absolute paths, drive prefixes, `..` components and empty names, and skips
  symlink entries. The tar path uses `entry.unpack_in` and a byte budget.
- **Decompression limits.** Both extractors refuse archives that expand past
  32 GiB, and downloads refuse bodies reported larger than 16 GiB.
- **Transport.** HTTPS only (`https_only(true)`), connect and read timeouts,
  bounded redirects; the artifact URL is never taken from user input.
- **No privilege escalation.** Nothing is written outside `~/.cudamgr` and the
  version registry; `uninstall` refuses to delete a path that is not under the
  install directory. GPU driver libraries are never installed into the user
  prefix.
- **State integrity.** Registry and config are written to a temporary file,
  fsynced, then renamed, so an interrupted run cannot leave invalid JSON. A
  corrupt file is quarantined rather than bricking every command.
- **Safe shell output.** `cudamgr env` quotes every path for the target shell;
  a path containing quotes cannot break out of the generated code.

## 📈 Future Enhancements

### Planned Features
- GUI interface using `tauri` or `egui`
- Plugin system for custom CUDA variants
- Docker integration for containerized environments
- CI/CD integration helpers
- Configuration profiles for different projects

### Performance Optimizations
- Parallel downloads for multiple components
- Incremental updates and delta patches
- Local caching and mirror support
- Background version checking

## 🤝 Contributing Guidelines

### Code Style
- Follow Rust standard formatting (`cargo fmt`)
- Use `clippy` recommendations
- Write comprehensive tests for new features
- Document public APIs with rustdoc

### Pull Request Process
1. Create feature branch from `main`
2. Implement changes with tests
3. Run full test suite: `cargo test`
4. Check code quality: `cargo clippy`
5. Update documentation if needed
6. Submit PR with clear description

### Testing Requirements
- All new code must have unit tests
- CLI changes require integration tests
- Manual testing checklist must pass
- No regression in existing functionality

### Documentation
- Update DEVELOPER.md for architectural changes
- Update README.md for user-facing changes
- Add rustdoc comments for public APIs
- Update task status in `.kiro/specs/cudamgr/tasks.md`

## 🐛 Debugging Common Issues

### Compilation Errors
```bash
# Clear build cache
cargo clean

# Update dependencies
cargo update

# Check for conflicting features
cargo tree -d
```

### Test Failures
```bash
# Run specific failing test
cargo test test_name -- --exact --nocapture

# Run with debug logging
RUST_LOG=debug cargo test test_name

# Check for race conditions
cargo test -- --test-threads=1
```

### Runtime Issues
```bash
# Enable backtraces
RUST_BACKTRACE=1 cargo run -- command

# Debug logging
RUST_LOG=debug cargo run -- command

# Trace all operations
RUST_LOG=trace cargo run -- command
```

## 📚 Additional Resources

- [Rust Book](https://doc.rust-lang.org/book/) - Rust fundamentals
- [Clap Documentation](https://docs.rs/clap/) - CLI argument parsing
- [Tokio Tutorial](https://tokio.rs/tokio/tutorial) - Async programming
- [Tracing Guide](https://tracing.rs/) - Structured logging
- [CUDA Documentation](https://docs.nvidia.com/cuda/) - CUDA toolkit reference