# TensorRT support

Status: **not implemented**, and not implementable by copying the cuDNN plan.
This file records what was fetched from NVIDIA's servers on 2026-12-20 so the
next person does not repeat the probe. The short version:

- **There is no TensorRT redistrib manifest.** Every `redistrib_<version>.json`
  candidate returned `404`; the `compute/tensorrt/` path does not exist at all.
- TensorRT ships as **pip wheels**, **login-gated `.tar.gz`**, and an **NGC
  container**. Only the pip wheels are usable without root *or* a login: the
  tarballs redirect to `/login`, and the container pulls anonymously but needs a
  container runtime.
- The pip wheels carry a published `sha256` per file and are plain ZIPs, so a
  no-root, verified install is possible — **but only of the runtime**, not the
  SDK: no C++ headers and no `trtexec`.

## What was verified

### 1. The manifest hunt — all 404

The cuDNN pattern ([cudnn-plan.md](cudnn-plan.md)) is a manifest under a
product directory. TensorRT has no such directory. Two anchors are included to
show the server was answering normally.

| URL | Code | Bytes |
|---|---|---|
| `…/compute/cudnn/redist/redistrib_9.5.0.json` *(anchor)* | `200` | 3311 |
| `…/compute/cuda/redist/redistrib_12.6.3.json` *(anchor)* | `200` | 49142 |
| `…/compute/tensorrt/redist/redistrib_10.7.0.json` | `404` | 10 |
| `…/compute/tensorrt/redist/redistrib_10.13.0.json` | `404` | 10 |
| `…/compute/tensorrt/redist/redistrib_8.6.1.json` | `404` | 10 |
| `…/compute/tensorrt/redistrib_10.0.1.json` | `404` | 10 |
| `…/compute/tensorrt/redistrib_8.6.1.json` | `404` | 10 |
| `…/compute/machine-learning/tensorrt/redistrib_8.6.1.json` | `404` | 343 |
| `…/compute/machine-learning/tensorrt/redist/redistrib_8.6.1.json` | `404` | 370 |
| `…/compute/tensorrt/` | `404` | 14762 |
| `…/compute/tensorrt/redist/` | `404` | 14769 |
| `…/compute/machine-learning/tensorrt/` | `404` | 14779 |

(`…` = `https://developer.download.nvidia.com`.)

The two `404` dialects are worth knowing, because byte count is how you tell
them apart: a **10-byte** body is Akamai's own empty 404 (the path does not
exist in the origin store), while a **~14.7 KB** body is a `307` to
`developer.nvidia.com/w/<path>` that ends in a marketing "Page Not Found".
The former means "wrong filename"; the latter means "wrong product directory".

There is **no global index** to enumerate products from: `…/compute/` itself
`307`s to `developer.nvidia.com/w/compute/` and returns `404` (14753 bytes).
Directory indexes are auto-generated per product and do exist for the products
that have manifests:

| URL | Code | Bytes |
|---|---|---|
| `…/compute/cudnn/redist/` | `200` | 15260 |
| `…/compute/cuda/redist/` | `200` | 18149 |
| `…/compute/nvidia-driver/redist/` | `200` | 24018 |

So the set of manifest-bearing products observed is
`{cuda, cudnn, nvidia-driver}`. TensorRT is not one of them.

### 2. How TensorRT actually ships

NVIDIA's own installation guide
(`https://docs.nvidia.com/deeplearning/tensorrt/latest/installing-tensorrt/installing.html`,
`200`, 57681 bytes) publishes this comparison, quoted verbatim:

| Method | Best For | Requires Root | C++ Headers | Multi-Version |
|---|---|---|---|---|
| pip (Python) | Python development | No | **No** | Yes (venv) |
| Debian/RPM | System-wide | **Yes** | Yes | No |
| Tar/Zip | Multiple versions | No | Yes | Yes |
| Container (NGC) | Isolated environments | Docker access; initial setup may require administrator privileges | Yes | Yes |

and states plainly: *"Pip wheels do not include `trtexec`. C++ headers
(`NvInfer.h` and friends), included with every method except pip."*

That is the whole trade-off in one table: the only method that is both
root-free **and** gives headers is tar/zip — and tar/zip is the login-gated one.

#### 2a. `.tar.gz` — gated behind an NVIDIA login

Every TensorRT tarball lives under `…/compute/machine-learning/tensorrt/secure/`
and is refused:

```
…/compute/machine-learning/tensorrt/secure/8.6.1/tars/TensorRT-8.6.1.6.Linux.x86_64-gnu.cuda-12.0.tar.gz
…/compute/machine-learning/tensorrt/secure/10.7.0/tars/TensorRT-10.7.0.23.Linux.x86_64-gnu.cuda-12.8.tar.gz
…/compute/machine-learning/tensorrt/secure/10.13.0/tars/TensorRT-10.13.0.35.Linux.x86_64-gnu.cuda-12.9.tar.gz
```

All three behave identically: `302 → /403.html`, then `307 →
https://developer.nvidia.com/w/403.html`, final `200` with **3220 bytes of
`text/html`**. This is the nasty case for a downloader — following redirects
turns a hard failure into a `200` with an error page. A naive fetch would
"successfully" save 3 KB of HTML as a tarball, and any size check based on the
manifest (which does not exist) would never notice.

It is a real authentication gate, not hotlink protection: sending a browser
`User-Agent` **and** `Referer: https://developer.nvidia.com/tensorrt/download`
still yields the same `200`/3220-byte `/403.html`. And the download page itself
proves the requirement:

```
https://developer.nvidia.com/tensorrt/download  →  200, 11914 bytes, FINAL = https://developer.nvidia.com/login
```

The `secure/` directory listings are `403` too (`…/secure/` 13509 bytes,
`…/secure/10.13.0/` 13517 bytes), so tarballs cannot even be enumerated without
a session. The newer path shape does not help either:
`https://developer.nvidia.com/downloads/compute/machine-learning/tensorrt/secure/10.7.0/tars/…`
returns `404` (14859 bytes).

#### 2b. pip — reachable, no account, checksums published

NVIDIA runs its own PEP 503 index at `pypi.nvidia.com`. Every link carries a
`#sha256=` fragment:

```html
<a href="tensorrt_cu12-11.5.0.63.tar.gz#sha256=ab3004a957717d5237aa0b71d8eab5bf2c143bf4a7256369e2ab2c5bb083e305">…</a>
```

| Index | Code | Bytes | Files |
|---|---|---|---|
| `https://pypi.nvidia.com/tensorrt-cu12/` | `200` | 19496 | 33, all `.tar.gz` (sdists) |
| `https://pypi.nvidia.com/tensorrt-cu12-libs/` | `200` | 48713 | 78, all `.whl` |
| `https://pypi.nvidia.com/tensorrt-cu12-bindings/` | `200` | 217101 | 437, all `.whl` |
| `https://pypi.nvidia.com/tensorrt-lean-cu12-libs/` | `200` | 49503 | 78, all `.whl` |
| `https://pypi.nvidia.com/tensorrt-dispatch-cu12-libs/` | `200` | 50135 | 78, all `.whl` |
| `https://pypi.nvidia.com/tensorrt-cu11/` | `200` | 16532 | 19 |
| `https://pypi.nvidia.com/tensorrt-cu13/` | `200` | 15543 | 14 |

The dependency chain is three artifacts, because `tensorrt-cu12` is a thin
metapackage. Its own `PKG-INFO` says so:

```
Requires-Dist: tensorrt_cu12_libs==11.5.0.63
Requires-Dist: tensorrt_cu12_bindings==11.5.0.63
```

Two traps here:

- **`pip install tensorrt` no longer means CUDA 12.** On `pypi.org`, `tensorrt`
  11.5.0.63 declares `requires_dist: ['tensorrt_cu13==11.5.0.63']`. The default
  shim now resolves to the **CUDA 13** build. A version manager must name
  `tensorrt-cu12-*` / `tensorrt-cu13-*` explicitly.
- **`nvidia-tensorrt` on PyPI is a tombstone**: version `99.0.0`, four releases
  total, sole dependency `tensorrt`. It is not the artifact anyone wants.

`pypi.nvidia.com` is also the *only* place the binaries live. On `pypi.org`,
`tensorrt-cu12` 11.5.0.63 has exactly one file (a 17978-byte sdist) and
`tensorrt-cu12-libs` 11.5.0.63 is a **15503-byte stub sdist** whose tarball
contains `LICENSE.txt`, `PKG-INFO`, `pyproject.toml` and nothing else. Mirroring
the package name does not give you the payload; a real mirror of the NVIDIA
index would.

#### 2c. What is actually inside the wheel

`tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl` was read
through its ZIP central directory with HTTP range requests, so these are the
real numbers and not a guess from a listing:

- **4 389 186 412 bytes** compressed (4.39 GB); **6 695 559 847 bytes**
  (6.70 GB) uncompressed, across **26** entries.
- 20 files under `tensorrt_libs/`, 6 under `…dist-info/`.
- **`header_files = 0`** — no `NvInfer.h`, no `trtexec`, no samples. Only
  `.so` objects: `libnvinfer.so.11` (670 726 064 bytes) plus per-architecture
  builder resources (`libnvinfer_builder_resource_sm75…sm120`, `_ptx`).
- The manylinux wheel also ships `_win_sm90`, `_win_sm100`, `_win_sm120`,
  `_win_ptx` builder resources — Windows payload inside the Linux wheel, which
  is a large part of why it is 4.39 GB.

Sizes, for comparison with cuDNN's 733 MB: 10.13.0.35 is 3 115 738 098 bytes,
11.0.0.114 is 4 313 767 166, 11.5.0.63 is 4 389 186 412, and the Windows
`win_amd64` 11.5.0.63 build is 2 250 496 325.

**Checksums are real, and were verified end-to-end**, not merely observed:

| Artifact | Bytes | Published = actual |
|---|---|---|
| `tensorrt_cu12-11.5.0.63.tar.gz` | 17978 | `ab3004a9…e305` ✓ |
| `tensorrt_lean_cu12_libs-11.5.0.63-…manylinux_2_28_x86_64.whl` | 46489873 | `3215f5b7…d166` ✓ |
| `tensorrt_cu12_libs-11.5.0.63-…manylinux_2_28_x86_64.whl` | 4389186412 | `58eff233…95c5` ✓ |

The 4.39 GB one was checked by streaming the response straight into
`sha256sum` rather than saving it: the byte count came out at exactly
4389186412, matching the advertised `Content-Length`, and the digest matched
character for character. That also means a full download of the largest
artifact this feature would ever fetch is known to work end-to-end, and that
the digest gate can be applied while streaming, before anything touches disk.

Two smaller notes for anyone designing against this:

- **`tensorrt-lean-cu12-libs` is a different product, not a slim SDK.** It is
  46 489 873 bytes and contains `libnvinfer_lean.so.11` (110 950 864 bytes
  uncompressed) plus one plugin — a runtime-only inference library. It is not a
  smaller way to get ordinary TensorRT.
- **The wheels are ZIP64.** 4.39 GB forces `PK\5\6` → `PK\6\7` locators; a
  reader that only looks for the classic EOCD record sees
  `cd_offset = 0xFFFFFFFF` and fails with "not a zip file".

#### 2d. NGC container — no account needed, but root does

The container is the one channel that is anonymously reachable:

```
GET https://nvcr.io/v2/nvidia/tensorrt/tags/list          → 401 UNAUTHORIZED
    www-authenticate: Bearer realm="https://nvcr.io/token",service="registry"
GET https://nvcr.io/proxy_auth?scope=repository:nvidia/tensorrt:pull
                                                          → 200, token, sub="sf:guestclient"
GET …/tags/list  with that token                          → 200, 46343 bytes, 718 tags
```

So the `401` is not an account wall — an anonymous guest token is granted. But
a container is not an install: using it needs a container runtime plus
`nvidia-container-toolkit`, which needs root, and nothing in it can be merged
into a user prefix. Tags are NGC release numbers, not versions
(`17.12` … `26.04-py3`), so the tag→version mapping has to come from
`https://docs.nvidia.com/deeplearning/tensorrt/container-release-notes/index.html`
(`200`, 4 188 171 bytes), which tabulates `tag → CUDA → TensorRT`
(e.g. `26.04 | NVIDIA CUDA 13.2.1.009 | TensorRT 10.16.1.11`).

### 3. Version coupling

Two independent sources agree, and they are worth recording separately because
only one of them is machine-readable.

**Observed from the pip namespaces** (the exact set of versions with a
`-libs` wheel per family):

| Family | Versions | Count |
|---|---|---|
| `tensorrt-cu11-libs` | `10.0.0b6` … `10.13.0.35` | 19 |
| `tensorrt-cu12-libs` | `10.0.0b6` … `11.5.0.63` | 33 |
| `tensorrt-cu13-libs` | `10.13.2.6` … `11.5.0.63` | 14 |

So, in whole CUDA majors:

- **CUDA 11**: TensorRT `≤ 10.13.0.35`. Nothing newer was published.
- **CUDA 12**: `10.0.0b6` through `11.5.0.63` — the full range.
- **CUDA 13**: `≥ 10.13.2.6`. Nothing older.

The overlap is the interesting part: `10.13.2.6`, `10.13.3.9` and
`10.13.3.9.post1` are published **for both `cu12` and `cu13`** — one TensorRT
version, two CUDA builds. That is structurally the same thing as cuDNN's
`cuda11`/`cuda12` keys, except that here the variant is in the **package name**
instead of a manifest key.

**Documented** at
`https://docs.nvidia.com/deeplearning/tensorrt/support-matrix/index.html`
(`200`, 413595 bytes). For TensorRT 11.5.0 the Linux x86-64 row reads
`CUDA: 13.5 packages; matching 12.x pip wheels`, with
`Minimum driver branch: R580 for CUDA 13.x packages. Matching CUDA 12.x pip
wheels require R535 or later on Linux and R537 or later on Windows`, and a
footnote `Built with CUDA Toolkit 12.9. Compatible with CUDA 12.x versions
only.`

Caveat for anyone who tries to parse that page: it is a JavaScript widget with
a static fallback, and the two are not always in sync — the served HTML
contains a maintainer comment noting that a previous revision "stated two
different CUDA baselines for the same release depending on whether JavaScript
ran". Scraping it is a maintenance risk; the pip namespace is the more reliable
signal, and the two agreed on every version checked.

## Design, if it ships

It can ship, but only as a **runtime** install, and the honest name for it is
not "TensorRT support" but "TensorRT runtime libraries + Python bindings".
Be explicit about the gap in the command's own output, because a user who
expects `NvInfer.h` will otherwise file the bug.

What would actually be built (nothing below is implemented):

- **Source:** `https://pypi.nvidia.com/tensorrt-cu{11,12,13}-libs/` and
  `…-bindings/`, parsed as PEP 503 HTML. `redist::parse_version_index` already
  parses an HTML directory listing, so the shape of the problem is familiar,
  but the parser is different: these pages carry `#sha256=` fragments and
  platform/ABI tags in the filename, and `redist::Artifact::url()` joins onto
  `REDIST_INDEX_URL`, which does not apply. `Artifact` itself is reusable
  as-is — `sha256: Option<String>` and `size: Option<u64>` already model
  "published hash, unknown size", which is exactly the pip case (the index
  publishes no size; it must come from `Content-Length` or be left unknown).
- **Selection:** `(requested version, CUDA major)` → choose the `-libs` wheel
  whose platform tag matches the build target, then the **exactly pinned**
  `-bindings` and metapackage at the same version. The pairs are not a full
  matrix — `10.0.0b6` is `cu11`+`cu12` only and `11.5.0.63` is `cu12`+`cu13`
  only — so a missing `(version, major)` pair must fail with a message that
  names the majors that version *was* published for, the same rule
  `cudnn.rs` already uses for a missing variant.
- **Platform tags are not uniform across versions.** 11.5.0.63 `cu12` publishes
  only `manylinux_2_28_x86_64` and `win_amd64`; `cu13` at the same version adds
  `manylinux_2_35_aarch64` and `win_arm64`. An older `cu12` release had
  `manylinux_2_31_aarch64`. So platform coverage has to be resolved per
  `(version, major)`, never assumed from the current release.
- **Verification:** `downloader::verify_sha256` is standalone and does not
  require a manifest, so the existing streamed-digest path works unchanged.
- **Extraction — one concrete gap.** `install::extract_archive` dispatches on
  extension and accepts only `.zip` and `.tar.xz`, so a `.whl` is rejected with
  "Unsupported archive format". A wheel *is* a ZIP; either the extension check
  learns `.whl` or the file is saved with a `.zip` suffix. Going through
  `extract_zip` keeps `safe_relative_path`, symlink skipping and the
  `MAX_EXTRACTED_BYTES` (32 GiB) budget — 6.70 GB fits, and the budget is the
  reason this needs no change.
- **Layout:** merge `tensorrt_libs/*.so*` into `<cuda-dir>/lib/`, i.e. the same
  place `library_dirs()` already returns (`lib64`/`lib`/`lib32` in
  `config/session.rs`), so no second activation mechanism is introduced. Record
  it in `<cuda-dir>/.cudamgr-tensorrt.json` the way cuDNN uses
  `.cudamgr-cudnn.json`, written last, so `tensorrt list` reports what was
  merged instead of guessing from filenames. Note `libnvinfer.so.11` is already
  in the wheel under that name, so no symlink farm is needed.
- **Gating:** 4.39 GB, 6.70 GB on disk, is roughly six cuDNN installs. This
  belongs behind an explicit `cudamgr tensorrt install`, never in the default
  install, and it should print the download size before it starts.

What cannot be built this way: `NvInfer.h`, `trtexec`, the samples, and C++
linking. Those exist only in the login-gated tarball and the NGC container.

## What is still unknown

- **Whether NVIDIA intends to publish a TensorRT redist manifest at all.** Only
  `404`s were observed on 2026-12-20. If one appears at
  `…/compute/tensorrt/redist/redistrib_<x.y.z>.json`, this whole document
  collapses into the cuDNN plan with a different key name and that would be the
  better implementation.
- **Whether the `secure/` 403 can be satisfied by a machine credential** (an NGC
  API key or a CLI login cookie) rather than a browser session. If it can, the
  SDK path becomes viable for users who have an account — but it would still
  need a credential this tool has no business storing, so it would have to be
  an explicit, user-supplied opt-in, not the default.
- **Whether full tarball contents match the wheels.** The tarball was never
  downloadable, so `.tar.gz` layout (wrapper directory, `include/`, `bin/`,
  `lib/`) is unverified. The cuDNN work could assume a wrapper directory because
  four megabytes of the archive were actually decoded; nothing equivalent could
  be done here.
- **Whether the `-bindings` wheel is required for a C++-only user.** It is a
  separate 437-file artifact and was not opened. If a runtime install only wants
  the `.so` files, skipping it saves a download, but the metapackage pins it, so
  deviating is a decision rather than an obvious win.
- **Whether `libnvinfer` loads without a matching cuDNN present.** TensorRT uses
  cuDNN for some layers; the dependency was not exercised, so whether
  `cudamgr tensorrt install` must refuse to run without
  `cudamgr cudnn install` first is unverified. If it does, the two features have
  an ordering requirement that belongs in both docs.
