# Install pipeline

From NVIDIA's manifest to a registry entry. [architecture.md](architecture.md) places this in
the program; [invariants.md](invariants.md) lists what must not regress.

## The redist manifest

The index is a directory listing at
`https://developer.download.nvidia.com/compute/cuda/redist/` (`src/install/redist.rs:13`), and
one JSON per **full** version sits beside it: `redistrib_12.6.3.json` (`redist.rs:127`). The
platform key is compile-time — `linux-x86_64` or `windows-x86_64` (`redist.rs:15-19`) — so
`host_is_supported` (`redist.rs:25-27`) gates the plan ([platforms.md](platforms.md)).

The JSON is an object whose top-level keys are components; `release_date`, `release_label` and
`release_product` are skipped (`redist.rs:95`), and every other key is read under the platform
key for `relative_path`, `sha256` and `size` (`redist.rs:66-84`). Checksums are lowercased,
and `size` may be a number or a string because some manifests publish it as text. A component
with no object for this host yields nothing (`redist.rs:67`), so one missing from a platform
is not an error.

`resolve_version_to_redist_paths` (`redist.rs:362`) turns `12.6` into candidates `12.6.9 …
12.6.0` (`redist.rs:106-120`), newest first, and takes the first whose manifest returns at
least one artifact (`redist.rs:376-386`). Failure names every candidate tried plus the last
transport error, so an offline machine says why (`redist.rs:388-394`).

## Building the plan

`InstallationPlan` (`src/install/mod.rs:17-29`) carries the full version, the artifacts with
checksums, `download_size: Option<u64>` and the install path; `download_url` is just the first
artifact's URL (`install/mod.rs:79`) and `required_driver`/`dependencies` are always empty
(`:87-88`).

`DefaultInstaller::create_plan` (`:54-90`) runs `host_is_supported` (`:59`),
`CudaMgrConfig::load` + `ensure_directories` (`:69-70`), `build_client` (`:72`), resolve
(`:73`), `select_artifacts` (`:76`), `total_size` (`:77`), and `install_dir/<full version>`
(`:78`). It writes nothing into the toolkit tree, so `--dry-run` prints the plan and returns
(`commands.rs:657-660`).

## Profiles

`InstallProfile` is `Minimal | Toolkit | Full` (`redist.rs:166-174`); `includes()` checks
`ALWAYS_SKIPPED` **first** (`redist.rs:237-239`), so no profile can opt back in.

| Constant | Members (verbatim) | Declared at |
|---|---|---|
| `ALWAYS_SKIPPED` | `nvidia_driver`, `nvidia_fs`, `cuda_documentation`, `cuda_demo_suite`, `fabricmanager`, `imex`, `nsight_compute`, `nsight_systems`, `cuda_nsight`, `cuda_gdb`, `cuda_nvvp`, `cuda_nvprof`, `libnvsdm`, `libnvidia_nscq` | `redist.rs:182-197` |
| `MINIMAL_COMPONENTS` | `cuda_nvcc`, `cuda_cudart`, `cuda_cccl`, `cuda_nvrtc`, `cuda_nvtx`, `cuda_profiler_api`, `cuda_driver` | `redist.rs:200-208` |
| `TOOLKIT_COMPONENTS` | `libcublas`, `libcufft`, `libcurand`, `libcusolver`, `libcusparse`, `libnvjitlink`, `libnpp`, `libnvjpeg`, `libnvfatbin`, `cuda_cupti`, `cuda_sanitizer_api` | `redist.rs:211-223` |

`--minimal` is `MINIMAL_COMPONENTS` only; the default adds the maths libraries
(`redist.rs:242-245`); `--full` is everything not `ALWAYS_SKIPPED` (`:241`). Matching is
name-or-`_`/`-`-suffix, never a substring (`:256-263`), so `cuda_cudart` cannot drag in a longer
key — pinned by `component_matching_is_not_a_substring_match` (`redist.rs:505`).

**One documentation drift.** [invariants.md](invariants.md) says `Minimal` and `Toolkit` exclude
`cuda_driver`; the code *includes* it (`redist.rs:207`). What is excluded is `nvidia_driver` and
`nvidia_fs` (`:183-184`) — the driver itself, not the stub library a toolkit links against. The
intent holds, the sentence names the wrong component.
`profiles_exclude_the_driver_and_heavy_tools` (`redist.rs:478`) pins all three profiles
against `nvidia_driver`, `nsight_compute` and `cuda_documentation`;
`minimal_profile_stays_small` (`:494`) pins `libcublas` as toolkit-only.

## Download and hash

`build_client` (`downloader.rs:25-39`) sets a user agent, `https_only(true)` so a redirect cannot
downgrade, a 15 s connect and 60 s read timeout (`downloader.rs:11-14`), at most five redirects.

`download_with_progress` (`:79`) refuses an artifact whose reported size exceeds 16 GiB
(`:17`, `:100-109`) and aborts mid-stream at the same ceiling (`:168-174`); a short body is an
error, not a truncated file (`:184-192`). Any failure removes the partial file (`:121-125`).

Two things to know before touching this:

- The streamed digest is **not** what gets compared. `stream_to_file` updates a
  `Sha256` while writing (`:159-179`) but never finalises it; verification is a
  second pass in `verify_sha256` (`:228-246`). Every archive is read twice, so the
  comment at `:76-78` ("costs no extra pass") describes something the code does
  not do. [invariants.md](invariants.md) states the guarantee correctly; the
  implementation just pays twice.
- A manifest entry with no `sha256` is not refused: it logs "integrity is
  protected by TLS only" and proceeds (`:129-134`). That invariant is absolute
  for `install.sh` (`install.sh:98-115`), not for an artifact with no checksum.

## Extraction

`extract_and_merge` (`install/mod.rs:282`) unpacks into a sibling staging dir `<archive
stem>_extract` (`:293`) by extension: `.zip` → `extract_zip` (`:295`), `.xz`/`.tar.xz` →
`extract_tar_xz` (`:297`), anything else is an error (`:299-305`). It then takes the single
top-level directory if there is one (`:322-332`) and, when that directory is literally `bin`,
`lib` or `include`, merges into `target/bin` etc. rather than `target` (`:336-345`) — that is
what keeps `nvcc` at `<prefix>/bin/nvcc` for both layouts. Staging is removed (`:348`).

Every entry path passes `safe_relative_path` (`:438-464`), which normalises `\` to `/`,
rejects `ParentDir`, `RootDir` and `Component::Prefix(_)` (`:449`) and re-checks the joined
path starts with the destination (`:457-463`). Zip: an unreadable entry name fails the install
(`:371-377`), symlink entries are skipped (`:381-384`), directory entries are created and
skipped (`:399-404`). Tar: `entry.unpack_in` does the traversal check (`:497`) and `tar`
strips setuid/setgid (`:475-476`). Both arms enforce `MAX_EXTRACTED_BYTES = 32 GiB` per
archive (`:13`, `:406-414`, `:488-496`).

Files land via `clear_existing` then `File::create` (`:421-427`). That is the 0444 `LICENSE`
fix: `clear_existing` (`:581-595`) removes an existing non-directory so the write starts from
nothing, because an owner cannot reopen a read-only file. The zip path and `merge_dir_into`
both use it; `extraction_replaces_a_read_only_file_from_an_earlier_component` (`:726`) pins
both.

`merge_dir_into` (`:525-554`) recurses: a directory is cleared-and-created then merged into
(`:535-540`), a file gets its parent created, its predecessor unlinked, the bytes copied
(`:547-550`). Components overlay in manifest iteration order, which is why a later `LICENSE`
wins.

`ensure_lib64_symlink` (`:513-519`) creates `lib64 -> lib` when `lib` exists and `lib64` does
not, because redist archives ship only `lib/` while build systems expect `lib64`. It is
Unix-only; on Windows the gate makes it a no-op (`:521-522`). Contrast `session.rs:193-207`,
which discovers `lib64`, `lib`, `lib32` at render time —
[shell-activation.md](shell-activation.md).

## Failure semantics

`InstallGuard` (`:561-572`) is armed before the first artifact (`:126-129`) and disarmed only
after `ensure_lib64_symlink` (`:171-172`). Its `Drop` deletes the prefix when armed
(`:566-571`), so a checksum mismatch, a dropped connection, a failed extraction **or the nvcc
fallback failing** (`:161-168`) leaves nothing behind rather than a tree a retry would merge
into. `a_failed_install_removes_the_partial_prefix` (`:777-801`) pins both cases. The registry is
written afterwards in the handler (`commands.rs:700-713`), so a rollback has no entry to undo.

## Where the cache lives

`cache_dir` is `<home>/.cudamgr/cache` (`config/types.rs:61`), created before the first download
(`install/mod.rs:115-120`); if config loading fails the fallback is `<install path>/../.cache/<version>`
(`:107-114`). An archive is cached as `<cache>/<artifact file name>` (`:210`) and unlinked straight after
extraction, success or failure (`:266-267`), so it holds bytes only during a run. `cudamgr download` is
the exception: it keeps files under `<data dir>/cudamgr/downloads` (`commands.rs:1365-1370`).

## Numbers the repo records

| Claim | Value | Measured on |
|---|---|---|
| `install 11.8 --minimal` | 71.3 MB across 6 components: 982.8 KB `cuda_cccl`, 892.5 KB `cuda_cudart`, 41.2 MB `cuda_nvcc`, 28.1 MB `cuda_nvrtc`, 47.1 KB `cuda_nvtx`, 15.8 KB `cuda_profiler_api` | Linux x86_64, Arch host, 2026-12-19, v0.1.1 (`docs/audits/release-v0.1.1.md` §3c) |
| `install 12.6 --minimal` | 82.5 MB across 6 components | **not measured** — README example output (`README.md:24-28`) |
