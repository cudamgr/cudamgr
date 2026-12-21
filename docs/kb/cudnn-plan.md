# cuDNN support

Status: **implemented** in `src/install/cudnn.rs`, see [What was built](#what-was-built).
This file records what was checked against NVIDIA's servers on 2026-12-19, so the
implementation started from facts instead of a guess about where cuDNN lives.

## What was verified

cuDNN is **not** in the CUDA redistrib manifest. `redistrib_12.6.3.json` has 45
keys and none of them is cuDNN, so `InstallProfile` can never find it there.

cuDNN has its own manifest, in the same format:

```
https://developer.download.nvidia.com/compute/cudnn/redist/redistrib_9.5.0.json
```

`HTTP 200`, 3311 bytes. Its shape:

```json
{
  "release_date": "...",
  "release_label": "...",
  "release_product": "...",
  "cudnn": {
    "name": "NVIDIA CUDA Deep Neural Network library",
    "version": "9.5.0.50",
    "cuda_variant": ["11", "12"],
    "license": "...",
    "license_path": "...",
    "linux-x86_64": {
      "cuda11": { "relative_path": "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda11-archive.tar.xz",
                  "sha256": "cf7387fd…670f", "md5": "…", "size": "726582316" },
      "cuda12": { "relative_path": "cudnn/linux-x86_64/cudnn-linux-x86_64-9.5.0.50_cuda12-archive.tar.xz",
                  "sha256": "86e4e4f4…e032d", "md5": "…", "size": "733945140" }
    },
    "windows-x86_64": {
      "cuda11": { "relative_path": "cudnn/windows-x86_64/…_cuda11-archive.zip", "sha256": "989f3577…e756", "size": "546204270" },
      "cuda12": { "relative_path": "cudnn/windows-x86_64/…_cuda12-archive.zip", "sha256": "2c7cf19f…", "size": "…" }
    },
    "linux-sbsa": { … }, "linux-aarch64": { … }
  },
  "cudnn_samples": { … }
}
```

Three properties matter:

1. **`sha256` is published per artifact**, so the existing verification gate
   works unchanged. `Artifact` already carries `sha256`, `size` and
   `relative_path`; only the manifest fetch and the key layout differ.
2. **`size` is a string, not a number**. `"726582316"`. Parsing it as `u64`
   directly will fail; the CUDA manifests use the same string convention, so
   check how `redist.rs` handles it before writing new code.
3. **Variants are keyed by CUDA major** (`cuda11`, `cuda12`), not by full version.
   A cuDNN build works with any CUDA 12.x, so selection is `major.minor → "cuda12"`.

Sizes: ~700 MB per variant, so this belongs behind an explicit command, never in
the default install.

## What was built

`cudamgr cudnn install <version> [--cuda <version>]`, backed by
`src/install/cudnn.rs` and wired up in `src/cli/commands.rs`:

- the manifest is `redistrib_<x.y.z>.json`; `9.5` tries `9.5.9 … 9.5.0` newest
  first, and a four-part `9.5.0.50` names `9.5.0` and must match the
  `cudnn.version` inside it;
- all four platform objects are parsed; the target platform comes from the build
  target (`linux-x86_64`, `windows-x86_64`, `linux-aarch64`, with `linux-sbsa` as
  the aarch64 fallback, since a build cannot tell those two apart);
- the variant comes from the target CUDA major (`cuda12` for `12.x`); a missing
  variant fails with a message that names the majors the release publishes;
- `size` is parsed as a `u64` from the published string, and an unparsable size is
  a hard error rather than a zero; an entry without a usable `sha256` is refused;
- the archive is downloaded and verified through `PackageDownloader` (the one
  streamed-digest comparison), extracted by `extract_archive` (the CUDA path's
  `safe_relative_path`, symlink and byte-budget guards), and only then merged,
  a journaled merge that puts back every file it replaced, so a failed download,
  a checksum mismatch or a failed merge all leave the toolkit as it was;
- **layout:** `include/cudnn*.h` and `lib/libcudnn*` are merged into the CUDA
  version directory itself rather than the `cudnn/<version>/` subdirectory
  sketched below. `library_dirs()` only looks at `lib64`/`lib`/`lib32`, so a
  subdirectory would need the second activation mechanism this feature exists to
  avoid. `cudnn list` reports what is installed from
  `<cuda-dir>/.cudamgr-cudnn.json`, never by guessing from file names.

Re-checked against NVIDIA's servers on 2026-12-19 while implementing:
`redistrib_9.5.0.json` and `redistrib_9.5.1.json` both exist (9.5.1.17, released
2024-10-25, 710.2 MB for `cuda12`); `linux-aarch64` publishes `cuda12` only, so
`cuda_variant` and the per-platform keys really do differ. The first 4 MB of the
9.5.0.50 `cuda12` archive decode to a single wrapper directory,
`cudnn-linux-x86_64-9.5.0.50_cuda12-archive/`, containing `lib/`. **A full archive
download was not run** while implementing, that is still unverified.

## Adding it is not enough: removing it, and replacing it

0.13.0 closed the gap that made `cudnn install` a one way door. Until then a user could
merge cuDNN into a toolkit but not take it out, and `tensorrt remove` had existed since
0.11.0, so the asymmetry was ours.

The obstacle is the same one TensorRT had: cuDNN lands in `include/` and `lib/`, which the
toolkit also owns, so "delete everything matching `libcudnn*`" is a pattern match against a
directory full of things this tool did not write. The fix is the same one TensorRT got:
**record what was written.** `CudnnMetadata::files` holds every path the merge wrote,
relative to the toolkit, and `plan_removal` will only ever delete paths from that list,
after refusing anything that is not a plain relative path inside the tree.

The merge already had the information. `MergeJournal` tracks created and replaced paths so
it can roll a failed merge back; `written_relative` turns that same list into the record,
minus the record file itself.

Two consequences that were found by running it rather than reading it:

- **A record from before 0.13.0 names no files.** Removal refuses with a message naming the
  version boundary and the directories, rather than guessing. Reinstalling with 0.13.0 or
  later writes a record that can be removed.
- **Replacing one version with another used to leave the old files behind.** Installing
  9.13 over 9.17 and then removing 9.17 left eight `libcudnn*.so.9.13.1` files, 439 MB,
  held by nothing. `prune_replaced_files` now runs after a successful merge and deletes the
  previous record's paths that the new merge did not write. It runs after the commit, not
  before, because before the commit the journal can still restore the old version and
  deleting its files would make that rollback a lie.

Measured on 2026-12-22 against real installs, in one sandbox `HOME`:

```
$ cudamgr cudnn install 9.17 --cuda 13.5.1
  Merging cuDNN 9.17.1.4 (cuda13) into .../versions/13.5.1 ...
  Removed 8 files from the cuDNN 9.13.1.26 it replaced, 439.4 MB freed
✅ cuDNN 9.17.1.4 (cuda13) installed into CUDA 13.5.1

$ cudamgr cudnn remove --dry-run
  Delete     53 files, 1.1 GB

$ cudamgr cudnn remove --yes
✅ cuDNN 9.17.1.4 removed from CUDA 13.5.1
  53 files deleted, 1.1 GB freed
```

After the removal the toolkit still compiled and ran a kernel
(`cudamgr compiled and ran on the GPU: 2`), `cudnn list` reported "no cuDNN", and no
`libcudnn*` or `include/cudnn*` file remained. Before it, `include/cuda.h` and
`lib/libcudart.so` were in the same directories and were untouched, which is the whole
point of recording names instead of matching patterns.

## Design sketch (superseded)

The subdirectory layout below was not used; see [What was built](#what-was-built).

- `cudamgr cudnn install 9.5 --cuda 12.6` resolves the cuDNN manifest, picks the
  variant matching the CUDA major version, verifies SHA256 through the existing
  downloader, and extracts with the same `safe_relative_path` guards.
- Layout: `~/.cudamgr/versions/<cuda>/cudnn/<cudnn-version>/`, so
  `library_dirs()` and `env` already put it on `LD_LIBRARY_PATH` when the CUDA
  version is active. No second activation mechanism.
- `cudamgr cudnn list` shows installed cuDNN versions and which CUDA version each
  is paired with.
- The archive's top level is `cudnn-linux-x86_64-<v>_cuda12-archive/`, mirroring
  the CUDA archives, so `merge_dir_into` applies unchanged.

## Why this matters more than another CUDA version

PyTorch, TensorFlow and JAX all need cuDNN, and today the only ways to get it are
a login-gated `.deb`, a conda environment, or a container. A version manager that
installs CUDA **and** cuDNN into a user prefix, verified, with no root, is the
first one that can actually replace conda for a working ML setup. That is the
feature that takes this from "useful CLI" to "the thing you tell a colleague
about".

## What is still unknown

- Where the cuDNN manifest index lives (whether `redist/` has an index listing
  versions the way the CUDA one does), the directory listing at
  `compute/cudnn/redist/` returned `200` with 15 KB of HTML, so it is crawlable,
  but a JSON index was not confirmed.
- Whether `cudnn_samples` should ever be installed (probably not; the CUDA
  install excludes demos and docs for the same reason).
- TensorRT has no equivalent redist path that has been checked yet.
