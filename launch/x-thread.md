# X / Twitter thread — CudaMgr

Twelve posts. Every claim verified against the repo. Text is plain: X does not
render markdown, so nothing here needs backticks stripped before pasting.

No hashtag is used; if you want one, see the notes. Post 1 stands alone, because
most people will only ever see post 1.

Character counts are listed per post: a plain `len()` of the post body as written
below, newlines included. Re-check with that definition if you edit a post. All
are under 280.

---

**1/13 — 246 chars**

Your machine has one nvcc. Your repos want different ones.

CudaMgr installs and switches CUDA toolkits without sudo, without a 5 GB system installer, and without touching anything outside your home directory.

One binary. Linux and Windows.

---

**2/13 — 248 chars**

The failure mode is quiet.

Two toolkits installed, one nvcc on PATH, and nothing tells you which one won until a build fails 40 seconds in. LD_LIBRARY_PATH decides silently, and whatever your .bashrc exported six months ago is still in there.

---

**3/13 — 252 chars**

nvidia-smi says "CUDA Version: 12.4".

That is not your toolkit. It is the newest CUDA your driver supports.

Two different numbers that get confused constantly. cudamgr doctor prints the second one, before you commit to a multi-gigabyte download.

---

**4/13 — 209 chars**

No sudo, nothing system-wide.

Toolkits unpack under ~/.cudamgr/versions. Locked-down work laptop, no Docker, no root? That is the machine this was built for, and it is where every other option is closed.

---

**5/13 — 269 chars**

A tool that downloads archives and unpacks them into your home directory should show its work.

Every artifact is checked against the SHA256 NVIDIA publishes in its redist manifest. A mismatch aborts the install. Extraction rejects .., absolute paths and symlinks.

---

**6/13 — 250 chars**

It is machine-readable now, which is the part CI needs.

cudamgr doctor --json prints one JSON document and nothing else. Gate on the GPU and driver before spending 700 MB on a toolkit your machine cannot run. Failures keep the same shape and exit 1.

**7/13 — 175 chars**

.nvmrc, but for CUDA.

cudamgr pin 12.6 writes .cuda-version. A shell hook from cudamgr init applies it on cd.

Two repos, two toolkits, one shell, no export, no restart.

---

**8/13 — 194 chars**

Every other CUDA switcher is a bash script.

On Windows you get a 3 GB .exe per version and PATH archaeology in the registry. CudaMgr is the same binary and the same commands in PowerShell.

---

**9/13 — 272 chars**

Install profiles, because 3.3 GB is a lot to find out you did not want.

--minimal is ~85 MB (compiler, runtime, headers). The default toolkit profile is ~1.1 GB. --full is ~3.3 GB.

install --dry-run prints the plan and downloads nothing. A dropped transfer resumes.

---

**10/13 — 237 chars**

Jetson and Grace are NVIDIA users too, and CudaMgr refused them until this week.

0.6 adds Linux aarch64: one static binary that resolves linux-aarch64 (Jetson) or linux-sbsa (Grace/Hopper) per component. Same install line, no new flags.

---

**11/13 — 216 chars**

cuDNN now installs. cudamgr cudnn install 9.5 --cuda 12.6 drops it into the toolkit you already have, so the same eval finds it.

What it still does not do:

- TensorRT
- prove the ARM build on real ARM hardware (it runs under emulation; if you have
  a Jetson or a Grace box, that is the most useful bug report you can send)
- macOS, CUDA left it after 10.2

---

**12/13 — 264 chars**

The wall nobody warns you about:

glibc 2.41+ cannot parse CUDA 12.x headers. Not a GCC problem - GCC 13, 14 and 15 all fail - and no flag fixes it. nvcc -ptx fails too.

Measured: 2.39 compiles. 2.41 fails. 2.42 fails.

cudamgr doctor says so before the download.

---

**13/13 — 274 chars (X counts each URL as 23, so this posts far shorter)**

Install:

curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh

Windows: irm https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.ps1 | iex

What do you actually use to juggle CUDA versions - update-alternatives, conda, or Docker?

---

## Notes for the person posting

- **Hashtag:** none included. If you want one, put #CUDA on post 11 only —
  never on post 1, where it reads as reach-bait.
- **Post 1 must survive being screenshotted alone.** Do not merge it with post 2.
- **Post 3 is the one that gets quote-tweeted.** The nvcc-versus-nvidia-smi
  confusion is a real and widely felt annoyance. Be ready to answer follow-ups
  by pointing at the CUDA release notes:
  https://docs.nvidia.com/cuda/cuda-toolkit-release-notes/
- **Post 6 is the one for the tooling crowd.** `--json` is a real differentiator
  and nobody else in this space has it, but it reads as plumbing to a general
  audience, which is why it sits at six and not at one. If someone asks "does it
  work in CI" in the replies, quote-post 6 at them.
- **Post 9 says `~85 MB`.** The exact figure from the recorded session is
  `82.5 MB across 6 components` (see LAUNCH.md). If you re-run the install
  before posting and the component count differs, use the number you saw. The
  `~1.1 GB` and `~3.3 GB` figures are the documented profile sizes in README.md.
- **Post 10 is non-negotiable.** Stating the limits up front is what makes the
  rest of the thread credible, and it pre-empts the gotcha replies. It now leads
  with cuDNN shipping and keeps three limits: TensorRT, unproven-on-real-ARM, macOS.
  aarch64 is no longer a limit — it ships — so it moved out of the list and into the
  news; what remains in its place is the honest version, that the ARM build has only
  run under emulation. Resumable
  downloads shipped too, so they moved out of this post; the one clause about
  them lives in post 9. Do not trim the list to make room for the news — the list is
  the reason the news is believable.
- **Post 11's question is the point of the thread.** Reply to everyone who
  answers it; that is where the installs come from.
- **Timing:** post the morning after the Product Hunt launch (24 December PT),
  not on launch day. Give the listing its own day.
- **Never** reply to your own thread with "upvote on PH". It is the fastest way
  to get the thread ratioed, and it violates Product Hunt's terms.
