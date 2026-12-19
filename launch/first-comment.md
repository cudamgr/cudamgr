# Product Hunt — first comment

Post this **immediately** after the listing goes live, before you reply to
anything else. Product Hunt's own guidance treats a missing maker comment as a
gap, and it is the only place on the page where a visitor hears from a person
instead of a tagline.

Tightened from the draft in `LAUNCH.md`: same voice, same closing question,
about a third shorter, and updated from `0.1.0` to `0.1.1` — **which still needs
to be published as a release before this can be pasted.** See the hard gate in
the notes below.

---

## Paste this

Hey PH 👋 I'm Mohak. I've broken my own CUDA install more times than I'd like to
admit, and I built CudaMgr so I would stop doing it.

**The problem.** Every project I have wants a different CUDA toolkit. On Linux
that means a 5 GB `apt` package and hand-edited `LD_LIBRARY_PATH`. On Windows it
means a 3 GB `.exe` that quietly replaces the last one. And nothing warns you
that your driver caps an older CUDA until *after* the download.

**What CudaMgr does.** One binary. `doctor` reads your GPU and driver and tells
you the newest CUDA you can actually run. `install 12.6 --minimal` pulls NVIDIA's
own redistributables — 82.5 MB rather than 3.3 GB — checks every SHA256 against
NVIDIA's manifest, and unpacks them under `~/.cudamgr`. No root, nothing
system-wide. `cudamgr pin 12.6` writes a `.cuda-version`, and the shell hook from
`cudamgr init` applies it when you `cd`. cuDNN works the same way — `cudamgr cudnn
install 9.5 --cuda 12.6` merges it into the toolkit you already have, so the same
`eval` finds it.

```bash
curl -fsSL https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.sh | sh
```

**Honest about 0.1.1.** x86_64 only — aarch64 is refused rather than downloading
binaries that cannot run. No TensorRT yet, and cuDNN is verified on Linux x86_64
only, for both the cuda11 and cuda12 builds. macOS is out of scope because CUDA
left macOS after 10.2. Cleanup is `cudamgr uninstall` plus deleting `~/.cudamgr`.

Tell me what breaks first — that is worth more to me today than an upvote.

And what do you use right now to juggle CUDA versions: `update-alternatives`,
conda, or Docker? Genuinely curious which one I should support best.

---

## Why it is written this way

- **The identity line comes first, not the product.** "I'm Mohak, I broke my own
  install" is falsifiable and specific. "We're building the future of GPU
  tooling" is neither, and it is the sentence that makes people scroll.
- **The problem statement uses sizes, not adjectives.** 5 GB, 3 GB. Every claim
  in the middle section is checkable in the README, and a skeptical reader will
  check one of them.
- **The install command is in the comment body.** Most visitors will not scroll
  back up to a link field. If the command is not here, a fraction of them leave
  without it.
- **`0.1.1`, not `0.1.0` — and this is a hard gate.** `v0.1.1` is tagged, but as
  of 2026-12-19 the GitHub API reports **`v0.1.0` as the latest published
  release**, which is the version with the read-only `LICENSE` bug that aborts
  `cudamgr install 11.8` (`CHANGELOG.md:13-21`). `install.sh` resolves `latest`
  from that API, so unless `v0.1.1` is published first, this comment promises a
  version the install command will not deliver.

  **Verify before pasting:**
  ```bash
  curl -s https://api.github.com/repos/cudamgr/cudamgr/releases/latest \
    | grep -o '"tag_name": *"[^"]*"'
  ```
  It must print `v0.1.1`. If it prints `v0.1.0`, publish the `v0.1.1` release
  first, or change this comment to name `0.1.0` and drop the claim that the
  `11.8` install works.
- **The limits paragraph stays.** It is the single most credibility-generating
  block on the page, and it pre-empts the replies that would otherwise be
  gotchas. Do not let anyone edit it out for being "negative". cuDNN moved from
  this paragraph to the paragraph above because it now works; what is left here
  (TensorRT, aarch64, macOS, Linux-only cuDNN verification) must stay. Resumable
  downloads also moved out of this paragraph because they shipped — and per that
  rule, nothing was added back in their place.
- **The closing question is the same one from the plan.** It is concrete, it has
  three named answers, and each answer tells you which competitor to
  differentiate against next.

## Comment discipline for the day

1. **Reply within 30 minutes for the first six hours.** On Product Hunt,
   comments carry more ranking weight than upvotes now, and a maker who answers
   is the difference between "featured" and "forgotten".
2. **Answer the first question with a number.** Whatever it is — install size,
   supported versions, binary size — if you can measure it, measure it.
3. **When someone says "why not just conda / apt / Docker", agree first.** They
   are usually right for their situation. Then name the cases those do not
   cover: Windows, no root, no Docker.
4. **Do not paste the install command into every reply.** Once in the top
   comment, once more if someone asks. Otherwise it reads like a bot.
5. **Have these three ready to paste:** the `install.sh` output on a clean
   machine, `assets/gallery/01-doctor.png`, and a one-line `uninstall` cleanup
   answer.
6. **Never ask for upvotes, and never mention this file.** Both are terms
   violations, and the comments notice.
