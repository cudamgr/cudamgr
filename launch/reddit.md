# Reddit — four posts, four different arguments

Four subreddits, and none of them is the same post with the name changed. Each
one leads with the thing that subreddit actually cares about and treats the tool
as evidence rather than as the subject.

**Assumed self-promotion rules.** These are the conservative readings; check each
sidebar before posting, because all four change them without notice.

| Sub | Assumed rule | Consequence for these drafts |
|---|---|---|
| r/LocalLLaMA | No direct product promotion outside designated threads; guides welcome if the tool is not the point | Post as a guide. Tool named once, at the end, no install command in the body. Offer the link only if someone asks |
| r/MachineLearning | `[P]` prefix mandatory for project posts; strict on blogspam and undisclosed affiliation | Post with `[P]`, disclose authorship in the first line, lead with reproducibility, not the tool |
| r/cuda | Small and technical; tool posts tolerated when they explain something real | Post the redist-manifest internals. The tool is the last paragraph |
| r/rust | Project posts allowed, bare links are not; implementation detail is the price of admission | Post the bug and the design decisions. The tool is the artefact, not the pitch |

**Disclose authorship in every one.** All four subreddits are unforgiving about
an author who gets caught pretending to be a user, and the recovery cost is a
permanent ban.

---

## 1. r/LocalLLaMA

**Title:** `Most of you don't need the CUDA toolkit at all — here's how to tell if you do`

**Flair:** `Tutorial | Guide` (fall back to `Discussion`)

**Body:**

This gets asked every week, and the answer is usually "you already have what you
need, stop installing things". So here is the decision procedure I wish I'd had.

**You do not need the CUDA toolkit if** you `pip install` PyTorch, vLLM,
transformers, or llama.cpp from a wheel. The wheels ship their own CUDA runtime.
All you need is a driver new enough for the CUDA version the wheel was built
against, and `nvidia-smi` tells you that.

**You do need it if** you compile anything against CUDA:

- `flash-attn`, `exllamav2`, `bitsandbytes`, or `vLLM` built from source
- llama.cpp with `-DGGML_CUDA=ON`
- any `nvcc` invocation at all, including a custom kernel
- anything with `CUDAExtension` in a `setup.py`

**The trap that catches everybody:** `nvidia-smi` reports "CUDA Version: 12.4".
That is the newest CUDA your *driver* supports. It is not your toolkit version,
and it is not what `nvcc` will report. `nvcc --version` is the toolkit. Two
different numbers, two different upgrade paths, and confusing them is the single
most common cause of "it says 12.4 but PyTorch says 11.8".

**If you do fall in the second bucket,** the cheapest fix on a shared or
locked-down box is to stop installing into `/usr/local`. NVIDIA publishes every
component of every toolkit as a plain tarball with a JSON manifest:

```
https://developer.download.nvidia.com/compute/cuda/redist/redistrib_12.6.3.json
```

Each entry has a `relative_path` and a `sha256`. You can pull down just
`cuda_nvcc`, `cuda_cudart` and `cuda_cccl` — about 85 MB — instead of the full
3.3 GB installer, unpack them into a directory you own, and `export CUDA_HOME` at
it. No root, no system state, and no reinstall of the driver.

I wrote a small Rust binary that automates exactly that (`cudamgr`, Apache-2.0),
mostly because I was tired of doing it by hand on three machines. I'm not going
to drop the link in the post body given the sub's rules — say the word in the
comments and I'll put it there. But the tarball approach above works with `curl`
and `tar` and no tool at all, which is the point I actually want to make in this
post.

If there's interest I'll post the minimal component list for a few common
toolkit versions.

---

## 2. r/MachineLearning

**Title:** `[P] "We used CUDA 12.1" is not a reproducible statement — a .cuda-version file next to requirements.txt`

**Flair:** `[P]` (required)

**Body:**

*Disclosure: I'm the author of the tool linked at the bottom. The argument here
stands without it.*

Reproducibility in ML papers is usually discussed at the level of seeds,
hardware and dependency pins. The CUDA toolkit is almost never pinned, and it
should be, because it changes build outcomes in ways `pip freeze` cannot capture.

Consider what "CUDA 12.1" could mean on the machine that produced your numbers:

- **The driver's advertised ceiling.** `nvidia-smi` prints the newest CUDA the
  installed driver supports. It is an upper bound, not an installed version. A
  box reporting 12.4 may have no toolkit installed at all.
- **The toolkit that compiled your extension.** `nvcc --version`. This is what
  determines the SASS the GPU executes.
- **The runtime bundled into the wheel.** PyTorch wheels ship their own
  `cudart`/`cuBLAS`. You can run a 12.1-built wheel with no toolkit installed.
- **The distro package version.** `apt` pins its own patch level, which is not
  the same patch level as the NVIDIA download.

Four different values, all commonly written as "12.1", and a reviewer cannot
recover which one you meant. If your method involves a custom CUDA kernel,
`--generate-code` targets, or a specific cuBLAS behaviour, the difference
between 12.1.0 and 12.1.105 is not cosmetic.

**A cheap fix:** put a one-line text file in the repo root with the toolkit
version your build was tested against, and have the environment activation read
it. It costs a line in the repo and turns an ambiguous sentence in the paper into
a checkable fact. `.python-version` and `.nvmrc` already do this for their
ecosystems; CUDA is the one toolchain that skipped the convention.

Commit it next to `requirements.txt` and have your CI fail if the activated
`nvcc` disagrees with it. That is a two-line CI check and it catches the "works
on the author's box" class of failure before a reviewer does.

The tool I wrote (`cudamgr`) implements this file as `.cuda-version` with a shell
hook that resolves the nearest one walking up from the current directory, and it
installs the toolkits itself without root. It is Apache-2.0:
https://github.com/cudamgr/cudamgr

I would genuinely like to know whether reviewers would find this useful or
whether it reads as one more file to maintain. That is an open question for me,
not a rhetorical one.

---

## 3. r/cuda

**Title:** `The 4 GB CUDA installer is mostly things you never link against — a tour of the redist manifest`

**Flair:** `Discussion` (or `Tool` where available)

**Body:**

*I wrote the tool mentioned at the end. The manifest walkthrough is the part I'd
like checked by people who know this better than I do.*

NVIDIA publishes every toolkit as a set of independent tarballs plus a JSON
manifest per release:

```
https://developer.download.nvidia.com/compute/cuda/redist/
https://developer.download.nvidia.com/compute/cuda/redist/redistrib_12.6.3.json
```

The manifest is a flat object keyed by component name. Each component has a
per-platform object with `relative_path` and a `sha256`:

```json
{
  "cuda_nvcc": {
    "linux-x86_64": {
      "relative_path": "cuda_nvcc/linux-x86_64/<archive>.tar.xz",
      "sha256": "…"
    }
  }
}
```

(Shape shown; exact filenames vary per release. The `sha256` is the one to trust
— it is what any installer should be checking.)

Which means the `.run` installer's 4 GB is not one monolith. On 12.6.3 it breaks
down roughly as:

| Group | Why it's there | Needed to compile? |
|---|---|---|
| `cuda_nvcc`, `cuda_cudart`, `cuda_cccl`, `cuda_nvrtc`, `cuda_nvtx`, `cuda_profiler_api` | compiler, runtime, headers | yes — ~85 MB |
| `libcublas`, `libcufft`, `libcusolver`, `libcusparse`, `libcurand`, `libnvjitlink`, `libnpp`, `libnvjpeg`, `libnvfatbin`, `cuda_cupti`, `cuda_sanitizer_api` | maths and codegen | usually — ~1.1 GB total |
| `nsight_compute`, `nsight_systems`, `cuda_gdb`, `cuda_nvprof`, `cuda_nvvp` | profilers, debuggers | no |
| `cuda_documentation`, `cuda_demo_suite` | docs, sample binaries | no |
| `nvidia_driver`, `nvidia_fs`, `fabricmanager`, `imex` | the driver itself | **never** |

That last row is the interesting one. `nvidia_driver` ships GL/EGL driver
libraries. Installing it into a user prefix and putting that prefix on
`LD_LIBRARY_PATH` shadows the system driver, which is how you get a black
desktop and a confused `nvidia-smi`. If you extract a redist by hand, skip it —
the driver belongs to your kernel module, not your toolkit.

Two other things I hit building this:

**The `0444` collision.** NVIDIA ships `LICENSE` at mode `0444` in more than one
component. Two archives containing the same read-only path means the second
extraction fails with `Permission denied` — an owner cannot reopen a read-only
file for writing. The fix is to replace the file rather than overwrite in place,
and it is easy to miss because it only reproduces on versions whose components
share a path (`11.8` does; several others don't).

**Driver forward compatibility.** A newer driver runs older toolkits, never the
reverse. The mapping people want before a download is "newest toolkit this
driver supports", and it is not in `nvidia-smi` output — you have to derive it
from the release notes.

I packaged all of the above into `cudamgr`, a Rust binary that does the minimal
profile in ~85 MB and never touches the driver libraries. Apache-2.0, source
here: https://github.com/cudamgr/cudamgr

Corrections on the component grouping especially welcome — that table is my
judgement, not NVIDIA's.

---

## 4. r/rust

**Title:** `What extracting NVIDIA redistributables taught me about safe file writes`

**Flair:** `show & tell` (or `Project` where available)

**Body:**

*Self-promotion, disclosed up front: this is my project. The interesting part is
the three findings, not the CLI.*

`cudamgr` downloads CUDA toolkit tarballs from NVIDIA, verifies them, and unpacks
them into `~/.cudamgr/versions`. Normal CLI in most respects. Three things in it
were not normal.

**Finding one: you cannot overwrite a read-only file, even as its owner.**

NVIDIA ships `LICENSE` at mode `0444` in several components, and more than one
component archive carries the same path. The second extraction does this:

```rust
let mut out = File::create(&dest)?;   // EACCES, mid-install
```

`File::create` opens for writing, and `0444` means the owner has no write bit. My
first instinct was temp-file-plus-`rename`, which is what you reach for. But the
actual fix here is simpler: **unlink first**. Removing a file only needs write
permission on the *parent directory*, which the install always has, so the new
file is then created fresh rather than written over:

```rust
fn clear_existing(path: &Path) -> CudaMgrResult<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),   // merge into dirs, never replace
        Ok(_) => std::fs::remove_file(path)?,  // unlink, do not truncate
        Err(_) => Ok(()),                      // missing is the normal case
    }
}
```

It reproduces on `cuda 11.8` and not on every version, because only some
versions have two components sharing a path. That is exactly the class of bug
that ships, and it is now a regression test.

**Finding two: `Drop` is the cleanest way to make "failed install leaves nothing
behind" true.**

Every early return in the install path — checksum mismatch, dropped connection,
failed extraction — should delete the partial tree. Rather than remembering to
call a cleanup function at eleven return sites, an armed guard does it:

```rust
struct InstallGuard { path: PathBuf, armed: bool }

impl Drop for InstallGuard {
    fn drop(&mut self) {
        if self.armed { let _ = std::fs::remove_dir_all(&self.path); }
    }
}
```

Disarm it on success. Every other path unwinds and cleans up for free.

**Finding three: `openssl-sys` versus a modern `OpenSSL`.**

The build broke on a machine with OpenSSL 4.1, because `reqwest`'s default
`native-tls` path pulls `openssl-sys`, which rejects versions it does not know.
Switching to `rustls` removed the system dependency entirely — which also means a
`curl | sh` binary does not need matching system TLS libraries on the target.

```toml
reqwest = { version = "0.12", default-features = false,
            features = ["json", "rustls-tls-native-roots", "stream", "gzip"] }
```

**The part I'd actually like review on: extraction.** Archives from a CDN are
still untrusted input. `safe_relative_path` rewrites `\` to `/` before splitting
into `Component`s — so a Windows-authored archive cannot smuggle `..\..\x` past a
`/`-only check — then rejects `ParentDir`, `RootDir` and `Prefix(_)` before
joining, and re-checks `joined.starts_with(dest)` afterwards as belt and braces.
Symlink entries are skipped with a warning rather than resolved. There are
ceilings: 16 GiB per downloaded artifact, 32 GiB extracted per archive.

Skipping symlinks outright is the conservative call and I am genuinely unsure it
is right — legitimate toolchains do use them, and this one recreates `lib64 ->
lib` itself because `.run` installers do.

Smaller choices: SHA256 is hashed incrementally as chunks arrive rather than in a
second pass over the file, so a bad archive never reaches disk as a trusted file;
`zip` with `default-features = false, features = ["deflate"]` so no bzip2 or zstd
C dependencies come along; state files written via temp-sibling + `fsync` +
`rename`, with a corrupt registry moved aside rather than failing every command;
`panic = "abort"`, LTO and `strip` in release.

`cargo install --path .` or a release binary. Apache-2.0:
https://github.com/cudamgr/cudamgr

Happy to be told the symlink policy is wrong.
