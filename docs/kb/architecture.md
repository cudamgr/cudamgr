# Architecture

How one `cudamgr` invocation becomes a toolkit on disk. Read from this checkout,
crate version `0.1.1` (`Cargo.toml:3`). The other files assume this shape:
[install-pipeline.md](install-pipeline.md) opens up step 6 below,
[shell-activation.md](shell-activation.md) opens up `env`/`init`.

## Process entry

`src/main.rs:12` is the whole binary: `#[tokio::main] async fn main() -> ExitCode`.
Three things happen before any handler runs.

1. **Logging, to stderr, defaulting to `warn`.** `main.rs:16-17` builds an
   `EnvFilter` from `RUST_LOG` and falls back to `warn`, not `error`, so the
   pipeline's `tracing::warn!` lines (a missing checksum, an unreadable registry)
   are visible without configuration. `main.rs:20` attaches
   `.with_writer(std::io::stderr)`, because stdout carries command output,
   `cudamgr env` prints shell code there (`commands.rs:975`).
2. **clap parses** (`main.rs:23`). Usage errors exit 2 before any handler runs;
   `tests/cli_integration_test.rs:118-127` pins that code.
3. **The result becomes an exit code.** `Ok(())` → `ExitCode::SUCCESS`, `Err` →
   `report(&error)` then `ExitCode::from(1)` (`main.rs:25-31`, `EXIT_FAILURE` at
   `main.rs:9`). Exit 0 therefore means "the command did its job", not "CUDA works".

`report` (`main.rs:36`) prints `error: <Display>` on stderr, coloured only when
stderr is a TTY and `NO_COLOR` is unset (`main.rs:37-43`), then walks
`Error::source` and prints `  caused by: …` only when that text is not already
inside the outer message (`main.rs:48-56`). Several variants in `src/error.rs`
forward the inner message verbatim, so the dedup is load-bearing, not cosmetic.

## The clap surface

`Cli` holds one field, `command: commands::Command` (`src/cli/mod.rs:39-42`), with
`arg_required_else_help = true` (`cli/mod.rs:38`) and a fixed epilogue in
`AFTER_HELP` (`cli/mod.rs:13-24`). Dispatch is two hops, both in
`src/cli/commands.rs`: `Command::execute` (`:352`) → `CommandRouter::route`
(`:330`), which validates first (`:332`) and then matches to a handler (`:335-347`).

| Subcommand | Handler (definition, execute) | Notes |
|---|---|---|
| `doctor` | `DoctorHandler` `commands.rs:374`, `:386` | exit 1 only when status is `Incompatible` (`:436-443`) |
| `install` | `InstallHandler` `:601`, `:613` | traced below |
| `use` | `UseHandler` `:733`, `:745` | writes `active_version` (`:783-784`) |
| `list` | `ListHandler` `:1123`, `:1135` | registry plus detected system installs (`:1201-1202`) |
| `download` | `DownloadHandler` `:1333`, `:1345` | no extraction |
| `uninstall` | `UninstallHandler` `:1463`, `:1475` | refuses to delete outside the install dir (`:1509-1523`) |
| `env` | `EnvHandler` `:948`, `:960` | prints, never sets |
| `current` | `CurrentHandler` `:987`, `:991` | report only |
| `pin` | `PinHandler` `:1032`, `:1044` | writes `.cuda-version` |
| `init` | `InitHandler` `:1098`, `:1110` | prints the hook |
| `logs` | `LogsHandler` | Reads `<root>/logs/cudamgr.log`: `--lines`, `--path` (name the file), and `--follow` since 0.91.0, which prints the tail and then every line appended. `--follow` refuses `--json` and `--path`. |

`logs` is hidden and unimplemented. Never ask a user for its output, see
[triage.md](triage.md).

## Module map

```
 argv -> main.rs -> cli/  (Cli, CommandRouter, handlers)
                      |            |             |
                install/      config/       version/
                redist        session       registry
                downloader    types, path   VersionInfo
                      |            |             |
                      +------------+-------------+
                                   v
                      system/ (detectors, report) --> fsutil.rs
                                                      (atomic save, quarantine)
      every module returns crate::error::CudaMgrError
```

State ownership matters more than the arrows: `config/types.rs:38-47` derives
`~/.cudamgr` from `dirs::home_dir()` and refuses to fall back to the current
directory; the toolkit tree is `<home>/.cudamgr/versions` (`types.rs:60`), the
download cache `<home>/.cudamgr/cache` (`types.rs:61`), config
`<home>/.cudamgr/config.json` (`types.rs:103-106`), the registry
`<home>/.cudamgr/registry.json` (`version/registry.rs:24-34`) and the
compatibility cache (`system/compatibility.rs:135-145`), both through
`config::state_path`. Everything follows that one root on purpose; until 0.6.19 the
registry followed `dirs::data_local_dir()` and the cache was hardcoded to a Linux
path, so isolating `HOME` in CI moved half the state. See
[testing.md](testing.md) for the guard that keeps it fixed.

`system/` is a fan of independent detectors behind one trait
(`system/mod.rs:48-51`): GPU (`system/gpu.rs`), driver (`driver.rs`), compiler
(`compiler.rs`), distro (`distro.rs`), storage (`storage.rs`), security
(`security.rs`), installed toolkits (`cuda.rs`), plus `report.rs` composing them,
and `executable.rs` resolving tools by name (`system/mod.rs:6`). Detection is
best-effort only where it can be: the compiler and WSL sections are optional, and an
unmeasurable volume becomes an explicit unknown instead of an abort
(`report.rs:44-65`), but a failing distro or security detector still propagates.
`doctor` prints the report, then maps its status to an exit code (`commands.rs:427-454`).

## One install, end to end

`cudamgr install 12.6 --minimal`. Each numbered step names the function that runs.

1. `main.rs:23` `Cli::parse()` → `cli/mod.rs:45` `Cli::execute` →
   `commands.rs:352` `Command::execute` → `commands.rs:330`
   `CommandRouter::route`.
2. `commands.rs:332` `command.validate()` → `InstallArgs::validate` (`:87`) →
   `validate_version_string` (`:104`): two or three numeric segments, or exit 1
   with a format error.
3. `commands.rs:613` `InstallHandler::execute`. `VersionRegistry::load_or_create`
   (`:617` → `registry.rs:114`) reads `registry.json`; a corrupt file is moved
   aside and an empty registry is used (`registry.rs:58-72`).
4. `registry.rs:177` `find_version` short-circuits an already-installed version
   unless `--force` (`commands.rs:620-628`).
5. `commands.rs:92` `InstallArgs::profile()` → `InstallProfile::Minimal`.
6. `install/mod.rs:54` `DefaultInstaller::create_plan`: `redist.rs:25`
   `host_is_supported`; `CudaMgrConfig::load` + `ensure_directories`
   (`types.rs:74`, `:108`); `downloader.rs:25` `build_client`;
   `redist.rs:362` `resolve_version_to_redist_paths`, which tries `12.6.9` down to
   `12.6.0` (`redist.rs:106-120`) and returns the first with artifacts;
   `redist.rs:88` `extract_platform_artifacts` keeps only the `linux-x86_64`
   object; `redist.rs:266` `select_artifacts` applies the profile;
   `redist.rs:274` `total_size`; `install/mod.rs:78` composes
   `install_dir/12.6.3`.
7. `commands.rs:647-655` prints the plan; `--dry-run` returns here (`:657-660`);
   `:663-683` compares free space to three times the download; `:685-695` asks for
   confirmation only when stdin is a TTY and `-y` was not passed.
8. `install/mod.rs:92` `execute_plan`: create the prefix, then arm
   `InstallGuard` (`:126-129`), then per artifact `download_and_extract` (`:195`):
   `downloader.rs:79` `download_with_progress` (SHA256 checked at
   `downloader.rs:127`), then `install/mod.rs:282` `extract_and_merge` →
   `extract_tar_xz` (`:466`) or `extract_zip` (`:352`) → `merge_dir_into` (`:525`).
   The archive is unlinked whether extraction worked or not (`:267`).
9. `install/mod.rs:144-169` fetches `cuda_nvcc` if `bin/nvcc` is still absent, and
   fails if it remains absent afterwards.
10. `install/mod.rs:171` `ensure_lib64_symlink`, then `:172` `guard.armed = false`.
11. Back in the handler: `VersionInfo` is built (`commands.rs:700-708`), any prior
    entry removed (`:709-711`), `registry.save()` (`:713` →
    `registry.rs:81` → `fsutil.rs:16` temp file + rename) and the success lines
    print (`:715-728`).

Two habits this trace teaches: the registry write is the **last** thing that
happens, so a version on disk with no registry entry is normal after a crash; and
nothing in the path touches the system, `sudo`, or the parent shell.

See also: [invariants.md](invariants.md) for the properties this design must keep,
[platforms.md](platforms.md) for the branches guarded by `cfg`.
