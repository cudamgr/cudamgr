# Proposal: a neutral home for CudaMgr

This is the text to send, not a decision that has been made. It exists so that sending it
is one paste rather than an afternoon of drafting, and so that the claims in it can be
checked against the repository before anyone reads them.

Status: not submitted. Nothing has been sent to any foundation.

## The one paragraph

CudaMgr is an Apache-2.0 command line tool that installs NVIDIA CUDA toolkits, cuDNN and
the TensorRT runtime without root, verifies every artifact against NVIDIA's own digests,
and activates a version in the current shell. It is 0.11.0, released with signed
checksums, and it exists because the official installer needs root and rewrites system
state, while every team that runs more than one toolkit needs neither. The maintainer
would like to donate it to a neutral foundation, because a packaging layer used by an
entire hardware ecosystem should not be owned by one person or one vendor.

## What the project actually is

| Property | State on 2026-12-22 |
| --- | --- |
| Version | 0.11.0, released with `SHA256SUMS.sig` (ed25519), verified by the binary and both installers |
| Licence | Apache-2.0 |
| Platforms | Linux x86_64, Linux aarch64, Windows x86_64; macOS refuses with a reason |
| Install paths | No root, no `sudo`, state under `CUDAMGR_HOME` or `~/.cudamgr` |
| Coverage | CUDA toolkits (three profiles), cuDNN, TensorRT runtime, activation for bash, zsh, fish, PowerShell, GitHub Actions |
| Verification | Every artifact checked against a published digest; a file at the final path is always complete |
| Enterprise | Mirrors for the CUDA, cuDNN and TensorRT origins; self-update from a mirror with the release signature still checked |
| Documentation | `docs/kb/`, one page per area, each claim measured and each page indexed by a test |
| Tests | 300+ unit tests, integration suites that run the real binary, Windows and Ubuntu 22.04/24.04 in CI, a weekly job that installs from NVIDIA and compiles a kernel |
| Governance | `GOVERNANCE.md`: one maintainer today, a kernel-style `MAINTAINERS` map, tests as the contract |

The evidence for each row is a file or a command in the repository, and the changelog
names the objective of every release since 0.6.22 so the direction is auditable.

## Why a foundation, and which one

A tool that installs NVIDIA software, on machines that often belong to research groups
and universities, is infrastructure. Infrastructure owned by one person has two problems
that no amount of code quality fixes: continuity, and the appearance of vendor capture.
The project is not affiliated with NVIDIA, and it should not look as if it is waiting to
be.

The natural homes, in order:

1. **The Linux Foundation**, as a standalone project or under a hosting programme such as
   the Open Mainframe style "one project, one neutral home" arrangement. The project is
   Linux-first, packaging-shaped, and the foundation already hosts comparable tooling.
2. **The Open Source Security Foundation (OpenSSF)**, if the emphasis is put on the
   supply chain half: signed releases, mirrors, verified artifacts, and an installer that
   refuses bytes nobody signed. The packaging side is the smaller half of this project's
   risk surface.
3. **The CNCF**, if the framing is developer experience for AI infrastructure. The fit is
   looser: this is not an orchestrator.

## What is donated

- The repository, its history, and the name.
- The release signing key, or a rotation to a foundation-controlled key with the public
  half published and pinned in a release. A documented rotation is part of the transfer,
  not an afterthought.
- The install script domains, if the foundation wants to host them. Today the canonical
  path is the GitHub release, which needs no domain.
- The `MAINTAINERS` map, which becomes the foundation's to extend.

## What is asked for

Not money for a rewrite. The asks are small and concrete:

1. **CI and release infrastructure.** macOS and Windows runners, and an artifact store
   that is not one person's GitHub account. The current CI is seven jobs on GitHub-hosted
   runners.
2. **A neutral release channel and a security review.** An independent review of the
   installer, the update path and the signature scheme, published in `docs/audits/`.
3. **A second maintainer's time**, or help finding one: the bus factor is one, and that
   is the largest real risk in this project.
4. **Trademark stewardship**, so the name can be defended without a company behind it.

## What the maintainer does not want

- A relicensing. Apache-2.0 stays.
- A governance model with a board that outvotes the people writing the code. The
  kernel-style model in `GOVERNANCE.md` is the proposal: owners per area, tests as the
  contract, evidence over preference.
- A rebrand that discards the name users already type.

## On the compiler question

There is a stated ambition to write a compiler with CudaMgr. Putting it in a donation
proposal would be a promise nobody can keep in a year, so it is scoped here instead, as a
separate RFC that only starts when three conditions hold:

1. **A user problem that `nvcc` cannot solve.** Version management, activation and
   packaging are solved. Compilation is not the bottleneck for the people who filed the
   issues this tool has actually received.
2. **A defined target.** The credible first artifact is not a new front end but a
   verifiable build service: take a kernel, compile it with the toolkit under
   `cudamgr env`, record the toolkit version, flags and the resulting PTX/SASS digest, and
   make that reproducible later. That is a packaging and provenance problem, which this
   project already understands, rather than a language problem it does not.
3. **At least two maintainers.** A compiler with a bus factor of one is a liability, and
   this proposal is partly about fixing that bus factor.

What exists today is the honest smaller version: `cudamgr verify <version> --compile`
builds a trivial kernel with the installed toolkit, which proves the toolchain works but
is not a compiler and is not described as one.

## How to check this document

```bash
# The claims in the table, from the repository itself.
cat CHANGELOG.md | grep -c '^\*\*Objective:\*\*'   # releases with a stated objective
ls docs/kb | wc -l                                  # knowledge base pages
cargo test --locked -q | grep -c 'test result: ok'  # suites that pass
gh release view v0.11.0 --json assets -q '.assets | length'  # 10 assets, signed
```

If a number here disagrees with the repository, the repository is right and this document
is stale.
