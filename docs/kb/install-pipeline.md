# Install pipeline

From NVIDIA's manifest to a registry entry. [architecture.md](architecture.md) places this in
the program; [invariants.md](invariants.md) lists what must not regress.

## The redist manifest

The index is a directory listing at
`https://developer.download.nvidia.com/compute/cuda/redist/` (`src/install/redist.rs:13`), and
one JSON per **full** version sits beside it: `redistrib_12.6.3.json` (`redist.rs:127`). The
platform key is compile-time. `linux-x86_64` or `windows-x86_64` (`redist.rs:15-19`), so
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

`InstallProfile` is `Minimal | Toolkit | Full` (`redist.rs:196-203`); `includes()` checks
`ALWAYS_SKIPPED` **first** (`redist.rs:296-298`), so no profile can opt back in.

| Constant | Members (verbatim) | Declared at |
|---|---|---|
| `ALWAYS_SKIPPED` | `nvidia_driver`, `nvidia_fs`, `cuda_documentation`, `cuda_demo_suite`, `fabricmanager`, `imex`, `nsight_compute`, `nsight_systems`, `cuda_nsight`, `cuda_gdb`, `cuda_nvvp`, `cuda_nvprof`, `libnvsdm`, `libnvidia_nscq` | `redist.rs:210-225` |
| `MINIMAL_COMPONENTS` | `cuda_nvcc`, `cuda_cudart`, `cuda_crt`, `cuda_cccl`, `cccl`, `libnvvm`, `cuda_nvrtc`, `cuda_nvtx`, `cuda_profiler_api` | `redist.rs:249-259` |
| `TOOLKIT_COMPONENTS` | `libcublas`, `libcufft`, `libcurand`, `libcusolver`, `libcusparse`, `libnvjitlink`, `libnpp`, `libnvjpeg`, `libnvfatbin`, `cuda_cupti`, `cuda_sanitizer_api` | `redist.rs:262-274` |

`--minimal` is `MINIMAL_COMPONENTS` only; the default adds the maths libraries
(`redist.rs:242-245`); `--full` is everything not `ALWAYS_SKIPPED` (`:241`). Matching is
name-or-`_`/`-`-suffix, never a substring (`:256-263`), so `cuda_cudart` cannot drag in a longer
key, pinned by `component_matching_is_not_a_substring_match` (`redist.rs:505`).

**One entry used to select nothing.** The list carried `cuda_driver`, which is not a key in
any manifest this was checked against (11.8.0, 12.6.3, 13.5.1), so it was dead and made
[invariants.md](invariants.md) describe a component that does not exist. 0.12.2 removed it.
What is excluded is `nvidia_driver` and `nvidia_fs` (`:211-212`), the driver itself, and the
stub `libcuda.so` a build links against ships in `cuda_cudart`.
`profiles_exclude_the_driver_and_heavy_tools` (`redist.rs:544`) pins all three profiles
against `nvidia_driver`, `nsight_compute` and `cuda_documentation`;
`minimal_profile_stays_small` (`:560`) pins `libcublas` as toolkit-only.

### CUDA 13 moved three components out from under the minimal set

A component that is not in the manifest is skipped in silence, so a renamed key does not
fail, it just stops installing its files. 13.0 renamed or split three of them, and the
first `nvcc` a user ran reported it:

| Needed | 12.x lives in | 13.x lives in | Without it |
|---|---|---|---|
| `include/crt/host_config.h` | `cuda_cudart` | `cuda_crt` | `crt/host_config.h: No such file or directory` |
| `nvvm/bin/cicc` | `cuda_nvcc` | `libnvvm` | `nvvm/bin/cicc: No such file or directory` |
| Thrust, CUB, libcu++ | `cuda_cccl` | `cccl` | missing C++ headers, not a compile failure at once |

Both namings are listed rather than branching on the version, because presence in the
manifest is what selects a component and a name a release does not have costs nothing.
`minimal_profile_covers_the_cuda_13_manifest_split` (`redist.rs:578`) pins all six.

Measured end to end on 2026-12-21, after the fix, with a sandbox `HOME`:

```
$ cudamgr install 13.5 --minimal
✅ CUDA 13.5.1 installed successfully at .../versions/13.5.1
$ nvcc -o hello hello.cu && ./hello
cudamgr compiled and ran on the GPU: 2
```

Before it, the same install produced `crt/host_config.h: No such file or directory`, then
`nvvm/bin/cicc: No such file or directory`. Neither was visible in `list`, `verify` or
`doctor`, which is the lesson: only compiling a kernel catches a component split, so the
weekly job in `.github/workflows/upstream.yml` now installs and compiles on 12.6.3 and on
13.5.1 instead of pinning 12.6.3 alone.

## Download and hash

`build_client` (`downloader.rs:61-83`) sets a user agent, `https_only(true)` so a redirect cannot
downgrade, a 15 s connect and 60 s read timeout (`downloader.rs:30-35`), at most five redirects.
Artifact requests additionally send `Accept-Encoding: identity`, because a byte offset only means
the same thing on both ends when nothing transcodes the body.

A transfer writes to `<destination>.part` and never to the destination itself, so a file at the
final path is always complete (`part_path`, `:256`). A non-empty `.part` is resumed:

- `range_header_value` (`:266`) emits `Range: bytes=<len>-` and nothing at all for an empty part.
- `parse_content_range` (`:291`) parses `bytes <start>-<end>/<total>`, rejecting `bytes */N`,
  another unit, a backwards range, and a range that extends past its representation.
- `placement` (`:371`) then decides: a 200 is `Restart` (the server ignored the range, so the
  bytes on disk go), a 206 whose `start` equals the length on disk is `Resume`, a 206 whose
  `start` is 0 is also `Restart`, and anything else is `Unusable`, that attempt is failed and
  the prefix discarded rather than appending bytes at an offset nothing justifies.

The digest covers the whole artifact exactly once. `PartFile::open_resumed` (`:559`) hashes the
prefix that is already on disk into the same `Sha256` the new bytes go to, so a resumed transfer
produces the digest of the complete file (`Transfer::run`, `:661`). Nothing re-reads the finished
archive: the digest is finalised in `PartFile::seal` and compared by `check_digest` (`:836`).
`verify_sha256` (`:859`) remains for callers holding a file they did not download.

Sizes stay enforced in three places: an artifact whose advertised length exceeds 16 GiB is refused
before a byte is read; the stream aborts mid-transfer at the same ceiling (`Transfer::run`, `:661`; `MAX_ARTIFACT_BYTES`
at `:38`); and the final length must equal the manifest `size` when one is published, or the length
the headers implied otherwise. A manifest size the server contradicts is a `Permanent` failure,
the artifact on offer is not the one whose checksum we hold, while a body that arrives short is
`Transient`, because that is precisely what a resume fixes.

Retries (`:135`) are three attempts with 500 ms then 1 s of backoff (`retry_backoff`, `:443`).
`Failure` carries the decision with the error: I/O, connection reset, timeout, 408, 429 and 5xx are
transient and keep the `.part`; 404 and friends, a checksum mismatch, a size violation and a rename
that fails after a complete transfer are permanent. The last one is deliberate, the bytes are
already whole, and retrying would ask for a range at the full length, take a 416, and discard the
download. A checksum mismatch deletes the `.part` **and** the destination (`Transfer::publish`,
`:791`), because bytes that failed verification must not survive to be resumed from.

A manifest entry with no `sha256` is still not refused: it logs "integrity is protected by TLS
only" and proceeds. That invariant is absolute for `install.sh` (`install.sh:98-115`), not for an
artifact with no checksum.

## The progress line

`install`, `cudnn install` and `tensorrt install` download through one renderer
(`src/install/progress.rs`) instead of three copies of the same closure. The copy was the
problem: the same 150 ms throttle and the same `Option<u64>` percentage arithmetic existed
three times, and the three had already drifted on what preceded the numbers.

The line is written to stderr, only when stderr is a terminal, at most every 150 ms and
always on the final chunk:

```text
  [4/6] cuda_nvrtc-linu….6.85-archive.tar.xz  87.0%  28.5 MB / 32.8 MB  8.0 MB/s  ETA 00:01
```

Percentage, transferred and total, throughput, and how long is left. Throughput and the
estimate are the reason it exists: a TensorRT wheel is over 4 GB, and a percentage that
inches up says nothing about whether to wait. A long filename is cut in the middle so the
start and the extension both survive, which keeps the redraw on one row.

The first call always draws, even inside the throttle window. That call carries the resume
offset, and a download that picks up at 80% must say 80% before it says anything else; the
first version of this module swallowed exactly that report.

A redirected stream draws nothing: measured with `install ... > log 2>&1`, zero `\r` bytes
and zero rate lines. A progress line in a log is one enormous line, and CI has no human
waiting on a percentage.

## Extraction

`extract_and_merge` (`install/mod.rs:282`) unpacks into a sibling staging dir `<archive
stem>_extract` (`:293`) by extension: `.zip` → `extract_zip` (`:295`), `.xz`/`.tar.xz` →
`extract_tar_xz` (`:297`), anything else is an error (`:299-305`). It then takes the single
top-level directory if there is one (`:322-332`) and, when that directory is literally `bin`,
`lib` or `include`, merges into `target/bin` etc. rather than `target` (`:336-345`), that is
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
which discovers `lib64`, `lib`, `lib32` at render time,
[shell-activation.md](shell-activation.md).

## Failure semantics

`InstallGuard` (`:561-572`) is armed before the first artifact (`:126-129`) and disarmed only
after `ensure_lib64_symlink` (`:171-172`). Its `Drop` deletes the prefix when armed
(`:566-571`), so a checksum mismatch, a dropped connection, a failed extraction **or the nvcc
fallback failing** (`:161-168`) leaves nothing behind rather than a tree a retry would merge
into. `a_failed_install_removes_the_partial_prefix` (`:777-801`) pins both cases. The registry is
written afterwards in the handler (`commands.rs:700-713`), so a rollback has no entry to undo.

### What `--force` deletes, and why it says so now

`execute_plan` removes the destination tree before extracting, deliberately: extraction only
overwrites the files an archive contains, so `--full` followed by `--minimal --force` would
otherwise keep the full components on disk while claiming to be minimal. The prefix that
exists after a run is the prefix that run produced.

The cost is that anything merged into that tree goes with it, and merging is exactly what
`cudnn install` does. 0.13.0 shipped `cudnn remove`, which made this visible: the removal had
a record to read, and the reinstall did not consult it. Measured on a real install, before
the fix:

```
$ cudamgr cudnn install 9.17 --cuda 13.5.1     # 53 files, 1.1 GB
$ cudamgr install 13.5 --minimal --force --yes
✅ CUDA 13.5.1 installed successfully ...      # the 1.1 GB was gone, unmentioned
```

The handler now reads `.cudamgr-cudnn.json` from the target before it plans the download,
warns with the version, the file count and a working restore command, folds the loss into the
interactive question, and repeats it afterwards:

```
⚠️  CUDA 13.5.1 is being reinstalled, and this also deletes the cuDNN 9.17.1.4 merged into
    it (3 files). Put it back with: cudamgr cudnn install 9.17 --cuda 13.5.1
✅ CUDA 13.5.1 installed successfully at .../versions/13.5.1
⚠️  The cuDNN 9.17.1.4 that was merged into this tree went with the old tree. Put it back
    with: cudamgr cudnn install 9.17 --cuda 13.5.1
```

The suggested command prints the `X.Y` form because that is what `cudnn install` accepts; a
record holds the four part `9.17.1.4`, and suggesting that string would fail.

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
| `install 12.6 --minimal` | 82.5 MB across 6 components: 47.7 MB `cuda_nvcc`, 32.8 MB `cuda_nvrtc`, 1.1 MB `cuda_cudart`, 47.4 KB `cuda_nvtx`, 15.8 KB `cuda_profiler_api`, plus 0.93 MB `cuda_cccl` | Linux x86_64, Arch host, 2026-12-20, v0.5.8 musl (`docs/audits/first-run.md`) |

## How the binary reaches a user

Four channels, and only three of them work today. This is worth writing down
because the fourth is configured and waiting on one thing outside the repo.

**`install.sh` / `install.ps1`** resolve `/releases/latest` and download
`cudamgr-<target>`, the extension-less prefix asset, not the archive. Linux
defaults to `x86_64-unknown-linux-musl` and `CUDAMGR_LIBC=gnu` opts into the
native build; Windows takes `cudamgr-x86_64-pc-windows-msvc.exe`. Both verify
against `SHA256SUMS` and abort on mismatch (`invariants.md`).

**Direct download.** Every release publishes, per target, a bare binary and a
tarball (or `.zip` on Windows) holding `cudamgr` or `cudamgr.exe` at the root
next to `LICENSE`. The archives have **no version in the filename**,
`cudamgr-x86_64-unknown-linux-musl.tar.gz`, not `cudamgr-0.5.10-…`. That is not
the shape most tools assume, which is the whole reason the next channel needs
config.

**`cargo install --path .`** from a checkout, for contributors and for anyone
whose platform has no prebuilt asset.

**`cargo binstall cudamgr`**, configured in `Cargo.toml` under
`[package.metadata.binstall]`, **inactive until the crate is published to
crates.io**, because binstall reads that metadata from the registry. The
overrides exist for two specific reasons: binstall's default URL template is
`{name}-{version}-{target}`, which 404s against our version-less asset names, and
Windows needs `pkg-fmt = "zip"` while Unix takes the default `.tar.gz`.

Verified 2026-12-20 against the v0.5.10 release rather than assumed: the template
resolves for all three targets (`musl`, `gnu`, `windows-msvc` → HTTP 200), the
declared `bin-dir` member exists in each archive and runs
(`cudamgr 0.5.10` from the tarball; a `PE32+ … x86-64` image from the zip), and an
unsupported target (`aarch64-unknown-linux-gnu`) returns 404, so binstall fails
the download and says so instead of silently building from source.

What that does **not** prove is the binstall run itself, there is no registry
entry to read the metadata from yet. When the crate is published, the check is
`cargo binstall cudamgr --dry-run` on a clean host, then the same on Windows. Do
not add `cargo binstall` to the README install section before that passes; it
currently describes a channel that does not work, and the README is the first
thing a stranger reads.

## What a finished tree says about itself

The last thing an install does, after the files are in place and the `lib64` symlink
exists, is write `.cudamgr-toolkit.json` into the tree:

```json
{
  "schema": 1,
  "version": "12.6.3",
  "profile": "minimal",
  "artifacts": 6,
  "installed_at": "2026-12-21T10:14:28.585866846+00:00"
}
```

Why a file rather than a registry column: the registry is global state that a user can
edit and that an old build can rewrite, while the tree is the thing being described. A
record that travels with the tree also survives being copied to another machine, which
is how people move a toolkit to a box with no network.

Three rules, each one a decision:

- **It is written last.** A marker means "this install finished". A crash mid-extract
  leaves a tree without one, and that is the useful signal.
- **Its absence is not an error.** Every tree installed before 0.6.17 has no marker.
  `list --verbose` prints `not recorded`, which is honest, instead of guessing a profile.
- **A write failure does not fail the install.** The toolkit is installed and usable,
  and losing a provenance file is not worth failing a 90 second command. It logs a
  warning.

Nothing is trusted from the marker that could be checked another way. It records; it
does not authorise. `uninstall` still decides what to delete from the registry path and
its own component checks.

## The archives a finished install leaves, and who may delete them

`<root>/downloads/<full version>/` holds every artifact of a version once `download` has run,
and an `install` that used them leaves them where they are. On a real 12.6.3 tree that is
about 3 GB, which makes it the largest reclaimable thing on a machine that has installed one
or two toolkits.

`gc` could not see them until 0.64.0: it walked `downloads/` for `.part` files and answered
"nothing to reclaim" while three gigabytes of finished archives sat beside them.

The rule that decides whether they may go is the marker above, not the registry:

| State of the tree | The archives | Why |
|---|---|---|
| marker present, tree on disk | `gc --yes --include-archives` may take them | the install finished, and the tree holds the unpacked toolkit |
| no marker | kept, with the reason printed | the install may have died mid-extract, and these bytes may be the only copy |
| tree gone | kept | a reinstall reads them instead of the network |
| no registry entry | kept | nothing on this machine claims that version |

The flag is separate from `--yes` for the same reason `--include-partials` is: both are bytes
someone waited for, one as a resume point and one as an offline reinstall. `--yes` alone takes
the unregistered trees and leaves both.

`doctor` prints the total as `Reclaimable:` from the same function, and `doctor --json`
carries it as `reclaimable_archives_bytes`, so the two commands cannot disagree about what a
`gc` would free.

## The download cache is read

An install fetches each artifact into `<root>/cache`, extracts it, and deletes it: never
leave multi-gigabyte files behind. `download` writes the same archives into a different
tree, `<root>/downloads/<full version>/`, and until 0.22.0 nothing read them back. So
`cudamgr download 11.8` followed by `cudamgr install 11.8` fetched bytes that were already
on disk, which made the command useful only for "put these files somewhere I can see".

Now the install looks in `<root>/downloads/<full version>/` before it opens a connection,
and uses an archive in place when it verifies. In place means no copy and no delete: the
file is the user's, and the extraction reads it where it lies. Verification is the same
digest check the transfer would have done, so a stale or truncated archive is fetched
again rather than trusted, and the size is checked when the manifest publishes one.

Measured: an interrupted `download 11.8` had left 21 finished archives. A minimal install
needed six of them:

```console
$ cudamgr install 11.8 --minimal --yes
  [1/6] cuda_cccl-linux-x86_64-11.8.89-archive.tar.xz (from the download cache, verified)
  [2/6] cuda_cudart-linux-x86_64-11.8.89-archive.tar.xz (from the download cache, verified)
  [3/6] cuda_nvcc-linux-x86_64-11.8.89-archive.tar.xz (from the download cache, verified)
  [4/6] cuda_nvrtc-linux-x86_64-11.8.89-archive.tar.xz (from the download cache, verified)
  [5/6] cuda_nvtx-linux-x86_64-11.8.86-archive.tar.xz (from the download cache, verified)
  ...
$ ls downloads/11.8.0 | wc -l
21
```

Nothing was transferred for those five, and nothing was deleted: 21 archives before, 21
after. The same skip applies one level lower, in `PackageDownloader::complete_at`, so a
re-install or a resumed `download` does not re-fetch a file whose digest already matches.
A file with no published digest is never treated as complete, because "it exists" is not a
reason to trust several hundred megabytes of anything.

## Offline, and what it still needs

The manifest is the map: it names every artifact, its URL and its digest, so without it an
install cannot start even with every byte on disk. Each successful fetch is now cached at
`<root>/cache/manifests/redistrib_<full version>.json`, and a failed fetch falls back to it
with one line saying so. The fallback is safe: a stale manifest still pins digests, so its
entries either match the published bytes or fail verification. What it cannot do is invent
an artifact that was never downloaded.

Measured on a sandbox whose `CUDAMGR_MIRROR` pointed at a closed port, with the manifests
cached and 21 archives from an earlier `download 11.8`:

```console
$ CUDAMGR_MIRROR=https://127.0.0.1:1 cudamgr install 11.8 --minimal --yes
ℹ️  Installing CUDA version 11.8
  NVIDIA's index is unreachable; using the cached manifest for 11.8.0. Artifacts still
  have to match their published digests.
  [1/6] cuda_cccl-...tar.xz (from the download cache, verified)
  ...
$ cudamgr verify 11.8
✅ CUDA 11.8.0 works
```

So the recipe for a machine that cannot reach NVIDIA is: run `cudamgr download <version>`
somewhere that can, copy `<root>/downloads/<full version>/` **and**
`<root>/cache/manifests/` to the same paths on the target, then install there.

What it still needs: the first run must have had a network once, because that is when the
manifest is cached. A machine that never saw NVIDIA needs the two directories copied, and
`list --available` falls back to the built-in registry, as it always did.
