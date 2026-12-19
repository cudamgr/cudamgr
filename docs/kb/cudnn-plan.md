# cuDNN support: verified groundwork

Status: **not implemented**. This file records what was checked against NVIDIA's
servers on 2026-12-19, so the implementation starts from facts instead of a guess
about where cuDNN lives.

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
2. **`size` is a string, not a number** — `"726582316"`. Parsing it as `u64`
   directly will fail; the CUDA manifests use the same string convention, so
   check how `redist.rs` handles it before writing new code.
3. **Variants are keyed by CUDA major** (`cuda11`, `cuda12`), not by full version.
   A cuDNN build works with any CUDA 12.x, so selection is `major.minor → "cuda12"`.

Sizes: ~700 MB per variant, so this belongs behind an explicit command, never in
the default install.

## Design sketch (not built)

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
  versions the way the CUDA one does) — the directory listing at
  `compute/cudnn/redist/` returned `200` with 15 KB of HTML, so it is crawlable,
  but a JSON index was not confirmed.
- Whether `cudnn_samples` should ever be installed (probably not; the CUDA
  install excludes demos and docs for the same reason).
- TensorRT has no equivalent redist path that has been checked yet.
