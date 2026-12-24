# `gc`: reclaiming what nothing claims

A version manager that only grows is a disk leak with a nice interface. `cudamgr gc`
removes the two things CudaMgr itself leaves behind, and nothing else.

```console
$ cudamgr gc
📋 Reclaimable
──────────────
  13.5.1  /home/u/.cudamgr/versions/13.5.1  (unregistered tree, 3.0 MB)
  cuda_cudart-linux-x86_64-12.6.77-archive.tar.xz.part  …/downloads/…  (partial download, 2.0 MB)
  5.0 MB in total
  nothing was removed; add --yes to remove these
```

## What it will remove

| Category | What it is | How it got there |
|---|---|---|
| Unregistered tree | A directory directly inside `<root>/versions` that no `registry.json` entry names | An install killed between `mkdir` and the registry write, a registry restored from a backup, or a hand-deleted `registry.json` |
| Partial download | A `*.part` file anywhere under `<root>/downloads` | The downloader's resume file, left when a transfer failed and was never retried. `download` writes them one level down, in `<root>/downloads/<full version>/` |

## What it will never remove

- **A registered tree**, whatever state it is in. A broken install is repaired with
  `cudamgr install <version> --force`; it is not gc's to delete.
- **A tree an install is writing right now.** A registry entry is only written at the end
  of an install, so an in-flight install and a dead one look identical on disk. The
  install lock is the only thing that tells them apart, so gc takes it before deleting
  anything, and reports `skipped_in_use` instead of guessing:

  ```console
  $ cudamgr gc --yes
  ⚠️  13.5.1 is being written by another cudamgr, left alone
  ```

- **A finished download.** An archive with no `.part` suffix is what `download` was asked to
  produce, and `install` now reads it. Only resume files are reclaimed.
- **Anything outside `<root>/versions` and `<root>/downloads`.** Tree deletion goes through
  `is_direct_child`, and partial deletion through `is_inside_tree`; both canonicalise, because
  the registry never names these paths and nothing else has validated them. A symlink in
  `versions/` loses the link and not its target: `tree_bytes` does not follow links, and it
  counts a link as zero. Symlinks inside `downloads/` are neither walked nor reported, so a
  link pointing at `$HOME` cannot become a deletion.

## The bug that made this page longer

The partial-download collector listed one directory. `download` writes
`downloads/<full version>/<file>.part`, so the entry it saw was a directory, directories
were filtered out, and the answer was `nothing to reclaim`. Measured on an interrupted
`cudamgr download 11.8`, which is 21 archives and one interrupted transfer:

```console
$ du -sh ~/.cudamgr/downloads
798M    /root/.cudamgr/downloads
$ cudamgr gc              # 0.21.1
  nothing to reclaim

$ cudamgr gc              # 0.22.0
  11.8.0/libcublas-linux-x86_64-11.11.3.6-archive.tar.xz.part  (partial download, 358.0 MB)
  358.0 MB in total
  nothing was removed; add --yes to remove these

$ cudamgr gc --yes
  358.0 MB in total, 358.0 MB reclaimed
$ du -sh ~/.cudamgr/downloads
440M    /root/.cudamgr/downloads
```

The 440 MB that survived are the finished archives, which is the intended answer: they are
the user's, and the install reads them. The empty `downloads/11.8.0/` would have gone too if
it had been left empty; `remove_partial` prunes upward until a directory is not empty or the
download root is reached.
- **Lock files.** `.locks/` is left alone. Removing a lock file while another process holds
  it hands the next process a lock on a different inode, which is a worse bug than a few
  hundred empty files.

## Interface

`cudamgr gc` reports. `cudamgr gc --yes` removes. `--dry-run` wins over `--yes`, because a
contradictory pair should resolve to the harmless reading, not the destructive one. Deleting
gigabytes from a command whose whole input was `gc` would be the least forgiving interface
in this tool, which is why the default is a report even on a terminal, unlike `uninstall`
(one named version, and a prompt).

`--json` carries the same answer as data:

```json
{"dry_run": true, "removed": false,
 "orphans": [{"version": "13.5.1", "path": "...", "bytes": 3145728}],
 "partials": [{"version": "cuda_cudart...part", "path": "...", "bytes": 2097152}],
 "skipped_in_use": [], "reclaimed_bytes": 0, "reclaimed_human": "0 B", "failed": []}
```

`reclaimed_bytes` is zero until `--yes`. `failed` is not empty when a delete was refused or
the filesystem said no, so a script can tell "nothing to do" from "something went wrong"
without reading prose.

## Why it exists

`doctor` and `list` already reported unregistered trees, as a warning with no next step.
That is a diagnosis without a treatment: the user is told 1.6 GB is sitting there
unclaimed, and their only options are to leave it or to `rm -rf` by hand, which is how
people learn to delete things next to a registry they cannot see.

## Verified

`tests/gc_test.rs` builds a sandbox home with one registered tree, one orphan and one
partial, and asserts: a bare `gc` removes nothing and still lists both; `--yes` reclaims
exactly the orphan and the partial and keeps the registered tree; `--dry-run --yes` removes
nothing; a second run finds nothing; and a tree held by a live `InstallLock` is skipped,
named in `skipped_in_use`, and only removed on the run after the lock is dropped.
`src/cli/commands.rs::gc_tests` covers the size walker (a symlink out of the tree counts as
zero), the partial filter (only `*.part`, only inside `downloads/`), and the
`is_direct_child` guard refusing a path one level down.

## The other direction: `cudamgr adopt`

`gc` answers "this tree is unclaimed, make it go away". The same situation has a second
answer, and 0.16.0 gave it a command. A corrupt `registry.json` is quarantined to
`registry.json.corrupt` and the tool carries on, which is the right behaviour, but it also
turns every installed toolkit into an orphan. Before `adopt` the only remedy was
`cudamgr install <version> --force`, which downloads the whole toolkit again to recover a
500-byte file.

```console
$ cudamgr adopt 12.6
✅ Adopted CUDA 12.6.3 at /home/u/.cudamgr/versions/12.6.3 (1.2 GB)
  tree: /home/u/.cudamgr/versions/12.6.3
  nvcc: Cuda compilation tools, release 12.6, V12.6.77
  header: /home/u/.cudamgr/versions/12.6.3/include/cuda_runtime.h
  runtime: /home/u/.cudamgr/versions/12.6.3/lib64/libcudart.so
  Nothing was downloaded and nothing in the tree changed.
```

Adoption is explicit, per version, and gated:

- The tree must be **unregistered**. Registering twice is refused, not tolerated.
- The name must be **digits and dots**, the same rule the registry loader applies, so a
  directory called `backup` cannot become a version row.
- The tree must **pass the required checks `verify` runs** (nvcc answers, header present,
  runtime library present). A tree that fails is refused with the failing checks named, and
  `gc` remains the command that removes it.
- The match is by exact name or unique prefix: `adopt 12.6` finds `12.6.3`, and an ambiguous
  prefix names both candidates instead of picking one.
- The tree must not be **held by a live install lock**; that install writes its own entry
  when it finishes.
- Nothing inside the tree is written. Adoption is one registry row.

`--json` emits `{ version, path, size_bytes, size_human, checks }`.

## The cache directory is the third kind of byte

`gc` has been able to name unregistered trees (0.10), partial downloads (0.62) and finished
install archives (0.64). The cache took until 0.84.0, which is the wrong order: it is the
smallest of the three and the only one whose loss is invisible until someone is offline.
`<root>/cache` holds the CUDA and cuDNN manifests, one TensorRT index page per CUDA major, and
the wheel sizes learned from `HEAD` (0.80.0 to 0.83.0).

One line per kind since 0.86.0, with the count and the total, and the reason it stays: a reinstall reads it
instead of the network, and `install --dry-run` cannot answer "does it fit" offline without it.
`--include-caches` takes them, and only with `--yes`, like the other two flags. `doctor` reads
the same walk into `cache_bytes` since 0.85.0 and names them in its `Reclaimable:` sentence,
so the two commands that answer "what could I free" print one total for one machine. The guard is the
`is_inside_tree` check `remove_partial` already used: a path that decides a delete is checked at
the syscall that uses it, not at the place that built it.

Per file was honest at four files and unreadable at forty: the first version printed one line per
cached file, so a machine that had fetched a manifest for every release it ever tried got a wall
of lines whose only useful number was the total. The group is the directory (`manifests`) or the
class the tool writes (`TensorRT indexes`, `TensorRT wheel sizes`), and `--include-caches` still
takes every file behind the line: grouping is a display decision.

Measured on this host the day it shipped: `cudamgr gc` names the manifests, 52.9 KB in total,
next to two registered trees of 481.8 MB and 6.8 GB. The point is not
the size on this machine. The point is that the number exists at all.

## The selected toolkit keeps its archive

`--include-archives --yes` takes the finished archives of a tree that records a completed
install, because the tree is the thing that matters and the download beside it is redundant.
The exception is the tree in use right now: when it breaks, `install <version> --force` rebuilds
it from `<root>/downloads/<version>/` and touches the network not at all, which is the only way
back on a machine that has none. So that one set stays, the run names it in `archives_kept` with
the reason, and every other tree's archive is still taken.

The rule is not "never delete an archive": it is that the one archive a reader would need to
recover the toolkit they are actually using is not the one to take by default.

## The total names what it left out

`doctor`'s `Reclaimable:` sentence is built from the same walk as `gc`, so from 0.89.0 it was
missing the selected toolkit's archive with no explanation. A smaller number that nothing on
the screen accounts for reads like a file the command failed to see. The sentence now carries
the second half: `The 2.0 MB archive of 12.6.3 is kept: reinstalling that toolkit reads it
instead of the network.` When that archive is the only one on the machine, that sentence is the
whole line rather than a blank.
