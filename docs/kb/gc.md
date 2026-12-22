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
| Partial download | A `*.part` file directly inside `<root>/downloads` | The downloader's resume file, left when a transfer failed and was never retried |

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

- **Anything outside `<root>/versions` and `<root>/downloads`.** Both deletions go through
  `is_direct_child` first, which canonicalises the parent, because the registry never names
  these paths and nothing else has validated them. A symlink in `versions/` loses the link
  and not its target: `tree_bytes` does not follow links, and it counts a link as zero.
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
