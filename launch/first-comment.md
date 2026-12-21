# Product Hunt, the long-form maker comment

> **For the paste slot, use [`first-comment-short.md`](first-comment-short.md).**
> That one is 784 characters, which is what the launch practitioners converge on.
> This document is 2,904 characters and is the source for the blog announcement
> and the X thread, the "reuse your first comment as a launch post" advice.
> Keep it for those; do not paste it into Product Hunt.

Post this **immediately** after the listing goes live, before you reply to
anything else. Product Hunt's own guidance treats a missing maker comment as a
gap, and it is the only place on the page where a visitor hears from a person
instead of a tagline.

The paste body deliberately names **no CudaMgr version**, only the CUDA version the
commands use, so a release between now and the launch cannot make it promise a build
the installer will not serve. Only these notes carry a version, and they are for the
maker: check them with `./scripts/check-launch.sh` on the morning of the launch. The
last check, on 21 December, found `v0.6.22` in all four places.

The comment is also the one place the **setup action** gets explained, because the
listing description is at its character limit and the action is the thing a working
engineer will act on fastest.

---

## Paste this

Hey PH 👋 I'm Mohak. I've broken my own CUDA install more times than I'd like to
admit, and I built CudaMgr so I would stop doing it.

**The problem.** Every project I have wants a different CUDA toolkit. On Linux
that means a 4.4 GB `run` installer and hand-edited `LD_LIBRARY_PATH`. On Windows it
means a 3.2 GB `.exe` that quietly replaces the last one. And nothing warns you
that your driver caps an older CUDA until *after* the download.

**What CudaMgr does.** One binary, no root, nothing system-wide. `doctor` reads
your GPU and driver and tells you the newest CUDA you can actually run. `install
12.6 --minimal` pulls NVIDIA's own redistributables, 82.5 MB instead of 4.4 GB,
checks every SHA256 against NVIDIA's manifest, and unpacks them under
`~/.cudamgr`. `cudamgr pin 12.6` writes a `.cuda-version`; the shell hook from
`cudamgr init` applies it when you `cd`. cuDNN installs the same way. `cudamgr
cudnn install 9.5 --cuda 12.6` merges it into the toolkit you already have, so
the same `eval` finds it.

**New in 0.6, and it works in CI.** `cudamgr env --shell github` writes bare
`KEY=value` lines, so `cudamgr env --shell github >> "$GITHUB_ENV"` is the whole
integration for any runner. There is also a composite action,
`cudamgr/setup-cudamgr@v1`, which installs a toolkit without root, exports
`CUDA_HOME` and `LD_LIBRARY_PATH`, and hands you `version`, `cuda-version` and
`cuda-home` as outputs. Seven jobs test it on real GitHub runners, Windows
included.

```bash
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
```

**Prove it, don't trust it.** `cudamgr verify 12.6 --compile` runs the `nvcc` it
just installed, checks the header and the runtime library, and compiles a kernel.
No GPU needed, so the same command works in a CI job. It also catches the thing
that wastes the most time and that no file check can see: a host compiler your
CUDA version refuses. This week that check found GCC 16 on my own machine.

**Two things I got wrong, and how I found out.** `doctor --json` promised one
JSON document on stdout, then printed a second one whenever the verdict was
"incompatible", which is exactly the machine you most want a report from.
`jq .` rejected it and my own CI job caught it, because that job had been red for
an unrelated reason until I fixed the reason. And `doctor` used to suggest
`-allow-unsupported-compiler` for a too-new GCC; I measured it and it does not
work, it just fails later inside libstdc++. It now names the recipe that does:
install `g++-13` and pass `-ccbin g++-13`. Both fixes are in today's build.

**Honest about what is still missing.** aarch64 ships as of 0.6.0, one static
binary, resolving `linux-aarch64` (Jetson) or `linux-sbsa` (Grace/Hopper) per
component, verified end to end under emulation, not on real ARM hardware yet. No TensorRT yet. cuDNN is verified on Linux x86_64
only, for both the cuda11 and cuda12 builds; the Windows cuDNN path is written
but unverified. Nothing here has run a kernel on a GPU *in CI*, hosted runners
have none, so the action's test compiles and links a program and asserts the
driverless path instead. macOS is out of scope because CUDA left macOS after
10.2.

Tell me what breaks first, that is worth more to me today than an upvote.

And what do you use right now to juggle CUDA versions: `update-alternatives`,
conda, or Docker? Genuinely curious which one I should support best.

---

## Why it is written this way

- **The identity line comes first, not the product.** "I'm Mohak, I broke my own
  install" is falsifiable and specific. "We're building the future of GPU
  tooling" is neither, and it is the sentence that makes people scroll.
- **The problem statement uses sizes, not adjectives.** 4.4 GB and 3.2 GB, both
  measured with a `HEAD` request against NVIDIA's own installer URLs for 12.6.3 on
  21 Dec 2026, against 82.5 MB for the minimal profile. Every claim in the middle
  section is checkable, and a skeptical reader will check one of them.
- **The install command is in the comment body.** Most visitors will not scroll
  back up to a link field. If the command is not here, a fraction of them leave
  without it.
- **The "two things I got wrong" paragraph is the strongest block on the page,
  and it should stay.** Every launch page claims quality; almost none shows a
  bug it shipped, how it was found, and what changed. It is also the only claim
  here that a competitor cannot copy without doing the same work. Do not let
  anyone soften it into "we're always improving".
- **The CI paragraph exists because the description cannot hold it.** The listing
  description sits at 479 characters and is at its limit; the action is the
  fastest path from "I have a workflow" to "nvcc works", so it gets a paragraph
  here instead of a bullet there. Do not add it to the description by deleting a
  platform from the coverage line.
- **The version in this comment is a hard gate.** The comment names a version and
  `install.sh` resolves one; if they disagree, the comment promises something the
  install will not deliver. That actually happened: with `v0.1.1` tagged but
  unpublished, `install.sh` resolved `v0.1.0`, the version whose read-only
  `LICENSE` bug aborted `cudamgr install 11.8` (`CHANGELOG.md:13-21`).

  **Verify before pasting:**
  ```bash
  curl -s https://api.github.com/repos/cudamgr/cudamgr/releases/latest \
    | grep -o '"tag_name": *"[^"]*"'
  ```
  As of 21 Dec it prints `v0.6.21`. Whatever it prints is the number this comment
  must say; if it is older than the last release in `CHANGELOG.md`, cut that
  release rather than editing the comment down. If it prints something older than
  `v0.5.0`, delete the CI paragraph as well. `env --shell github` did not exist
  before it, and `verify` (below) did not exist before 0.6.18.
- **The limits paragraph stays.** It is the single most credibility-generating
  block on the page, and it pre-empts the replies that would otherwise be
  gotchas. Do not let anyone edit it out for being "negative". cuDNN and
  resumable downloads moved *out* of it because they shipped; nothing was added
  back to replace them, and the Windows cuDNN line is new because that path is
  genuinely unverified. The "no GPU in CI" line is there for the same reason: a
  reader who assumes a green badge means a tested kernel will find out
  otherwise, and it is better they read it here. If a limit stops being true,
  delete it, but only then.
- **The closing question is the same one from the plan.** It is concrete, it has
  three named answers, and each answer tells you which competitor to
  differentiate against next.

## Comment discipline for the day

1. **Reply within 30 minutes for the first six hours.** On Product Hunt,
   comments carry more ranking weight than upvotes now, and a maker who answers
   is the difference between "featured" and "forgotten".
2. **Answer the first question with a number.** Whatever it is, install size,
   supported versions, binary size, if you can measure it, measure it.
3. **When someone says "why not just conda / apt / Docker", agree first.** They
   are usually right for their situation. Then name the cases those do not
   cover: Windows, no root, no Docker.
4. **Do not paste the install command into every reply.** Once in the top
   comment, once more if someone asks. Otherwise it reads like a bot.
5. **Have these three ready to paste:** the `install.sh` output on a clean
   machine, `assets/gallery/01-doctor.png`, and a one-line `uninstall` cleanup
   answer.
6. **When someone asks "does it work in CI"**, that is the action question now.
   Answer with the two lines, not a promise:
   ```
   - uses: cudamgr/setup-cudamgr@v1
     with: { cuda: 12.6 }
   ```
   and, if they do not want an action, `cudamgr doctor --json | jq -e '.ok'`.
   It is the highest-signal reply you can give on this page, because it is the
   one thing no competitor in this space does.
7. **Never ask for upvotes, and never mention this file.** Both are terms
   violations, and the comments notice.
