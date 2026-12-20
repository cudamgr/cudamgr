# Show HN — CudaMgr

Post on **24 December 2026**, the day after the Product Hunt listing. Never the
same day. HN punishes anything that reads like a launch announcement.

---

## Title (choose one, all under 80 chars)

| # | Title | Chars |
|---|---|---|
| 1 | `Show HN: CudaMgr – install and switch CUDA toolkits without root` | 64 |
| 2 | `Show HN: CudaMgr – nvm for CUDA, no sudo, Linux and Windows` | 59 |
| 3 | `Show HN: CudaMgr – per-project CUDA toolkits without a 5 GB installer` | 69 |

Option 1 is the one to use. It states the category, the verb, and the
differentiator without a single adjective.

---

## Body

I have three projects that each want a different CUDA toolkit, and one `nvcc` on
`PATH`. The usual advice is a 5 GB distro package plus hand-edited
`LD_LIBRARY_PATH`, or a Docker image, or a bash script that exports a few
variables and assumes the toolkit is already installed. On Windows none of that
applies at all.

CudaMgr is a single Rust binary that downloads NVIDIA's own redistributables,
verifies each one against the SHA256 in NVIDIA's manifest, unpacks it under
`~/.cudamgr/versions`, and prints shell code to activate it:

```
$ cudamgr install 12.6 --minimal
  Version    12.6.3
  Profile    minimal (compiler, runtime, headers)
  Download   82.5 MB across 6 components
  ✅ CUDA 12.6.3 installed at ~/.cudamgr/versions/12.6.3

$ cd ml-project && cudamgr current
  Version   12.6.3
  Selected  pinned by /home/me/ml-project/.cuda-version
  nvcc      present
```

A few decisions worth arguing about:

**It prints shell code instead of trying to be clever.** A child process cannot
modify its parent's environment, so `cudamgr env` emits `CUDA_HOME`, `CUDA_PATH`,
`PATH` and `LD_LIBRARY_PATH` and you `eval` it. `cudamgr init` prints a hook that
does this on `cd`, resolving the nearest `.cuda-version` walking upward. It also
strips previously activated versions from `PATH` first, so switching twice does
not stack.

**Profiles exist because the default installer is 3.3 GB of things you will not
use.** `--minimal` is the compiler, runtime and headers (~85 MB). The default
toolkit profile adds cuBLAS, cuFFT, cuSOLVER, cuSPARSE and friends (~1.1 GB).
`--full` is everything except the driver libraries, Nsight, docs and demos. GPU
driver libraries are never installed into a user prefix — shadowing the system
driver with a second copy on `LD_LIBRARY_PATH` is a good way to break a working
desktop.

**cuDNN has its own manifest.** It is not in the CUDA redist above: it has a
separate SHA256-manifested redist, with separate cuda11 and cuda12 builds. `cudamgr cudnn install 9.5 --cuda 12.6` merges it into an existing
toolkit so the same `eval` finds it.

**Nothing goes outside your home directory.** No root, no `apt`, no system
state. Everything is under `~/.cudamgr`, and `uninstall` refuses to delete
anything outside it. A failed install now removes its own partial tree, so a
retry starts clean rather than leaving a half-extracted directory that looks
installed.

**Extraction is the risky part and is treated that way.** Archives from a CDN are
untrusted input. Absolute paths, `..` components and Windows drive prefixes are
refused outright, symlink entries are skipped, and there is a hard ceiling on
extracted bytes. Downloads are HTTPS-only with a bounded redirect policy that
will not downgrade to plain HTTP, and they stream into a `.part` file that is
renamed into place only once the digest matches.

What it does **not** do: no TensorRT yet — its SDK downloads are login-gated.
Linux aarch64 works as of 0.6, resolving NVIDIA's `linux-aarch64` (Jetson) or
`linux-sbsa` (Grace/Hopper) build per component, but it has only been tested under
emulation, not on a Jetson or a Grace box. cuDNN installs on Windows but has only
been verified on Linux x86_64, for both the cuda11 and cuda12 builds. macOS is not supported and will
not be: NVIDIA stopped shipping a modern toolkit after 10.2. It is Apache-2.0
and it ships no NVIDIA binaries.

Install:

```
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
```

or on Windows, in PowerShell:

```
irm https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.ps1 | iex
```

Both fetch a release binary and verify it against the published `SHA256SUMS`;
without a checksum entry the installer refuses to run.

The compatibility table maps driver versions to the newest toolkit they support,
which is worth knowing before a multi-gigabyte download. That table is currently
dated 2026-02-21 and stops at CUDA 13.1; `doctor` says "13.1 or newer" when your
driver is past what the table covers, so it does not overstate, but it should be
regenerated and I would rather say that here than have someone find it.

Source: https://github.com/cudamgr/cudamgr

Happy to answer anything about the extraction path or the manifest handling.

---

## Posting notes

- **Flair/format:** plain text, no headings, no bold. The code blocks are fine;
  triple-backtick fences render on HN.
- **Do not put a link in the title.** It gets the post flagged as promotional.
  The link is already in the body and in the `url` field — leave the `url` field
  **empty** and put the link in the body, which is the convention for `Show HN`
  text posts and keeps the discussion on-site.
- **First 30 minutes decide it.** Have the `doctor` gallery image
  (`assets/gallery/01-doctor.png`) ready, and be at the keyboard.
- **The three comments to expect, and the honest answers:**
  1. *"Why not just use conda / apt / Docker?"* — For Linux + Python + Docker,
     those are fine and the body says so. The people with nothing are Windows
     devs and anyone without root. Do not overclaim.
  2. *"Why not just extract the redist tarballs yourself? It is four lines of
     curl."* — True, and it is about four lines until you want SHA256
     verification, safe extraction, per-project resolution, and Windows. Agree
     with the premise.
  3. *"Stale compatibility data."* — Already disclosed in the body. Say yes,
     give the date, and say when it will be fixed.
- **Never** argue about downvotes or ask for upvotes. Both are instant
  thread-killers.
- **If it does not get traction in 90 minutes, leave it.** Reposting the same
  story is treated as abuse. Try again in a few weeks with a different angle
  (e.g. a write-up of the `0444` extraction bug in CHANGELOG.md, which is a
  genuinely interesting post on its own).
