# CudaMgr knowledge base

Notes a maintainer needs and a newcomer cannot guess from reading one file. Every
claim here is anchored to code or to a command whose output is recorded; if a
statement goes stale, the file:line reference is what tells you to re-check it.

Start with [architecture.md](architecture.md) for the shape of the program, then
the subsystem you are touching. [invariants.md](invariants.md) is the short list
of things that must stay true, read it before changing the installer or the
environment renderer, because both have already shipped a bug that broke users.

| File | Covers |
|---|---|
| [architecture.md](architecture.md) | Process entry, command dispatch, module map, data flow of one install |
| [ci.md](ci.md) | The GitHub Action, its three-line contract, and the traps that cost a CI round trip |
| [json-schema.md](json-schema.md) | `--json` envelope, per-command payloads, and the one rule that keeps stdout parsable |
| [invariants.md](invariants.md) | The properties that must hold across every change, and the bugs that taught us |
| [security.md](security.md) | The threat model, the no-shell rule and its guard, the two real fixes, and how a report is answered |
| [dependencies.md](dependencies.md) | What is allowed in the tree, the two advisories that hit it, how each was closed, and the triage order |
| [install-pipeline.md](install-pipeline.md) | Redist manifest → plan → download → verify → extract → merge → registry |
| [network.md](network.md) | Proxies, certificates and offline behaviour, with the proxy matrix measured against a released binary |
| [shell-activation.md](shell-activation.md) | `env`, `init`, `use`, `pin`, the hook, and per-shell rendering |
| [nvcc-shadow.md](nvcc-shadow.md) | Which `nvcc` your shell runs and which `libcudart` it loads: why a membership test cannot see a shadow, and the five states each check reports |
| [toolchain-compatibility.md](toolchain-compatibility.md) | The three gates between an install and a working `nvcc`: driver, GCC, glibc, with the measurements |
| [process.md](process.md) | How this project is run: ownership, commit contract, and what was borrowed from the kernel |
| [platforms.md](platforms.md) | What differs on Windows, and what is still unverified |
| [containers.md](containers.md) | What a container can see of the driver, the `nvidia-smi` header change that made `doctor` blind, and the two flags that matter |
| [releasing.md](releasing.md) | Tag → CI → release → installer resolution, and the two rules that bit us |
| [self-update.md](self-update.md) | `cudamgr update`: which release, which asset, which bytes are trusted, and how the file is replaced |
| [testing.md](testing.md) | What the suite covers, what it deliberately does not, how to reproduce a real install |
| [triage.md](triage.md) | How to read a bug report, what to ask for, which logs answer which question |
| [bugreport.md](bugreport.md) | `cudamgr bugreport`: what it collects, what it redacts, and what it deliberately keeps |
| [cudnn-plan.md](cudnn-plan.md) | cuDNN: which manifest it actually lives in, how `cudnn install` was built, what was checked against NVIDIA's servers |
| [performance.md](performance.md) | Time and disk: what was measured, what was not, and why a wall clock is the link and not the tool |
| [gc.md](gc.md) | Unclaimed trees in both directions: what `cudamgr gc` reclaims, what `cudamgr adopt` re-registers, and what both refuse |
| [tensorrt.md](tensorrt.md) | TensorRT: why it installs from the pip index, which wheel a machine gets, what the runtime install cannot provide, and what was measured |

Not a KB page but the one to read before a launch:
[`docs/audits/first-run.md`](../audits/first-run.md), the install → `doctor` →
`install` → `use` → `env` path run against the *published* release with an empty
`HOME`, which is the only test that sees what a stranger sees.

## How this stays honest

- Numbers (`82.5 MB across 6 components`, `4 MB binary`) come from a real run and
  say which version they were measured on.
- Anything about Windows that has not executed on Windows is labelled
  **unverified** and points at `docs/audits/windows.md`.
- When you fix something, add the reason it broke to
  [invariants.md](invariants.md) rather than deleting the note. The next person
  will otherwise reintroduce it, twice already, the same class of bug arrived
  through a different file.
- When a fix closes one instance of a class of bug, the same turn names the other
  instances and either closes them or says why not. The concurrency bugs of
  21 December arrived that way twice: a lost registry update, then a shared `.part`
  file, then two more writers on the same tree that only a grep for the primitive
  would have found.
