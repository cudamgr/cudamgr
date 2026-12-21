# TensorRT

`cudamgr tensorrt install` puts TensorRT's runtime libraries next to a CUDA
version's own libraries. It is the first thing this project installs from a source
that is not a redistributable manifest, and the reasons are worth recording,
because the next product NVIDIA ships will probably look the same.

## What it installs, and what it does not

| Component | Installed | Where it comes from |
| --- | --- | --- |
| Runtime libraries (`libnvinfer.so.*`, `libnvinfer_plugin.so.*`, builder and parser) | yes | `tensorrt-cu<major>-libs` wheel |
| Python bindings | no | a separate `-bindings` wheel, not required by the runtime |
| `NvInfer.h` and the other C++ headers | no | login-gated tarball or NGC container |
| `trtexec`, samples, `libnvonnxparser` development files | no | login-gated tarball or NGC container |

That is the honest boundary. NVIDIA's own installation guide puts the same line
between the pip method and the tarball, and a user who expects a header would
otherwise find out from a compiler error. The command says it in its output:

```
  This is the runtime only. NVIDIA ships NvInfer.h, trtexec and the C++ headers in the
  tarball that requires an NVIDIA account, and in the NGC container, so neither is here.
```

## Why the pip index and not a manifest

TensorRT has no `redistrib_<version>.json`. Every candidate 404s, and
`compute/tensorrt/` itself does not exist. The probe is in the table below, kept
because "NVIDIA does not publish this" is a claim that should not have to be
re-checked by the next person:

| URL | Code | Bytes |
| --- | --- | --- |
| `…/compute/cudnn/redist/redistrib_9.5.0.json` (anchor) | 200 | 3311 |
| `…/compute/cuda/redist/redistrib_12.6.3.json` (anchor) | 200 | 49142 |
| `…/compute/tensorrt/redist/redistrib_10.7.0.json` | 404 | 10 |
| `…/compute/tensorrt/redist/redistrib_11.5.0.json` | 404 | 10 |
| `…/compute/tensorrt/redistrib_10.0.1.json` | 404 | 10 |
| `…/compute/tensorrt/` | 404 | 14762 |

The two 404 sizes mean different things: a 10 byte body is Akamai saying the path
does not exist, while the ~14.7 KB body is a redirect to a marketing "Page Not
Found". Manifest-bearing products observed so far are `{cuda, cudnn,
nvidia-driver}`.

`https://pypi.nvidia.com/tensorrt-cu12-libs/` is a PEP 503 page instead: one
`<a href>` per file, each carrying `#sha256=<hex>`. The shape this project needs is
there, so nothing is guessed:

- a published digest before any byte is downloaded, so the existing streaming
  verifier in `downloader.rs` is reused unchanged;
- a version list that can be read without an API token, which is what makes
  `tensorrt list` and the "newest published" default possible;
- a URL that resolves anonymously, which is the whole reason this path was chosen.

## Selecting a wheel

Three independent things are resolved, in this order.

1. **CUDA major.** The package name carries it: `tensorrt-cu11-libs`,
   `tensorrt-cu12-libs`, `tensorrt-cu13-libs`. It comes from the toolkit the user
   named, so `--cuda 12.6` reads the `cu12` index.
2. **TensorRT version.** An exact version wins; a shorter one (`11.5`) selects the
   newest published patch in that line, the way `install 12.6` selects a CUDA
   patch. With no version at all the newest published for that CUDA major is
   used, which is what most people want and costs nothing to compute.
3. **Platform tag.** `manylinux_2_28_x86_64`, `manylinux_2_17_x86_64`,
   `manylinux_2_35_aarch64`, `win_amd64`. Coverage is **not** uniform across
   versions: 11.5.0.63 for `cu12` publishes only `manylinux_2_28_x86_64` and
   `win_amd64`, while `cu13` at the same version adds `aarch64`. So the tag is
   resolved per version and never assumed from the newest release.

When a version offers several `manylinux` tags for the host architecture, the
**lowest** glibc floor wins. A wheel built against older glibc loads on a newer
host and the reverse fails at `dlopen`; the TensorRT code is the same in both, so
the portable one is the correct default. This is why `manylinux_2_17` is chosen
when both `2_17` and `2_28` exist, and there is a test named for that decision.

A version that exists for another CUDA major produces an error that says so, which
costs two extra index requests and is paid only on failure:

```
error: Download failed: TensorRT 11.0 is not published for CUDA 11. It is published for CUDA 12, 13.
```

## Where the files go

`tensorrt_libs/*.so*` from the wheel is copied into `<cuda-dir>/lib/` (`bin/` for
`win_amd64`), the directory `cudamgr env` already puts on `LD_LIBRARY_PATH`. There
is no second activation mechanism, by the same rule cuDNN follows.

`<cuda-dir>/.cudamgr-tensorrt.json` records the version, the platform tag, the
digest, the wheel name and the number of files, and it is written **last**. A copy
that fails removes what it copied and leaves no record, so `tensorrt list` never
reports an install that did not finish. The wheel is a zip, so extraction goes
through the same guarded `extract_zip` every other archive uses: no entry chooses
where it lands, and the 32 GiB extracted-bytes budget applies.

## Removing it

TensorRT merges 6.6 GB into a directory it shares with the CUDA toolkit, so a user who
wants it gone needs a way back that is not `rm lib/libnvinfer*`. Since 0.11.0 the record
written beside the toolkit lists every file the merge created, and:

```console
$ cudamgr tensorrt remove --cuda 12.6
  TensorRT   11.5.0.63
  Location   /home/u/.cudamgr/versions/12.6.3/lib
  Delete     20 files, 4.1 GB
✅ TensorRT 11.5.0.63 removed from CUDA 12.6.3
  20 files deleted, 4.1 GB freed
```

Three rules, each a test:

- **Only the recorded names are deleted.** A file in `lib/` that the record does not name
  survives, which is why removal never matches a pattern: that directory is shared with
  the toolkit, and `libnvinfer*` could be a user's own build.
- **The record goes last.** If a deletion fails partway, the record still describes the
  install and a second `remove` finishes the job, rather than leaving orphaned gigabytes
  nobody can account for.
- **Names in the record are validated.** The record is a file on disk and therefore input:
  a name with a separator or a `..` is refused rather than resolved, so a corrupted or
  edited record cannot delete anything outside the library directory.

A record written before 0.11.0 has a file count but no names, and removal refuses rather
than guessing:

```
error: Validation failed: The record beside .../12.6.3 lists no file names, so there is
nothing safe to delete: it was written before 0.11.0. Reinstall TensorRT with this
version, then remove it, or delete the libnvinfer* files in .../12.6.3/lib by hand.
```

That is the honest cost of not having recorded the names earlier: the 4.39 GB wheel has to
be fetched again before the libraries can be removed cleanly. `--dry-run` prints the plan
without deleting, which is the safe way to see what a removal would do.

### Replacing one version with another

TensorRT puts the version in the file name, so `libnvinfer.so.10.13.3` from an older install
is not overwritten by `libnvinfer.so.11.5.0`; both end up in `lib/`. Until 0.13.2 the merge
wrote the new record and left the old files, where a later `remove` could not reach them
because it deletes only the names in the current record.

`prune_replaced_files` runs after a successful merge and deletes the previous record's names
that the new merge did not write. It runs after the commit, not before, because until then
the merge can still roll its own copy back, and a tree with neither version in it is worse
than a tree with two.

This one is pinned by a unit test rather than by a measured transcript, and the reason is
worth stating: exercising it end to end means downloading the 4.39 GB wheel twice, once at
an older version and once at a newer one. The cuDNN equivalent, which has the same shape and
the same failure mode, was verified end to end (`docs/kb/cudnn-plan.md`): eight stale files,
439 MB, removed with the message `Removed 8 files from the cuDNN 9.13.1.26 it replaced,
439.4 MB freed`. The TensorRT code path is the same call in the same place, so if it is ever
exercised and disagrees, that transcript is the claim to correct.

## Evidence

Measured on 2026-12-21 against the live index, with CUDA 12.6.3 installed:

```
$ cudamgr tensorrt install --cuda 12.6 --dry-run
📋 TensorRT install plan
  TensorRT   11.5.0.63
  Platform   manylinux_2_28_x86_64
  CUDA       12.6.3
  Location   /home/mohak/.cudamgr/versions/12.6.3/lib
  Download   4.1 GB (tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl)
```

The size is a `HEAD` request, because the index publishes a digest and not a
length. `Response::content_length()` reports the body a response carries and a
`HEAD` response carries none, so the header is read directly; the first version of
this code printed `0 B` for a 4.1 GB wheel.

A real install on 2026-12-21, into CUDA 12.6.3, downloaded 4.39 GB, verified the
published digest, extracted and merged **20 library files** in 6.6 GB under
`versions/12.6.3/lib`:

```
  [1/2] Verifying and extracting tensorrt_cu12_libs-11.5.0.63-py3-none-manylinux_2_28_x86_64.whl ...
  Merging TensorRT 11.5.0.63 into /home/mohak/.cudamgr/versions/12.6.3/lib ...
✅ TensorRT 11.5.0.63 (manylinux_2_28_x86_64) installed into CUDA 12.6.3
  /home/mohak/.cudamgr/versions/12.6.3/lib (20 library files)

$ cudamgr tensorrt list
  TensorRT     Platform                 CUDA       Files    Location
  11.5.0.63    manylinux_2_28_x86_64    12.6.3     20       /home/mohak/.cudamgr/versions/12.6.3
```

The library loads, with the toolkit's library path and no cuDNN present in that
tree:

```console
$ LD_LIBRARY_PATH=~/.cudamgr/versions/12.6.3/lib python3 -c \
    "import ctypes; ctypes.CDLL('libnvinfer.so.11'); print('loaded')"
loaded
```

That is `dlopen`, not inference. It does show the wheel is not missing a dependency
that loading alone would catch, and it settles one of the open questions below.

The wheel is removed from the cache after extraction, so the steady state is the
6.6 GB in the toolkit and nothing else. Between the two there is a peak of roughly
15 GB: 4.4 GB wheel, 6.7 GB extracted, 6.6 GB merged.

## Checking this page again

```bash
# The index is still a PEP 503 page with digests, and 11.5.0.63 is still there.
curl -fsSL https://pypi.nvidia.com/tensorrt-cu12-libs/ | grep -c 'tensorrt_cu12_libs-.*\.whl#sha256='

# A manifest may have appeared since 2026-12-20; if this returns 200, the cuDNN
# plan becomes the better implementation and this page is out of date.
curl -s -o /dev/null -w '%{http_code}\n' https://developer.download.nvidia.com/compute/tensorrt/redist/redistrib_11.5.0.json
```

## What is still unknown

- **Whether NVIDIA intends to publish a TensorRT redist manifest.** Only 404s have
  been observed. One appearing at
  `…/compute/tensorrt/redist/redistrib_<x.y.z>.json` would make the cuDNN
  implementation the better one.
- **Whether the login-gated tarball can be reached with a machine credential**
  (NGC API key) instead of a browser session. If it can, headers and `trtexec`
  become installable for users who have an account, but that is a credential this
  tool has no business storing, so it would have to be explicit and opt-in.
- **Whether the `-bindings` wheel is required for a C++-only user.** It is a
  separate artifact and is not downloaded here. The metapackage pins it, so adding
  Python bindings later is a decision rather than an obvious win.
- **Whether `libnvinfer` loads without a matching cuDNN.** It does: `dlopen` of
  `libnvinfer.so.11` succeeded in a toolkit with no cuDNN installed beside it. What
  has not been exercised is running a layer that needs cuDNN. Since that is the
  failure a user would meet as a model error naming neither tool, `tensorrt install`
  now checks for cuDNN and names `cudamgr cudnn install 9 --cuda <version>` when it
  is absent.
