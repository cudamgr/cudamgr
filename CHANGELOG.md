# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project uses
[semantic versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.92.0] - 2026-12-24

**Objective:** Finish the rotated file in `logs --follow`, because the writer moves the lines it just wrote to `cudamgr.log.1` and the follower was watching the other path.

### Fixed

- **The lines between the last poll and the rotation are printed.** The writer renames the log
  when it passes 2 MiB, so everything written in that window lands in `cudamgr.log.1`. The loop
  now reads that file from its offset first and then follows the new one from the first line,
  which is the difference between watching an install and missing the line that explains it.
- **A replaced file is noticed by identity, not by size.** A follower that started on a nearly
  empty log holds a small offset, and the new file can pass it before the next poll; the loop
  compares device and inode on Unix and volume and file index on Windows, with the size check
  kept for a truncation, where the file is the same one.
- **Neither path prints a line twice.** The test asserts each line appears exactly once, because
  a duplicate is as misleading as a gap when the reader is watching a failure happen.

## [0.91.0] - 2026-12-24

**Objective:** Let `cudamgr logs` follow the file while a long install runs, because the command it pointed at was a snapshot taken after the fact.

### Added

- **`logs --follow`, or `-f`.** It prints the tail (`--lines`, default 50) and then every line
  appended after that point, which is the question a reader has while a four gigabyte install is
  running. Interrupting stops it, the same way it stops `tail -f`. The loop rereads the file when
  it gets shorter, because the writer rotates it at 2 MiB and a follower that kept its old offset
  would silently skip the new content.
- **An empty log reads as waiting, not as following.** A fresh install creates the file before it
  has anything to say, so `--follow` says it is waiting for the first line instead of printing a
  heading with nothing under it. A log that does not exist yet is the same state and the same
  sentence.
- **Two combinations are refused with the reason.** `--follow --json` has no single document to
  emit, and half an envelope plus a stream would break every parser of this command; `--follow
  --path` answers a different question. Both name the problem instead of printing something
  unusable.

## [0.90.0] - 2026-12-24

**Objective:** Explain the archive `gc` keeps, because a smaller total with no explanation reads like a file the command missed.

### Changed

- **`doctor` names the kept archive and why.** Since 0.89.0 the toolkit in use keeps its
  archive, so it is missing from `reclaimable_archives_bytes`. The sentence now carries the
  reason instead of leaving a reader to wonder:
  `3.0 MB in install archives no reinstall needs (cudamgr gc --yes --include-archives). The
  2.0 MB archive of 12.6.3 is kept: reinstalling that toolkit reads it instead of the network.`
  When that archive is the only one on the machine the sentence is the second half alone,
  rather than nothing.
- **The document carries the pair.** `kept_archive_version` and `kept_archive_bytes` are filled
  from the same walk that produces the reclaimable total, so the two cannot describe different
  machines.

## [0.89.0] - 2026-12-24

**Objective:** Keep the archive of the toolkit in use, because that one file is how a machine with no network reinstalls the tree it is actually running.

### Changed

- **`gc --include-archives` leaves the selected toolkit's archive alone.** The archive beside a
  finished tree is redundant until the tree breaks: then `install <version> --force` rebuilds it
  from `<root>/downloads/<version>/` and touches the network not at all, which is the only way
  back on a machine that has none. That one set stays, the run names it in `archives_kept` with
  the reason, and every other tree's archive is still taken.
- **The rule lives in the archive walk, not in `gc`.** `doctor` sums the same walk into
  `reclaimable_archives_bytes`, so a rule written only in `gc` would have made the two commands
  print different totals for one machine, which is the thing the pair was built to prevent. A
  test asserts both readings of the same fixture.
- **Five existing fixtures now own an unselected tree, or select nothing.** They were written
  when any completed tree's archive was reclaimable, so each one measured the new rule by
  accident. None of them changed what it asserts about `gc` or `doctor`.

## [0.88.0] - 2026-12-24

**Objective:** Warn at the moment of selection when the toolkit just picked cannot build for the card in this machine, instead of leaving that to a compiler error in someone else's project.

### Added

- **`use` asks the card question, and answers it in one sentence.** A toolkit older than the
  silicon compiles for an architecture the card does not have, and the failure arrives later, in
  a build log, naming `nvcc` rather than the version that was selected minutes before. The
  selection still happens: cross-compiling for another machine is a real reason to pick an older
  toolkit, so this is a warning, not a refusal. The sentence names the card, the newest
  architecture the tree knows, and the command that answers the same question for every tree
  (`cudamgr doctor`).
- **The document carries the same pair.** `use --json` gains `card_supported` and `card_warning`,
  the card's answer beside the driver's `runnable` and `driver_warning`. `card_supported` is
  three-valued for the same reason: `null` means no card was read, which is every build host and
  container, and a missing answer is not a `false`.

## [0.87.0] - 2026-12-24

**Objective:** Answer the card question for every toolkit `doctor` lists, which is what `verify --all` tells a user it is doing, instead of for one of them.

### Changed

- **Each toolkit row carries its own verdict.** A machine with an `apt` toolkit under `/opt/cuda`
  and two trees in `~/.cudamgr` had one sentence about one of them, and the reader had to work out
  which row it belonged to. Every row in `toolkits[]` now carries `card_supported`, `newest` and
  the `card` the verdict is about, and the text view prints it beside the size:
  `13.5 at /opt/cuda (6.0 GB) [builds for sm_75]`. The question costs one `nvcc` run per tree,
  which is the process the single answer already paid for.
- **A toolkit that cannot be asked says nothing.** No card was read, or the tree's `nvcc` is gone:
  the row reports `null` rather than claiming the worst, and the `verify` question is left to the
  command that runs the checks.
- **The single answer stays where it was.** `toolkit_arch` still names the one toolkit worth
  using; the rows add to it rather than compete with it, and a test asserts both readings from one
  document so they cannot drift into two different answers.

## [0.86.2] - 2026-12-24

**Objective:** Stop two tests from racing over state they share with the rest of the process, which is what made the same commit pass and fail on alternating runs.

### Fixed

- **The stub `doctor` test compiled its stubs without a lock.** `stub()` is a check-then-compile:
  it asks whether the target exists and runs `rustc` if it does not. Two tests in the file run on
  two threads and both reach for `nvidia-smi` on their first `Sandbox::run`, so both could see the
  target missing and both could compile into the same path, and one test's `cudamgr` could then
  execute a program the other test was still writing. Windows refuses to start such a file, so
  `nvidia-smi` looked absent, the GPU fell back to WMI, and the card half of the answer read
  `Microsoft Hyper-V Video` with no compute capability on a machine where the stub answers `12.0`.
  The check and the compile now sit under one process-wide lock, and the card assertion is one
  assertion again on both platforms instead of a Unix claim and a Windows workaround.
- **The second test depended on the first test having compiled `nvcc`.** `PATH` for every child
  process is the shared stub directory, but only one test built the compiler stub, so on a fast
  machine the other test ran `cudamgr` in a directory holding `nvidia-smi` and no `nvcc`. The
  toolkit half of the document then fell through to this host's `/opt/cuda` and the assertion
  about an `11.8` compiler read `13.5`. Both stubs are now compiled once in `Sandbox::new`, before
  any test uses the directory, so the fixture no longer depends on test order or on timing.
- **The signature tests shared one process-wide key.** Six tests each call `set_key`, and
  `cargo test` runs them on parallel threads, so one test's key could replace another's mid
  verification and the failure read "the signature ... does not verify", a sentence about the
  wrong thing. Measured on this host as an intermittent red `cargo test --lib`, then five green
  runs in a row after the lock. That is the third instance of this class in this file's history,
  which is why `docs/kb/testing.md` states the rule rather than the incident.

## [0.86.1] - 2026-12-24

**Objective:** Stop the cache grouping from reading only the Linux separator, so a Windows machine groups its manifests instead of calling them `other`.

### Fixed

- **`cache_kind` splits on both separators.** The name it classifies is a relative path rendered
  by `Path::display`, so a Windows run hands it `manifests\redistrib_12.6.3.json`. Splitting on
  `/` alone put every manifest on Windows in `other`, and the grouping that shipped in 0.86.0
  was therefore invisible on the platform half the project's users run.
- **A unit test feeds it a Windows-shaped name on any host.** The input that matters cannot come
  from the machine the test runs on, which is why the rule is proven with a literal
  `manifests\redistrib_12.6.3.json` rather than by running the walk.

### Changed

- **`docs/kb/testing.md`** records the rule: a function that classifies a rendered path splits on
  both separators, and its test supplies the one the host does not produce.

## [0.86.0] - 2026-12-24

**Objective:** Group the cache lines in `gc` by kind, so a machine with a year of cached manifests gets one line with a total instead of a wall of them.

### Changed

- **The cache is reported by kind, not by file.** `0.84.0` printed one line per cached file,
  which is honest at four files and unreadable at forty. Each line now names the kind, the count
  and the total: `manifests  (6 files, 60.0 KB, kept: a reinstall and an offline preview read it)`.
  The kind is the directory under the cache (`manifests`) or the class the tool writes
  (`TensorRT indexes`, `TensorRT wheel sizes`), and anything unrecognised falls back to `other`
  rather than being guessed at.
- **`--include-caches` still takes every file behind the line.** Grouping is a display decision
  and must not change what a delete does; the test asserts eight files gone while one line says
  `6 files`.

### Added

- **`cache_groups` in `gc --json`**: `{ kind, files, bytes }`, sorted by kind. `caches` stays per
  file, because a script may want the names; the two are summed from one walk and the test holds
  them equal.
- **`tests/gc_cache_grouped_test.rs`**, three tests: six manifests as one line with `60.0 KB`,
  `--include-caches` taking all eight files, and the groups adding up to `caches[]`.

## [0.85.0] - 2026-12-24

**Objective:** Have `doctor` name the cache the same way `gc` does, so the two commands that report reclaimable bytes keep agreeing after 0.84.0.

### Fixed

- **`doctor` counts the cache.** `gc` learned to name every cached file in 0.84.0 and the
  `Reclaimable:` line did not, so two commands answering "what could I free" printed different
  totals for one machine, the same drift 0.71.0 fixed for partial downloads. The sentence is
  built once (`SystemReport::reclaimable_note`) and now has three clauses: archives, partial
  downloads, cached manifests and indexes, with the flag each one needs.
- **`cache_bytes` in `doctor --json`**, from the same walk `gc` reports as `caches[]`, so the
  number a script reads and the number a reader sees come from one measurement.

### Added

- **`tests/doctor_cache_test.rs`**, four tests: 100 KiB named in the summary with
  `--include-caches`, the identical sentence in `--verbose`, `cache_bytes` equal to the sum of
  `gc`'s items, and no sentence at all on a machine with no cache.

## [0.84.0] - 2026-12-24

**Objective:** Have `gc` account for the cache directory: the manifests, indexes and remembered sizes it could drop, so the one directory nobody looks at is not the one that grows forever.

### Added

- **`gc` names every cached file, with its size and why it stays.** `<root>/cache` holds the
  CUDA and cuDNN manifests, one TensorRT index page per CUDA major, and the wheel sizes learned
  from `HEAD`; three of those four arrived in the last five releases, and nothing reported any of
  them. Each is listed relative to the cache (`manifests/redistrib_12.6.3.json`) because a cache
  file has no version of its own.
- **`--include-caches`, with `--yes`, takes them.** Kept by default for the reason the archives
  are: a reinstall reads them instead of the network, and an offline preview cannot answer
  without them. The delete is guarded by `is_inside_tree`, the check `remove_partial` already
  uses: a path that decides a delete is checked at the syscall that uses it.
- **`caches`, `caches_kept` and `caches_reclaimed_bytes` in `gc --json`**, and the cache bytes
  are part of `reclaimed_bytes` when they are taken.
- **`tests/gc_cache_test.rs`**, four tests: every file named and nothing removed by a plain run,
  `--yes` alone keeping the caches, `--include-caches` freeing exactly the fixture's 100 KiB,
  and the flag refused without `--yes`.

### Changed

- **`docs/kb/gc.md`** records the three kinds of byte and the measurement on this host: two
  manifests, 4.9 KB and 48.0 KB, in a 52.9 KB total beside two registered trees.

## [0.83.1] - 2026-12-24

**Objective:** Stop the fit tests from assuming the home directory is the one they set, so Windows runs the same assertions as Linux.

### Fixed

- **Four test files asserted `~/.cudamgr` on a fabricated home.** `fsutil::tildify` asks
  `dirs::home_dir()`, which on Windows answers from `SHGetKnownFolderPath` and not from the
  `HOME`/`USERPROFILE` a sandbox sets. The sandbox root is
  `C:\Users\runneradmin\AppData\Local\Temp\...`, so the path is not shortened, and
  `tests/install_fit_test.rs`, `tests/addon_fit_test.rs`, `tests/tensorrt_fit_test.rs` and
  `tests/doctor_storage_volume_test.rs` failed on Windows for a reason unrelated to the lines
  they test. They now assert the figure and that a volume is named, which is the claim.
- **`tests/tensorrt_fit_test.rs` also seeded one platform.** Its page named only
  `manylinux_2_28_x86_64`, so `select_wheel` found nothing on Windows and the test failed before
  reaching its assertion. The fixture publishes a `win_amd64` wheel beside it, which is what the
  release it exercises would see.
- **The gate was read from the wrong workflow.** Five releases, `0.79.0` to `0.83.0`, were
  published with a red Windows job and release notes that said the gates were green, because
  the check was `gh run list --branch main --limit 1`, which returns the newest run of *any*
  workflow. `setup-action` passes while `CI` fails. The check is now
  `gh run list --workflow CI --commit <sha>`.

### Changed

- **`docs/kb/ci.md`** records the wrong-workflow trap, and **`docs/kb/testing.md`** records why
  a fabricated home cannot be asserted in its short form.

## [0.83.0] - 2026-12-24

**Objective:** Have the TensorRT preview answer whether the wheel fits, from the measurement its refusal reads, now that its index can be read offline.

### Added

- **The wheel size is remembered, so the preview can answer offline.** The index publishes a
  digest but no size, so the plan asked the server with a `HEAD` request; offline that failed,
  `download_bytes` was `None`, and the space check (which runs after the preview returns) never
  ran at all. Every size the server reports is now written to
  `<root>/cache/tensorrt_cu<major>_libs.sizes.json` and read back when there is no server.
- **`Space` on the TensorRT plan**, and `fits`, `needed_bytes` and `available_bytes` in the
  document, the same three fields `install` and `cudnn install` carry. `fits` is `null` when no
  size is known, never `false`.

### Changed

- **The TensorRT refusal reads the plan's measurement instead of probing the disk again**, the
  same shape as the other two installs, so a preview and a refusal cannot disagree.

### Added

- **`tests/tensorrt_fit_test.rs`**, three tests over a seeded index and a seeded size, against
  `CUDAMGR_PYPI_MIRROR=https://pypi.invalid`: a 300 MiB wheel fits and the line reads
  `900.0 MB`, a 2 TiB wheel says it would be refused, and the document carries the three facts.

## [0.82.0] - 2026-12-24

**Objective:** Cache the TensorRT wheel index the way the CUDA and cuDNN manifests are cached, so a TensorRT install and its preview work with no network.

### Added

- **The TensorRT index is cached, one page per CUDA major.** Every successful fetch is written
  to `<root>/cache/tensorrt_cu<major>_libs.index.html`, and a failed fetch falls back to it with
  one line on stderr. One file per major because the page is per major: a merged file would
  answer a CUDA 11 question from CUDA 12's list.
- **A 404 is not cached and does not consult the cache.** "This major publishes no packages" is
  an answer about today, not a network failure, and freezing it would hide the release NVIDIA
  publishes next month.
- **`tests/tensorrt_offline_test.rs`**, three tests against
  `CUDAMGR_PYPI_MIRROR=https://pypi.invalid`: a seeded page answers newest first, an empty cache
  is an error naming the index and its URL, and an unreachable mirror is not reported as an
  empty index. The last one is the distinction the cache must not blur, because an empty list
  resolves to a plan for nothing.

### Changed

- **`docs/kb/network.md`** records the third cache and the 404 rule.

## [0.81.0] - 2026-12-24

**Objective:** Have the cuDNN preview answer whether the download fits, from the measurement its refusal reads, now that its manifest can be read offline.

### Added

- **The cuDNN plan carries its space answer.** `cudnn install` and `cudnn install --dry-run`
  print a `Space` line under `Download`: the free space on the volume the archive merges into,
  in the unit measured, and the requirement, which is the archive tripled for extraction and
  the merge. When the volume is short the line says `This install would be refused`, in the
  preview rather than after 700 MB.
- **`fits`, `needed_bytes` and `available_bytes` in the `cudnn install` document**, with the
  same meaning they have on `install`: `null` is "not known", never "no".

### Changed

- **`SpaceCheck` serves both commands.** It gained `for_bytes`, and the toolkit and add-on
  paths both read it, so "does it fit" has one implementation and one sentence. The cuDNN
  refusal no longer probes the disk a second time.

### Added

- **`tests/addon_fit_test.rs`**, three tests over a cuDNN manifest seeded into the cache
  `0.80.0` added, against `CUDAMGR_MIRROR=https://mirror.invalid`: a 300 MiB archive fits and
  the line names the volume and `900.0 MB`, a 2 TiB archive says it would be refused, and the
  document carries the same three facts.

## [0.80.0] - 2026-12-24

**Objective:** Cache the cuDNN manifest the way the CUDA one is cached, so an add-on install and its preview work with no network.

### Added

- **The cuDNN manifest is cached, and answered from disk when the index is not.** Every
  successful fetch is written to `<root>/cache/manifests/cudnn_redistrib_<version>.json`, and a
  failed fetch falls back to it with one line on stderr, the same contract the CUDA manifest
  has had since the offline cache landed. The prefix is not cosmetic: CUDA and cuDNN versions
  look alike (`9.17.1` is a cuDNN release), so a shared file name would let one release answer
  for the other.
- **`tests/cudnn_offline_test.rs`**, two tests against `CUDAMGR_MIRROR=https://mirror.invalid`,
  which is reserved by RFC 2606 and costs one failed lookup rather than a request to NVIDIA: a
  seeded cache answers, and an empty cache is still an error naming the manifest. The second
  test is the one that matters as much as the first: a fallback that invents an empty document
  would build a plan that downloads nothing and reports success.

### Changed

- **`docs/kb/network.md`** records the second cache and why the two names are distinct.

## [0.79.0] - 2026-12-24

**Objective:** Have `install --dry-run` answer whether the install fits, from the measurement the refusal reads, so the one command run before a multi-gigabyte download can say yes or no.

### Added

- **The install plan carries its space answer.** `install` and `install --dry-run` print a
  `Space` line: the free space measured on the volume the toolkits go to, in the unit measured,
  and the requirement, which is the download tripled for extraction. When the volume is short
  the line says `This install would be refused`, and it says it in the preview rather than
  after a download has started.
- **`fits`, `needed_bytes` and `available_bytes` in the `install` document**, for both the dry
  run and the real install, because the two emit one shape. `fits` is `false` only when both
  sides are known, and `null` when the plan has no size or the probe failed.

### Changed

- **One measurement, two readers.** `SpaceCheck` is built once before either branch: the
  preview prints it, and the refusal reads it instead of probing again. Before this, a preview
  that said nothing and an install that refused could describe the same machine, and the dry
  run could not answer the question it exists for.
- **`docs/kb/json-schema.md`** documents the three fields and the `null` rule.

### Added

- **`tests/install_fit_test.rs`**, four tests over a manifest seeded into the cache the
  offline fallback reads, with `CUDAMGR_MIRROR=https://mirror.invalid`: the `Space` line names
  the volume and `9.0 MB`, the preview writes no version or downloads directory, a plan with a
  2 TB requirement says it would be refused, and the document carries the same three facts.

## [0.78.0] - 2026-12-24

**Objective:** Stop `doctor` calling a machine incompatible for having less than six gigabytes free when it is not installing anything.

### Fixed

- **A small volume is a warning, not a failed machine.** `doctor` reported "Insufficient disk
  space" as an error whenever the volume had less than a flat six gigabytes free, which made
  the status `Incompatible` and the command exit non-zero. A machine that runs CUDA perfectly
  well was therefore reported as broken because its disk was small, by a command that installs
  nothing. The warning now names the figure it measured, the volume it is about, and what a
  full install wants, and it points at `cudamgr install --minimal` for a machine that cannot
  find six gigabytes. The requirement still applies where it is spent: the install pre-checks
  (0.77.0).

### Added

- **`SystemReportGenerator::analyze_compatibility` is public**, so the verdict `doctor` prints
  can be tested from outside the module that computes it.

- **`tests/doctor_space_status_test.rs`**, two tests: a volume with 2 GB free produces a
  warning naming `2.0 GB available` and `/home/someone` with no errors, and a roomy volume is
  not warned about at all. The machine is built in the test, because no CI runner has a small
  enough disk on purpose.

## [0.77.0] - 2026-12-24

**Objective:** Refuse an install for the space it actually needs, compared as bytes, so a volume with room is not refused for rounding.

### Fixed

- **The three pre-install checks compare bytes.** They took the probe's answer as whole
  gigabytes and rounded the requirement up, so a volume with 2.5 GiB free was refused a
  2.1 GiB install with a sentence that contradicted itself: "need about 2.1 GB, have 2.5 GB
  available". `StorageInfo::has_room_for(bytes)` compares what was measured against what the
  plan says it will download, tripled for extraction, and `check_space_requirement` now
  delegates to it rather than keeping a second rule. A report cached before the byte fields
  existed falls back to its gigabyte count, and a probe that failed still never blocks.

### Added

- **`tests/install_space_test.rs`**, four tests: 2.5 GiB free holds a 2.1 GiB install, 2 GiB
  does not but exactly 2 GiB does, 900 MB holds a 664 MB install, and an unmeasured volume has
  room for anything. The first test also asserts the two rounded figures that caused the
  refusal, so the fixture cannot quietly stop reproducing the bug.

## [0.76.0] - 2026-12-24

**Objective:** Say which volume the free-space figure describes, so a reader whose `~/.cudamgr` is on a second disk is not told the wrong one.

### Fixed

- **`doctor` measures the volume cudamgr installs into.** The probe used the platform default,
  `/usr/local/cuda` on Linux, while toolkits go to `~/.cudamgr/versions`. On a machine whose
  `/home` is a second disk those are two filesystems, so the free-space figure described a
  volume the toolkits never touch, and the pre-install check in the report could fail a
  machine that had room. `StorageInfo::reported_path()` now asks the state root, and falls
  back to the platform default only when the root cannot be resolved.
- **The line names the volume.** `Storage: 28.5 GB available` did not say which disk the
  number was about, so a reader could not tell the two cases apart. It reads
  `Storage: 28.5 GB available for ~/.cudamgr`, from `fsutil::tildify`, which shortens only a
  path under home and only at a component boundary.

### Added

- **`tests/doctor_storage_volume_test.rs`**, three tests: the probe records the state root in
  `install_path` with a real byte count, the summary names `~/.cudamgr`, and the summary and
  `--verbose` print one sentence.
- **`fsutil::tildify`**, the short form the documentation already uses for
  `~/.cudamgr/versions/12.6.3`.

## [0.75.0] - 2026-12-24

**Objective:** Print the free space `doctor` measured in the unit it measured, so a nearly full disk is not `0 GB available`.

### Fixed

- **`StorageInfo` keeps the bytes the probe returned.** The struct held only the probe's
  answer divided by a gibibyte, and every printer formatted that integer, so a volume with
  900 MB free printed `Storage: 0 GB available` and the error that blocks an install said
  `Available: 0 GB`. Zero is the one answer a reader cannot act on, and a nearly full disk is
  exactly when the line is read. The gigabyte counts stay, so nothing that consumed them
  changes, and the byte fields are `serde(default)` because a report cached by an older build
  has only the counts: zero means "not recorded" and the counts are the fallback.
- **The summary no longer prints `0 GB available` for a volume it could not read.** It
  formatted the count unconditionally while the verbose report said `unknown (reason)`, so one
  probe failure was two different statements. Both views now print
  `StorageInfo::available_line()`, which returns `unknown (reason)` or the measured figure.
- **The insufficient-space error names the space it measured.** `Insufficient disk space.
  Available: 0 GB` now reads `Available: 900.0 MB`, from the same figure as the line above it.

### Added

- **`available_space_bytes` and `total_space_bytes` in `doctor --json`**, so a script that
  wants the exact figure does not parse `900.0 MB`.
- **`tests/doctor_storage_unit_test.rs`**, three tests: 900 MB of free space stays 900 MB in
  the rendered report, a legacy cache without the byte fields still renders its gigabytes, and
  the document carries the bytes. The fixture is a report built in memory, because proving a
  line about a full disk by finding a full disk is not a test that runs in CI.

## [0.74.0] - 2026-12-24

**Objective:** Have `doctor --verbose` list the same toolkits, with the same units, as the summary, so one machine is not described two ways.

### Fixed

- **The verbose report names every toolkit, in the unit it measured.** `doctor --verbose`
  printed the detection scan, not the toolkits on the machine: a tree cudamgr installed was
  absent from it, and the one size column was `(N GB)` from integer division, so a 664 MB
  toolkit read `0 GB`. The summary had been fixed for this in 0.66.0 and the verbose view was
  not, which left two descriptions of one machine. Both printers now read `toolkit_rows()`,
  so the rows are the same strings in both views.
- **The reclaimable sentence is built once.** The `Reclaimable:` line was assembled inside the
  summary and never printed by the verbose view, so `doctor --verbose` said nothing about the
  archives a `gc --include-archives` could take. It is now `reclaimable_note()` in
  `src/system/report.rs`, and both views print it.

### Added

- **`tests/doctor_verbose_parity_test.rs`**, three tests: both trees named with their
  megabytes in the verbose report, the summary rows equal to the verbose rows as text, and
  the same reclaimable sentence in both views.
- **`docs/kb/invariants.md`**: a machine is described by one function, and a printer that
  recomputes its own numbers is a bug waiting for the second printer.

## [0.73.0] - 2026-12-24

**Objective:** Stop the arch fixtures from executing a file another thread may still be holding open, so the suite stops failing once in twenty parallel runs.

### Fixed

- **The test fixtures are one compiled stub, not a script per test.** A script has to be
  written and then executed, and in a process with a dozen test threads another test can
  `fork` between those two steps: the child inherits this process's write handle on the file,
  and the `exec` then fails with `Text file busy (os error 26)`. Measured on 2026-12-24, that
  made one full `cargo test --lib` run in twenty red, on whichever arch test lost the race.
  Every fixture now points at one binary compiled once by `rustc`, with its behaviour in a
  `mode` file beside it, so nothing this process writes is ever the thing it executes. Twenty
  five consecutive runs are green.
- **The failure was diagnosed, not guessed at.** The first hypothesis, that the child exited
  127 or never started, led to a retry inside `supported_archs`; the retry was measured not to
  help, because both attempts land inside the same window. It was removed rather than shipped,
  and the failing assertion now prints the checks it did get, which is how the exec error
  surfaced.

### Added

- **`the_fake_nvcc_is_never_a_file_this_process_writes`**, which holds the shape: a symlink to
  the shared stub, never a script written for one test.
- **`docs/kb/testing.md`** records the measurement, the discarded retry, and the rule.

## [0.72.0] - 2026-12-24

**Objective:** Have `uninstall` say how much disk it freed, measured before the tree goes, so the number cannot be the registry's stale record.

### Changed

- **The sentence names the space.** It read `Uninstalled CUDA 12.6.3.` and said nothing about
  what that freed, which is the whole reason a person runs it on a full disk. It now reads
  `Uninstalled CUDA 12.6.3, freeing 6.8 GB.`
- **The number is measured, not remembered.** `freed_bytes` came from the registry's
  `size_bytes`, the value recorded at install time, which goes stale the moment a file is added
  or removed by hand. It is now one walk taken before the deletion, the only moment a command
  that reports what it freed can take it.
- **A registry entry whose tree is already gone says so**, instead of reporting zero bytes
  freed, which reads as a bug rather than as an empty directory.

### Added

- **`tests/uninstall_freed_test.rs`**, three tests over a registry that says 1 byte and a tree
  of 2 MiB: the document, the sentence, and the ghost case.

### Fixed

- **`uninstall_json_is_one_document_and_kind_to_scripts` asserted the old contract**, a
  `freed_bytes` of 1 copied from the registry. Its fixture now writes 4096 bytes and the test
  demands those, which is the assertion it was always trying to make.

## [0.71.0] - 2026-12-24

**Objective:** Have `doctor` count the partial downloads in its `Reclaimable:` line, so its number and `gc`'s cannot disagree.

### Changed

- **The `Reclaimable:` line names both kinds of reclaimable bytes.** Since 0.66.0 it counted
  the install archives and said nothing about the `.part` files beside them, which `gc` reports
  in the same run, so one machine had two totals and no way to tell which was the truth. It
  now reads `3.0 MB in install archives no reinstall needs and 512.0 KB in partial downloads
  (cudamgr gc --yes --include-archives --include-partials)`.
- **Only the flags that apply are named.** A machine with partials and no archives is offered
  `--include-partials` alone, because naming a flag for bytes that are not there is how a
  reader learns to ignore the line.

### Added

- **`partial_downloads_bytes` in `doctor --json`**, beside `reclaimable_archives_bytes`, filled
  from the same walk `gc` uses. They stay separate fields because the bytes are kept for
  different reasons: an archive is what a reinstall reads, a `.part` is where a resume
  continues.
- **`tests/doctor_reclaimable_total_test.rs`**, three tests: both kinds named, `doctor` and
  `gc` printing the same two numbers for one tree, and the flag-only case.

## [0.70.0] - 2026-12-24

**Objective:** Have `gc` name the toolkits it is not reclaiming and why, so a machine short of space gets a list instead of a total.

### Added

- **A `Registered toolkits (not touched)` section.** The command reported what it could
  reclaim and stopped there, so a machine whose space is in toolkits rather than debris read
  as "nothing here": true of `gc`'s remit and not true of the disk. Each registry entry is now
  named with the size of its tree and the command that does remove it, `cudamgr uninstall
  <version>`.
- **`registered` in `gc --json`**, each item `{ version, path, bytes, remedy }`, so a script
  gets the command and not only a number. The list is collected before anything is removed,
  so it describes the machine as it was found.

### Changed

- **The section is not a warning.** A registered tree is what the tool is for, and the
  remedy is a command rather than a flag; it prints after the totals, in the same shape as
  the rest of the report.

## [0.69.0] - 2026-12-24

**Objective:** Measure a tree with one walk that never follows a symlink, so a `lib64 -> .` layout cannot hang `doctor` and a `lib64 -> targets/...` cannot double the number.

### Fixed

- **The detection scan counted a tree through its symlinks.** Arch's `/opt/cuda` is
  `include -> targets/x86_64-linux/include`, `lib -> lib64`, `lib64 -> targets/x86_64-linux/lib`,
  so every byte under `targets/` was counted three times. Measured on the development host:
  17.5 GB reported against `du -sb`'s 6.39 GB for the same tree, and now 6.0 GB.
- **A self-referential `lib64` made the answer depend on the kernel.** `lib64 -> .` is a
  shape the toolkit's own layout uses. The walk recursed through it until the kernel's
  40-link limit, so a 2 MB fixture was reported as 78.2 MB and now reads 1.9 MB. The
  recursion is gone with the same change: a symlink entry is skipped, not entered.
- **`CudaInstallation::calculate_directory_size` is now `fsutil::tree_bytes`.** One walk for
  `doctor`, `list` and `gc`, so three commands cannot answer one question three ways, and a
  size that used to be able to fail a whole detection pass cannot any more.

### Added

- **`tests/size_walk_test.rs`**, three Unix tests that put the fixtures in front of the scan
  with `CUDA_PATH`: the self-link, the three links into one directory, and a plain tree.

## [0.68.0] - 2026-12-23

**Objective:** Show each installed toolkit's size in `list`, measured on disk, so the three commands that report a tree size agree.

### Changed

- **The row a person reads carries the size.** `list` printed no size at all unless
  `--verbose` was passed, so the command people run to see what they have answered the disk
  question only at second glance: `12.6.3  /home/you/.cudamgr/versions/12.6.3 (6.8 GB,
  selected)`.
- **`--verbose` stops truncating to whole gigabytes**, which printed `0 GB` for a minimal
  install and read as a broken tree rather than a small one. Measured on the development
  host: 11.8.0 (481.8 MB), 12.6.3 (6.8 GB), and `/opt/cuda` (16.3 GB, active in PATH).
- **The number is the tree on disk for the JSON document too**, so a script and a reader
  cannot be told different sizes. `size_bytes` was the registry's record from install time.

### Added

- **`tests/list_size_test.rs`**, three tests over a fixture whose recorded size is
  deliberately wrong: the plain listing, the verbose table, and the document.

## [0.67.0] - 2026-12-23

**Objective:** Let `doctor --json` carry each toolkit's disk use and the reclaimable archives, so a script does not parse the summary.

### Changed

- **The disk facts are report fields, not lines built at print time.** `doctor` fills
  `toolkits` and `reclaimable_archives_bytes` before anything is printed, and the summary
  renders those same fields, so `doctor` and `doctor --json` cannot give two answers about
  one tree.

### Added

- **`data.toolkits`** is `[{ version, path, bytes }]` for every toolkit on the machine, the
  same rows the summary prints, with `bytes` measured on disk.
- **`data.reclaimable_archives_bytes`** is what `gc --yes --include-archives` would free.
- **`tests/doctor_json_space_test.rs`**, three tests: both sizes in the document, the zero a
  markerless install leaves, and the summary and document naming one size.

### Fixed

- **A `SystemReport` read back from an older cache still parses.** Both fields carry a serde
  default, so a cache written before this release reads as an empty list and `0` rather than
  failing, which is what the on-disk cache exists to avoid.

## [0.66.0] - 2026-12-23

**Objective:** Have `doctor` say how much disk each installed toolkit takes, and how much of it is archives `gc` could reclaim.

### Changed

- **Every toolkit on the machine gets a row, with its size.** The block a reader looks at
  when the disk fills up listed only the trees the detection scan finds under `/usr/local`
  and its friends, so the toolkits cudamgr installed were missing from it. It is now the union
  of what detection found and what the registry holds, deduplicated by resolved path, printed
  as `12.6.3 at /home/you/.cudamgr/versions/12.6.3 (6.8 GB)`. Measured on the development
  host: 13.5 at `/opt/cuda` (16.3 GB), 11.8.0 (481.8 MB) and 12.6.3 (6.8 GB).
- **The number is the tree on disk, not the one recorded at install time.** A registry
  `size_bytes` is stale the moment a file is added or removed by hand, and a disk question
  with a stale answer is worse than no answer.
- **The heading is `CUDA toolkits on this machine:`,** because the block is no longer only
  about installations found in the usual places.

### Added

- **A `Reclaimable:` line** naming the install archives `gc --yes --include-archives` would
  free, with the command. It is absent when every archive set belongs to an install that never
  finished, which is the same rule `gc` uses.

### Fixed

- **`tree_bytes` lives in `src/fsutil.rs`**, one copy shared by `gc` and `doctor`, so the two
  commands cannot disagree about how large a tree is.

## [0.65.0] - 2026-12-23

**Objective:** Explain a missing CUDA header as an include path problem, instead of answering that the message is not recognised.

### Changed

- **A missing CUDA header is its own failure kind, `missing_header`.** `g++ -c app.cpp` on a
  machine whose `CUDA_HOME` is unset prints `cuda_runtime.h: No such file or directory`, and
  `explain` used to answer it with "this does not match a failure this version knows" while
  answering the two link-stage cousins correctly. The cause names the include path and says
  this is neither a damaged installation nor a missing runtime; the fix names the directory
  and the compiler that adds it for you.
- **MSVC's `fatal error C1083: Cannot open include file` is the same kind**, with the project
  setting as the fix rather than a flag, because that is where the directory goes.

### Added

- **`tests/explain_headers_test.rs`**, six tests: the gcc line, the MSVC line, a cuBLAS
  header, a header that exists and fails on its own line, a missing library that must stay a
  linker answer, and a whole log where the failure is named by line.

### Fixed

- **A header that exists is never reported as missing.** The classifier requires one of the
  three phrases the compilers print, so an error on line 120 of a header that was found is
  not turned into search-path advice.

### Verified

Measured on the development host with CUDA 13.5.1: `g++ -c app.cpp` produces the message
above, `cudamgr explain --file` answers it as `missing_header`, and the fix it prints works,
with `g++ -I/opt/cuda/include -c app.cpp` and `nvcc -c app.cpp` both writing the same
`app.o`.

## [0.64.0] - 2026-12-23

**Objective:** Let `gc` see the archives a finished install leaves beside the tree, and take them only when asked.

### Changed

- **`gc` reports install archives.** `download` writes every artifact into
  `downloads/<version>/` and `install` reads them from there, so after a successful install
  those bytes are redundant while the tree keeps the unpacked toolkit. They were the largest
  reclaimable thing on a developer's disk and `gc` could not see them: it walked `downloads/`
  for `.part` files and said "nothing to reclaim" with three gigabytes of finished archives
  beside them.
- **Only a completed install makes them redundant.** The decision reads the tree's own
  `.cudamgr-toolkit.json`, written last by a run that got that far. A registered tree with no
  marker, a tree that is gone, and a version with no registry entry all keep their archives,
  and the line says which of the three it was.
- **`--include-archives` deletes them**, and needs `--yes`, for the same reason
  `--include-partials` does: those bytes are what makes a reinstall work with no network.

### Added

- **`src/install/archives.rs`**, with `install_archives` and `remove_archives`: the walk,
  the marker decision, a resolved-path guard on every unlink, and the empty-directory prune.
- **`archives`, `archives_kept` and `archives_reclaimed_bytes` in `gc --json`.** A kept entry
  is `{ version, bytes, reason }`, so a script can show why the space is still there.
- **`--include-archives` in the report footer**, so a run that removes the trees says which
  flag would have taken the rest.

### Fixed

- **A `.part` beside the archives survives `--include-archives`.** The two are handled by
  different paths and the flag for one never takes the other.

## [0.63.0] - 2026-12-23

**Objective:** Say why a version has no build for this platform, instead of answering a Grace or Jetson user with "No redist manifest found".

### Changed

- **A published version with no build for this machine now says so.** Asking for a version
  NVIDIA built for `linux-sbsa` (Grace) or does not build at all for the host used to end in
  `No redist manifest found for CUDA 12.6 (tried 12.6.9, 12.6.8, ...)`, which reads as "that
  version does not exist" about a version that was fetched and parsed. The sentence now names
  the key this build looked for, the platform this build targets, and every platform key the
  manifest carries, because one of those two is always the reason.
- **The gap outranks the version-not-found sentence.** Resolution walks patch candidates, so a
  manifest that resolved but had no entry for the host used to be flattened into the same
  "tried ten version numbers" text. The platform gap is now kept and returned: a reader can act
  on "NVIDIA did not build this for your platform" and cannot act on a list of patches.

### Added

- **`platform_keys_in` and `platform_gap_message` in `src/install/redist.rs`**, so the manifest's
  own list is what the sentence quotes rather than a table in this project.
- **`get_redist_download_paths_with_keys`**, which returns the artifacts and the keys the
  manifest had, with the old function wrapping it so no caller changed.

### Fixed

- **The cached-manifest fallback was never reached with a gap.** Measured through `install`
  against an unreachable mirror: a cached `redistrib_12.6.3.json` carrying only `linux-sbsa`
  now prints the platform sentence with `linux-x86_64` named as the key it looked for, and the
  same file with a `linux-x86_64` entry still resolves to an install plan.
- **`tests/offline_test.rs` asserted the old wording.** Its cached manifest carries
  `windows-x86_64` only, so the test now proves the platform sentence through the released
  binary: the key it looked for is named, and `windows-x86_64` is named as the one it lists.

## [0.62.0] - 2026-12-23

**Objective:** Stop `gc` from deleting a partial download that a resume would have used, and say how much it would have saved.

### Changed

- **`gc --yes` keeps partial downloads.** Since 0.3.0 a transfer streams into `<file>.part`
  and only renames on a digest match, which makes a `.part` the place the next `download`
  continues from. `gc --yes` deleted them anyway, so the command whose job is tidying up threw
  away the gigabytes that resume was holding, often right after the failure that made someone
  reach for `gc`. The trees are still reclaimed; the partials stay, and the run says why.
- **`--include-partials` deletes them**, and needs `--yes`, because it is the destructive half
  of a command that already refuses to destroy without a flag.

### Added

- **`partials_kept` in `gc --json`**, so a script can tell a run that left a resumable file
  from one that deleted it, and `reclaimed_bytes` counts only what actually went.
- **The report says what a partial is for**: `(partial download, 2.9 MB, kept: a later
  download resumes from it)`, and the footer names both steps rather than only `--yes`.

### Fixed

- **Two `gc` tests asserted the old behaviour.** They now assert the contract: a tree goes,
  a `.part` stays, and the second run with `--include-partials` takes it.

## [0.61.0] - 2026-12-23

**Objective:** Warn at the moment of selection, when the version a person has just picked cannot run on this machine's driver.

### Added

- **`use` says what the driver thinks about the version just selected.** `install` warns before
  the download and `list` marks the row, but the person who has just switched is the one who
  can change their mind in one line, and the failure would otherwise arrive at run time from a
  program that built fine and names no version. The sentence is built with the same numbers
  `doctor` prints: `CUDA 12.6.3 is now selected, but driver 550.54.14 can only run CUDA up to
  12.4 ... CUDA 12.6.3 needs driver 560.xx or newer`.
- **`use --json` carries `runnable` and `driver_warning`**, three-valued like everywhere else:
  `null` means no driver could be read, which is every container, and the sentence is absent
  rather than empty when there is nothing to warn about.

### Changed

- **One builder for the sentence, with the moment as an argument.** `install` and `use` answer
  the same question, and the second copy of these sentences is how `explain` and `verify`
  drifted apart once before. `DriverMoment` decides only the opening and the closing clause,
  and a test holds both readings.

### Fixed

- **The plan said two things that had already shipped.** Planned rows for a resumable download
  and for the driver ceiling in the bug report described 0.3.0 and 0.37.0. Both rows are gone,
  `ROADMAP.md` now says how a row is checked before it is written, and
  `a_planned_row_cites_a_proof_that_does_not_exist_yet` fails a row whose cited test already
  exists. That guard is stated as half a check: it would not have caught the resume row, which
  is why the rest is a written procedure rather than a test.

## [0.60.0] - 2026-12-23

**Objective:** Have `doctor` say which toolkit on this machine the driver cannot run, so an `apt` user gets that answer without `verify --all --include-system`.

### Added

- **`doctor` answers the driver question in the block where a distro toolkit appears.**
  "Existing CUDA Installations" named a version and a path, and nothing about whether this
  driver could run it. That block is the only place a tree `apt` or the `.run` file installed
  shows up: it is not in the registry, so the selected-toolkit line above says nothing about
  it, and its failure arrives later as a runtime error from a program that built fine. A row
  the driver cannot run now ends `[this driver runs CUDA up to 12.4]`, the same sentence
  `list` uses.

### Changed

- **The note is earned, and its absence is a claim too.** A driver newer than the table, or no
  readable driver at all, prints nothing: a container without the driver mounted is not
  evidence that a toolkit will fail. Tests cover both, and the document keeps its shape.

## [0.59.0] - 2026-12-23

**Objective:** Answer a whole build log instead of one message: name each failure it recognises, with the line it came from, and quote the rest.

### Added

- **`cudamgr explain --scan`.** A support thread arrives as a log: three hundred lines, one of
  them the failure, and the first thing a reader does is scroll. Classifying the whole file as
  one message answered with whichever pattern matched first, so a log with an architecture
  refusal on line 3 and an undefined reference on line 8 got one answer and no line numbers.
  The scan names every line it recognises with its number and its kind, explains each kind
  once, and says how many lines it read.
- **The count is the answer's second half.** `lines` and `recognised` are both in the document,
  so "this log has nothing I know" cannot be read as "nothing was read", and the exit code
  stays 0 because reading a log is not judging a build.

### Changed

- **`explain` without `--scan` answers exactly what it did before.** The default is what every
  script and every documented one-liner uses, and a test holds it: the scan report must not
  appear, and the single-message classification must.

## [0.58.0] - 2026-12-23

**Objective:** Hold the README's command table to the subcommands the binary has.

### Added

- **`tests/readme_test.rs` holds the table to `--help`.** A subcommand added to clap and not
  to the table is invisible to everyone who has not run `--help`, and a row for a command that
  was renamed is a broken promise that costs a reader a support thread. The test reads the
  binary's own help output, not a list in the test, so it cannot agree with the prose about
  something that no longer exists. Both directions were proved by editing the table: a removed
  `gc` row failed with "has no row for", and an invented `frobnicate` row failed with "the
  binary does not have".

### Changed

- **The parser stops at the end of the Commands block.** The first run read the `Examples:`
  section, which starts every line with `cudamgr`, and reported a subcommand called `cudamgr`.
  The fixture keeps that shape in view: it has a table with a missing command, a command that
  is gone, and a `--json` row that is a flag rather than a command.

## [0.57.0] - 2026-12-23

**Objective:** Mark in `list` which installed toolkits the driver on this machine can actually run, so the answer does not need a second command.

### Added

- **`list` names the driver ceiling on the row that matters.** A toolkit this machine's
  driver cannot run still installs, still compiles, and fails later as `CUDA driver version
  is insufficient for CUDA runtime version` from a program that built fine. The screen a
  person reads right after an install said the version and the path and nothing about
  whether the two would run together. A row the driver cannot run now ends
  `[this driver runs CUDA up to 12.4]`, and a row it can carries nothing.
- **`installed[].runnable`** in `list --json`, three-valued like the one `available[]` has
  carried since 0.20.0: `false` is a verdict against this machine, `true` is the same table
  saying the opposite, and `null` is nobody could judge, which is every container. A test
  holds the `null` case, because reading it as `true` is how a gate asserts something it
  never checked.
- **The driver is asked once per run**, so the prose and the document cannot answer
  differently.

## [0.56.0] - 2026-12-23

**Objective:** Explain `cannot find -lcudart` as a search path problem, instead of leaving it unclassified next to the missing-runtime answer.

### Added

- **`linker_input` is its own kind.** `/usr/bin/ld: cannot find -lcudart: No such file or
  directory` and MSVC's `LNK1181: cannot open input file 'cudart.lib'` are now answered with
  the reason and the fix: `-lcudart` names a library, not a directory, so the toolkit's own
  `lib64` has to be on the search path, and the fix is a `-L`, not another `-l`. The kind
  exists beside `linker` because the two failures differ where it matters: there the runtime
  was never on the link line, here it was asked for and not found.
- **Measured against the real message.** `gcc app.o -L/nonexistent -lcudart` on 13.5.1
  prints those two lines, and the test quotes them from that run rather than from memory.

### Changed

- **The "no known cause" unit test was using a message that now has one.** Its example was
  `error: cannot find -lcudart`, so classifying that shape would have left the test asserting
  the opposite of the code. It now uses a genuinely unclassified compiler error, which is
  what that test is for.

## [0.55.0] - 2026-12-23

**Objective:** Explain the runtime mismatch a program hits after a driver change, instead of leaving `CUDA driver version is insufficient for CUDA runtime version` unexplained.

### Added

- **`explain` answers the driver mismatch, with this machine's numbers.** The message names
  a limit and no version, so the answer quotes the driver that is installed and the newest
  CUDA line it can run, read from `nvidia-smi` and the same table `doctor` uses:
  `This machine runs driver 620.85.02, which can run CUDA up to 13.5`. It is the one runtime
  failure a person meets after a successful build, and until now it was answered with "does
  not match a failure this version knows".
- **Nothing is read is said, not guessed.** A container with no `nvidia-smi` has no ceiling,
  so the sentence names the command that prints one instead of inventing a number, and a test
  holds it: no "can run CUDA up to" appears when nothing read the driver.
- **`driver` is its own kind**, because it is not a compile failure: the build succeeded,
  often on another machine, and the program failed at run time. `verify` never produces it
  and the schema page says so.

### Changed

- **`FailureKind` is the name of the vocabulary.** It was `CompileFailure`, which would have
  been a lie for `driver`: `explain` answers run-time failures too, and `verify` consumes the
  same classification for its compile check. Tags are unchanged, so no document moved.

## [0.54.0] - 2026-12-23

**Objective:** Hold the landing page's version labels to the crate, so the site cannot describe an older build than the one that ships.

### Added

- **`tests/site_version_test.rs`.** The page said 0.46 while the crate said 0.50, and it
  drifted in the direction nobody notices: the labels are edited by hand at release time, and
  a release that forgets them leaves the site describing a build from two weeks ago. The test
  reads the two labels the page carries, the hero's and the limits heading's, and fails when
  either names a series other than `CARGO_PKG_VERSION`'s. It was proved by bumping the crate
  to this version before touching the page: it failed with
  `site/index.html says 0.53 while the crate is 0.54.0`.
- **The parser has its own test.** A rewritten page that drops both labels fails loudly
  instead of passing by having nothing to check, and a fixture page from 0.46 is read
  correctly, so the check is known to be able to see a stale page.

## [0.53.0] - 2026-12-23

**Objective:** Give the sentences the binary prints one house style, with no em dash, so the output reads the same on a terminal, in a bug report and on the site.

### Changed

- **Four sentences lose their em dash.** `doctor`'s driver line and its `Admin:` line, and
  the `list` warning about an uninstalled `nvcc`, carried a character that is not on every
  keyboard, reads as a hyphen in some monospace fonts and is not rendered the same way by
  every tool the same sentence travels through. They now use a comma and a semicolon:
  `Driver: ✅ NVIDIA 620.85.02, supports CUDA up to 13.5`.

### Added

- **`tests/output_style_test.rs` holds the rule.** It runs the text commands, and the
  refusals, against a sandbox with an empty `PATH`, and fails on either dash in `stdout` or
  `stderr`. A path a user named is data and is printed as it is, which the test checks
  separately. `docs/kb/process.md` states the rule next to the one this repository already
  had, because a style rule nobody checks is a preference.

## [0.52.0] - 2026-12-23

**Objective:** Explain the linker error a hand-written compile line produces, instead of leaving `undefined reference to cudaMalloc` unexplained.

### Added

- **`explain` answers the link step.** `undefined reference to 'cudaMalloc'` from GNU ld
  and `LNK2019: unresolved external symbol cudaMalloc` from MSVC's linker are now their own
  kind, `linker`, with a cause that names `libcudart` and a fix that names the command. The
  answer used to be "does not match a failure this version knows", which is true and
  useless, and this is the wall a person hits after the compile succeeds: the headers were
  found, the source built, and the link step was never given the runtime. Building a `.cu`
  file with `gcc`, or a Makefile that copied the compile flags out of a build log and
  stopped before the link ones, both end here.
- **The fix is a measured line, not advice.** `gcc app.o -o app -L"$CUDA_HOME/lib64"
  -lcudart -lstdc++ -lm` linked and ran a real `nvcc -c` object on 13.5.1 in this
  repository's own check, and the static variant with `-lcudart_static -lpthread -ldl -lrt`
  did the same. `-lstdc++ -lm` is in the sentence because nvcc compiles as C++ and the gcc
  link fails on `__gxx_personality_v0` without them.
- **`docs/first-run.md` has the row**, so the table someone reads in their first ten minutes
  names `cudamgr explain` for the same message.

## [0.51.0] - 2026-12-23

**Objective:** Health-check the toolkit the registry does not own, which is what an `apt` or NVIDIA-runfile user has.

### Added

- **`cudamgr verify --all --include-system`**: the same checks against every toolkit the
  machine has, including the ones `cudamgr install` did not write. Until 0.45.0 those were
  left out of the answer; since then they were named as skipped with the reason, which is
  honest but is not a health check, and a distro package under `/opt/cuda` or a `.run` tree
  is the only toolkit most Linux NVIDIA users have. The flag is opt-in, so `verify --all`
  keeps meaning "the trees in the registry", and it needs `--all`, because a single-version
  run only ever answers for a registry entry.
- **`managed`** in every `verify` document, so a script can tell a tree it may repair from
  one it must not touch instead of inferring ownership from a path. Always true for
  `verify <version>`; false for the extra rows `--include-system` adds.
- **An empty registry is not a refusal when there is something to check.** `verify --all
  --include-system` on a machine with no cudamgr installs but a distro toolkit checks that
  toolkit and exits on its verdict, instead of answering "nothing is installed".

### Changed

- **The `verify --all` prose says whose tree each row is, and where.** A system row carries
  `(not installed by cudamgr: /opt/cuda)`, path included, because two 13.5 trees on one
  machine differ only in where they came from and a flag alone would not tell them apart.
  The heading counts them separately, since "Verifying 3 installed toolkits" would be a lie
  about a list where two of them are not.

## [0.50.0] - 2026-12-23

**Objective:** Answer "which toolkit will this shell get" for a directory passed as an argument, without a `cd`.

### Added

- **`cudamgr current --dir <path>`**: the same answer `current` gives for the
  working directory, for a tree the caller names. It walks the same `.cuda-version`
  files, in the same order, through the same resolver the `cd` hook uses, so a
  report about another checkout cannot name a version the hook would not activate
  there. Answering for a second tree used to mean `cd` into it, which moves the
  shell that asked, and the pin it was obeying. A path that is not a directory is
  refused before the registry is read, so a typo is a typo and not "nothing is
  selected".

## [0.49.0] - 2026-12-23

**Objective:** Let `cudamgr env --json` be read by a script, so a CI job stops parsing a shell fragment.

### Added

- **`cudamgr env --json`**: `{ version, cuda_home, path_prepend, ld_library_path, active }`
  in one document, so a job that needs the toolkit root, or the directory to prepend, stops
  matching `export` lines out of a shell fragment. `ld_library_path` is null on Windows,
  which has no such variable.
- **The fragment is still the answer for a shell.** `env` emits JSON only when `--json` was
  typed: `CUDAMGR_JSON=1` does not change it, because the hook evaluates this command's
  stdout on every `cd` and a profile that opted into JSON for its other commands would
  otherwise break `PATH` at the next directory change. The ignored variable is named on
  stderr instead of being silently dropped.

### Changed

- **`--json` and `CUDAMGR_JSON` are now distinguishable.** `cli::json` records the flag
  separately from the resolved mode, which is what lets one command treat them differently.

## [0.48.0] - 2026-12-23

**Objective:** Make `doctor` say what a wrong `CUDA_HOME` costs, instead of leaving the variable to be discovered by a failing build.

### Added

- **`doctor` names a `CUDA_HOME` that cannot be a toolkit.** CMake, PyTorch's build and
  most `Makefile`s read that variable before `PATH`, so a value that points at a tree with no
  `bin/nvcc` fails a build in another repository and nothing in the failure mentions the
  variable. The warning says which value is wrong, why it cannot work, what it costs, and
  which tree to point at: the selected toolkit's root, or `cudamgr use` followed by
  `cudamgr env` when nothing is selected. A value that is a valid root says nothing.
- **The finding is in `warnings`, so a script sees it too**, not only the prose summary.

### Fixed

- **The shared host-compiler sentence starts with a capital when it stands alone.**
  `explain` printed "the host compiler is newer than this toolkit accepts", which reads like
  a continuation of a line that is not there; `verify` still gets the compiler's own name in
  the same place.

## [0.47.0] - 2026-12-23

**Objective:** Let `explain` and `verify` name the same failure the same way when the message is about a toolkit's own files, not a compiler.

### Changed

- **One builder for a refused host compiler.** `verify --compile` and `explain` each held a
  copy of the sentences for an MSVC or a GCC that nvcc refused, one written for a real
  compile and one for a pasted error, and the copies drifted: the same MSVC refusal got the
  Linux advice from one command and the toolset command from the other. `verify` now uses
  the sentence `explain` prints, and the only thing it keeps for itself is the quote of the
  raw line for a failure nothing classifies.
- **The host compiler's own name reaches the sentence either way.** `explain` has no `cl.exe`
  banner to read, so it says "the host compiler" where `verify` says
  "Microsoft (R) C/C++ Optimizing Compiler Version 19.52.37032 for x64", and both name the
  window and the command that selects a toolset inside it.

### Fixed

- **The MSVC and GCC refusals are classified once, not twice.** `classify_compile_failure`
  gained the MSVC sentence in 0.43.0 while `verify` kept matching the string separately;
  the duplicate match is gone, so a message cannot be one kind of failure for one command
  and another kind for the other.

## [0.46.0] - 2026-12-22

**Objective:** Hold `docs/kb/json-schema.md` to the documents the binary actually prints.

### Added

- **A test that reads the contract from the page and checks it against the binary.**
  `tests/json_schema_test.rs` parses every documented command section, takes the first shape
  block in it, and looks up each field in a document captured by running that command in a
  sandbox. Field names come from the page, never from a list in the test, because a list is
  the second copy that drifts. Seven commands are covered (`list`, `current`, `gc`, `bugreport`,
  `verify`, `verify --all`, `explain`), with two floors so the test cannot pass by checking
  nothing.
- **The page grew what today's releases added**, so the guard has something true to hold:
  `managed` in `toolkit_arch`, `window` in `explain`, `skipped` in `verify --all`, and the
  `toolkit_arch` block itself, which had never been documented.

### Changed

- **A wrapped shape is read whole.** `gc`'s shape is written across two lines and the item
  shape `{ version, path, bytes }` sits on the second, which a line-based reader took for
  the document's own shape and then reported `version` missing. That is the shape parser
  being wrong, not the document, and the test says so with its own case.

### Fixed

- **`docs/kb/json-schema.md` described `explain` and `verify --all` as they were before
  today.** A fabricated field was added to the page and the new test failed on it, which is
  the proof the guard is not decorative.

## [0.45.0] - 2026-12-22

**Objective:** Say why `verify --all` skips a detected system toolkit, instead of leaving it out as if it passed.

### Added

- **`skipped` in `verify --all`**, prose and JSON: every toolkit on the machine that cudamgr
  did not install, with the reason and the command that answers for it. The run covers the
  registry, and a distro package under `/opt/cuda` has no registry entry, so it was left out
  of the answer, which reads as "checked and fine" about a toolkit nobody looked at.
- **The empty-registry error names what it found.** "No CUDA versions are installed" was
  printed on a machine with a working toolkit under `/opt/cuda`, which is a wrong sentence
  and an invitation to reinstall something that is already there.

## [0.44.0] - 2026-12-22

**Objective:** Answer the card question for a toolkit the registry does not own, which is what most `apt` and NVIDIA-runfile users have.

### Added

- **`doctor` answers the card question for a toolkit cudamgr did not install.** A distro
  package under `/opt/cuda`, or the tree an NVIDIA runfile wrote, is a real toolkit with a
  real `nvcc --list-gpu-arch`, so "can it build for this card" is exactly as answerable as
  for a tree cudamgr downloaded. The line used to disappear on those machines, because the
  answer had only ever been read from the registry.
- **`managed` in `toolkit_arch`**: false when the toolkit was found on the machine, so a
  script can tell what cudamgr looks after from what it merely reports, and `doctor` stops
  offering `cudamgr use` for a toolkit that command cannot select.

### Changed

- **The toolkit a shell would find comes first.** When nothing cudamgr installed can be
  asked, `doctor` asks `nvcc` on `PATH`, then every detected tree newest first. Its path is
  resolved directly instead of through the report's `which`, which is absent on
  `PATH=/opt/cuda/bin`, a normal container image.

## [0.43.0] - 2026-12-22

**Objective:** Give `explain` the MSVC answer with the toolset window in it, instead of "select an older compiler".

### Added

- **`explain` reads the MSVC window out of nvcc's own sentence.** The most common Windows
  compile failure is a Visual Studio newer than the toolkit accepts, and nvcc states the
  range it does accept inside the error: "Only the versions between 2017 and 2022 (build
  versions 19.20 and 19.44) are supported". That window is now a field in the document and a
  line in the prose, parsed by the same function `verify --compile` uses, so the two cannot
  quote different numbers from one message.
- **`window` in `explain --json`**, absent rather than null when nvcc did not state one, so a
  script can tell "nvcc did not say" from an answer.

### Changed

- **The fix for a host compiler nvcc refused now depends on which compiler it is.** An MSVC
  that is too new is fixed by selecting a toolset that is already installed beside it
  (`vcvars64.bat -vcvars_ver=<version>`), and a GCC that is too new is fixed with `-ccbin`
  and an older gcc. One sentence for both, written for Linux, used to be printed on Windows.
- **`verify`'s remedy for that failure is platform neutral for the same reason**: it said
  "an older g++ or a newer CUDA" on a machine where g++ had nothing to do with it.

### Fixed

- **`explain` now classifies nvcc's MSVC refusal at all.** The classifier knew the GNU
  sentence and the "unsupported host compiler version" line but not "unsupported Microsoft
  Visual Studio version", so pasting the Windows failure got "this does not match a failure
  this version knows" while `verify --compile` recognised the very same text.

## [0.42.0] - 2026-12-22

**Objective:** Prove the card-versus-toolkit answer on Windows, where the compiler is `nvcc.exe`, instead of trusting that the code paths which name it are right.

### Added

- **A test that compiles its fakes.** `tests/doctor_stub_test.rs` builds two twenty-line
  Rust programs with `rustc` - one answering `--version` and `--list-gpu-arch`, one
  answering `--query-gpu` - and runs the real binary with `PATH` pointing at that directory.
  The same test body runs on `ubuntu-latest` and on `windows-latest`, so the `.exe` naming
  that the shell-script fixtures could never exercise is now covered by the platform that
  needs it.
- **The whole answer is asserted, not one field**: the card from the driver, the toolkit
  from the registry, the newest architecture that toolkit knows, `card_supported`, and
  `selected` on a machine with nothing selected, plus the prose sentence matching the
  document.

### Changed

- **Faking an executable is now a documented technique** in `docs/kb/testing.md`, because
  the next Windows-shaped gap should not need the same discovery twice: a `.bat` renamed to
  `.exe` is not a program, and compiling a stub is portable by construction.

### Fixed

- **A registry that cannot be read is named in the run that moves it.** The notice only
  went to `tracing::warn!`, which nobody sees without `RUST_LOG`, so `cudamgr list`
  answered "no versions installed" about a machine whose `registry.json` had just been
  quarantined, and a reader had every reason to reinstall gigabytes that were still on
  disk. The warning now goes to stderr, which keeps `--json` to one document on stdout,
  names the file, says where it was moved, and points at `cudamgr adopt`.
- **`list` stops recommending a reinstall for a tree that is still on disk.** The orphan
  hint said `cudamgr install 12.6.3 --force`, two gigabytes of download to reclaim a
  directory that is sitting there, and it said it long after `adopt` shipped for exactly
  that case. It now offers `cudamgr adopt`, whose own refusal names the reinstall when the
  tree is genuinely broken, and `cudamgr gc` for the ones you do not want.
- **The sandbox registry in `tests/doctor_stub_test.rs` is built with `serde_json`.** It
  was a format string, and a Windows install path dropped into it unescaped is not JSON:
  `C:\Users\...` reads as the escape `\U`, the loader did the right thing and quarantined
  it, and the test then measured an empty registry. The red Windows job on 22 December
  2026 was the test lying about the product, not the product failing.

## [0.41.0] - 2026-12-22

**Objective:** Answer the card-versus-toolkit question on a machine where toolkits are installed and nothing is selected.

### Added

- **`doctor` answers with nothing selected.** Straight after an install, or on a machine
  someone set up and left, the selection is empty and the toolkit line used to disappear
  with it, even though the card was there and a working toolkit was on disk. The newest
  installed toolkit that can build for the card is now the subject, and the sentence says
  what to type: `13.5.1 ✅ can build for this sm_120 card (newest it knows: compute_121);
  nothing is selected, so cudamgr use 13.5.1 makes it the one a shell finds`.
- **`selected` in `toolkit_arch`**, so a script can tell "this is what you are using" from
  "this is what you have".
- **When nothing installed can build for the card, the newest toolkit is named with its
  reason.** A blank line would leave the reader without the finding, which is the opposite
  of what the command is for.

### Changed

- **The selection and installation paths share one comparator.** `newest_supported` walks
  installed versions newest first and stops at the first that lists the card, so a machine
  with eight toolkits spends one process on this rather than eight, and the selected and
  unselected answers cannot rank versions differently.

## [0.40.0] - 2026-12-22

**Objective:** Run the health check against NVIDIA's own toolkit on every upstream run, so `verify --all` is measured and not only trusted.

### Added

- **`verify --all` in the weekly upstream workflow, on Linux and on Windows.** The command
  walks the registry, opens every tree and reads each `nvcc --list-gpu-arch`, which is a
  different path from the single-version run the job already covered, and until now it had
  only ever met fixtures. Both jobs assert the summary against the version they just
  installed and print it in the step summary.
- **The Windows job runs it too**, so the health check is exercised where the toolkit's
  compiler is `nvcc.exe` and the registry lives under the profile.

### Changed

- **The workflow step says what it is for.** `verify --all` is the command a person runs
  after a driver update; the job that installs a real toolkit is the only place it can be
  measured against NVIDIA's own `nvcc` instead of a fake.

## [0.39.0] - 2026-12-22

**Objective:** Turn a pasted `nvcc` error into a cause and a fix, so a support thread does not start with a trip through the knowledge base.

### Added

- **`cudamgr explain "<error>"`.** The classification that `verify` uses to choose a
  remedy, exposed on its own: one cause and one fix, in the same four kinds (`architecture`,
  `host_compiler`, `no_host_compiler`, `other`), so a pasted error and a real verification
  cannot be told different stories. It reads the argument, `--file`, or stdin, which are the
  three shapes an error arrives in.
- **A message it does not know is quoted, not diagnosed, and the exit code stays 0.** A
  script can run it on every line of a build log; an empty message is the only refusal,
  because a confident answer about nothing is worse than no answer.
- **`{ kind, matched, cause, fix }` in `--json`**, with the same `kind` names as `verify`
  so one case statement handles both.

### Changed

- **The remedy sentences moved next to the classification.** `verify` still names the
  version it is talking about ("reinstalling 12.6.3 will not help"), and `explain` uses the
  general form of the same sentence; both are built from `explain_compile_error`, which is
  what keeps a fifth kind from ending up in one place and not the other.

## [0.38.0] - 2026-12-22

**Objective:** Answer a Windows first run with the prompt that has a compiler, instead of calling a healthy toolkit damaged.

### Fixed

- **`Cannot find compiler 'cl.exe' in PATH` was classified as "no idea".** On Windows `cl.exe`
  is only on `PATH` inside a Developer Command Prompt, so a plain PowerShell produced the
  most common first failure there, and `verify --compile` answered it with "the compile
  failed for a reason this command does not classify", which reads like a damaged tree and
  sends people to reinstall one whose files are all present. There is now a fourth kind,
  `no_host_compiler`, and its remedy says nvcc found no compiler to run, names the prompt
  on Windows and `gcc or g++` elsewhere, and rules the download out: `Reinstalling 12.6.3
  will not help.`
- **The Linux shape is covered by the same branch.** `Failed to find compilation tools,
  please make sure 'gcc' is in PATH` is the message a minimal image produces, and it means
  the same thing.

### Changed

- **A classifier with four answers instead of three.** The three sentences that existed were
  each wrong for one failure, and this was the fourth: architecture, a compiler that was
  found and refused, a compiler that was never found, and everything else. `--json` carries
  the new name, `no_host_compiler`, so a job can gate on it without reading prose.
- **The roadmap row was re-scoped before the work, not after.** It said "make the
  card-versus-toolkit checks work where the compiler is `nvcc.exe`", and reading the code
  showed those checks already build `bin/nvcc.exe` and read `nvcc.exe --list-gpu-arch`; what
  no test proved was the classification above. The `#[cfg(windows)]` proof moved to its own
  row, and this release fixed the failure the Windows job could not have caught anyway.

## [0.37.0] - 2026-12-22

**Objective:** Put the five facts a maintainer reads first at the top of a bug report, so triage does not start with a scroll.

### Added

- **An "At a glance" block in `cudamgr bugreport`.** The report already carried every fact
  inside three embedded JSON documents, so the two questions a maintainer asks first, "does
  the toolkit fit the card" and "is a shell finding a different `nvcc`", were answered 200
  lines down. The block is five lines and it is derived from the `doctor` document the
  report already contains: `11.8.0 cannot build for this sm_120 card; the newest it knows
  is compute_90, and 13.5.1 is installed and can`, and `a shell resolves
  /opt/cuda/bin/nvcc (13.5), not the selected 13.5.1`.
- **A missing value costs a line, never a word.** No card detected means no GPU line, and
  no `nvcc` on `PATH` says so instead of printing `unknown (unknown)`. A summary that
  guesses is worse than no summary.
- **Tests at both levels.** The derivation is unit tested against `doctor` documents with
  values missing, a card that fits, a card that does not, and the two `nvcc` shapes; the
  wiring is tested end to end against a report from a fake Blackwell machine, including
  that the block comes before the first JSON section and is redacted with the rest.

### Changed

- **The roadmap row was re-scoped after measuring, not reworded.** It promised to "carry the
  card-versus-toolkit facts into `bugreport`", and the facts were already there the day the
  row was written, because the report embeds `doctor --json` and that document had grown
  them in 0.33.0. What was missing was the reading order, so that is what this release did.
  The row's evidence column now names the test that holds it.

## [0.36.0] - 2026-12-22

**Objective:** Turn the `doctor` warning about a card the selected toolkit cannot build for into the command that fixes it.

### Added

- **`doctor` names an installed toolkit that can build for the card.** The warning said
  what was wrong and left the reader to work out what to do; the fix is often already on
  disk. When the selected toolkit cannot build for the card, `doctor` reads the
  architecture list of the other installed toolkits, newest first, and names the first one
  that can: `11.8.0 ⚠️ cannot build for this sm_120 card; the newest architecture it knows
  is compute_90. 13.5.1 is installed and can: run `cudamgr use 13.5.1`.`
- **`suggestion` in `doctor --json`**, so a script can act on the same advice the sentence
  gives. Absent when the selection works or when nothing installed can do better.
- **One extra process, and only when it can help.** The other toolkits are inspected only
  when the selected one failed and a card was read, so a healthy machine pays nothing for
  this.

### Changed

- **The advice follows the evidence.** With a workable toolkit on disk the line ends in
  one command; with nothing suitable installed it keeps the old sentence about a newer
  CUDA and the host compiler, because that is what the reader has to do.

## [0.35.0] - 2026-12-22

**Objective:** Answer "is every toolkit on this machine still good" with one command and one exit code.

### Added

- **`verify --all`.** After a driver update, or on a workstation someone inherited, the
  question is not about one version, and answering it meant running `verify` three times
  and reading three screens while the exit code told the story of whichever run came
  last. One line per toolkit, newest first, and the first required failure named when
  there is one: `11.8.0 FAIL arch this nvcc lists 16 architectures and sm_120 is not one
  of them; the newest it knows is compute_90`.
- **A `--json` document with the summary first.** `{ ok, count, failed, toolkits }`, where
  each entry in `toolkits` is exactly the shape `verify <version> --json` already emits,
  so a script reads one schema for both commands.
- **An empty registry is refused.** "Nothing to check" and "everything is fine" are
  different answers, and a command that returns success with no toolkits teaches a script
  to trust a check that never ran.

### Changed

- **The `--json` shape is built once, not twice.** The per-version document moved out of
  the handler and into `report_json`, so the single and `--all` paths cannot drift into
  two schemas for the same facts.

## [0.34.0] - 2026-12-22

**Objective:** Publish the plan as a file the code holds to the crate version, so a reader can tell what shipped from what is next.

### Added

- **`ROADMAP.md`.** The last ten releases with the objective each one had and the test
  that proves it, then the next four with an objective and the condition that would
  finish it. It is linked from the README's "start here" table, so a reader looking for
  direction finds it in one hop.
- **`tests/roadmap_test.rs` holds it to the crate version.** The shipped table must name
  the current release, the planned table may not name a release at or below it, and
  every row must say what would prove it. Both failure modes were provoked by hand
  before the guard was committed: deleting the newest shipped row and planting a planned
  row for an old version, each failing with the sentence a maintainer needs.

### Changed

- **The plan is no longer only in a conversation.** Two things came off the list before
  it was published: a macOS build, because CUDA left macOS and NVIDIA publishes nothing
  modern for it, and a compiler of our own, because a second implementation of `nvcc`
  would be a second source of truth about a target that already has one. The roadmap says
  where the remaining rows came from instead: a user-visible lie found by measuring, an
  invariant the knowledge base already stated, or an upstream change in NVIDIA's index,
  URL layout or driver output.

## [0.33.0] - 2026-12-22

**Objective:** Let `doctor` answer "can the toolkit I selected build for this card" without compiling anything.

### Added

- **A `Toolkit` line in `doctor`, and `toolkit_arch` in its JSON.** Gate 1 says which
  toolkit can run on this driver; it does not say whether that toolkit knows the card,
  and the two came apart when `sm_120` shipped. The line is decided from the card's
  compute capability and the toolkit's own `nvcc --list-gpu-arch`, so it needs neither a
  host compiler nor a GPU and arrives on the machine where a user is stuck:
  `Toolkit: 11.8.0 ⚠️ cannot build for this sm_120 card; the newest architecture it
  knows is compute_90. A newer CUDA is the fix, and the host compiler is not involved`.
- **`toolkit_arch: { toolkit, card, newest, count, card_supported }`** in `doctor
  --json`, the same facts the sentence is built from, so a CI job asserts the pair
  instead of reading prose. `card` and `card_supported` are absent when there is no card
  to compare against, and then no line is printed: a build host and a container whose
  card cannot be named would only get a hedge about hardware they do not have.

### Changed

- **The card-versus-toolkit comparison lives in `system::toolkit_arch`.** `verify` and
  `doctor` now ask one implementation of "12.0 is newer than 9.0" rather than two, and
  `install::verify` re-exports the helpers it used to own so nothing else moved.

## [0.32.0] - 2026-12-22

**Objective:** Stop calling a GPU that cannot be named a GPU that is not there, which is the container everyone runs CUDA in.

### Fixed

- **"No GPU detected" covered two machines and was false about one of them.** In a
  container with a card passed through, `nvidia-smi` is often not in the image and
  `lspci` is not either, so nothing can read the compute capability and the compile
  line said the GPU was missing. The reader then goes looking for hardware that is in
  the box. The three states are now distinct, and the sentence says which one it is:
  `compiled to 6 bytes for nvcc's default architecture (a GPU is present, but its
  compute capability could not be read; pass --arch to name it)`. A build host with no
  card keeps "no GPU detected", because there it is true.
- **An AMD card was neither.** It is not a CUDA target and it is not an unreadable
  NVIDIA one, so it counts as no card for this purpose; `target_from` decides that from
  the vendor, and a unit test names all four machines.

### Changed

- **`CompileTarget` replaces the pair of `Option<&str>` arguments.** An option can say
  "an architecture" or "not an architecture"; the bug was that the second case is two
  different machines. Nothing in the command line changed for the first case.
- **The compile line puts the size before the explanation** when the explanation is
  long, so the sentence ends on something the reader can act on.

## [0.31.0] - 2026-12-22

**Objective:** Answer "can this toolkit build for my card at all" from the toolkit's own list, before a compiler or a download is involved.

### Added

- **An `arch` check in `verify`, measured from `nvcc --list-gpu-arch`.** A Blackwell
  buyer with an 11.8.0 tree used to learn that the toolkit predates the card only when
  a compile failed, and on this host GCC 16 also failed, so the two problems arrived
  together. `verify 11.8.0 --arch sm_120` now answers without a host compiler and
  without a GPU: `this nvcc lists 16 architectures and sm_120 is not one of them; the
  newest it knows is compute_90`. The remedy says a newer CUDA is the fix, that
  reinstalling the same version will not add the architecture, and that the host
  compiler is not involved.
- **The list is read, never tabulated.** "CUDA 12.8 is the first that knows sm_120"
  goes stale the week a new card ships, so the number comes from the installed nvcc.
  Where nvcc does not answer the flag, no `arch` line is printed at all: silence is not
  evidence, and a fabricated pass would be worse than a missing line.
- **`--arch` no longer requires `--compile`.** Whether a toolkit can build for a card
  is a different question from whether this host's GCC can compile anything, and it is
  answerable on a machine with no compiler at all. With `--compile` the flag is still
  the `-arch` the kernel is built for.

### Fixed

- **Architectures are compared as versions, not as strings.** `sm_120` is 12.0 and
  `sm_121` is 12.1, while `sm_90` is older than `sm_100`; string order calls `sm_90`
  newer than `sm_100`. nvcc prints its own list out of order (`compute_107` comes after
  `compute_121`), so the check sorts by the parsed pair and names the newest correctly.

## [0.30.0] - 2026-12-22

**Objective:** Make `verify --compile` prove the toolkit against the card that is in the machine, and stop blaming the host compiler for an architecture nvcc has never heard of.

### Added

- **`verify --arch <arch>`.** `--compile` compiled the test kernel with no `-arch`,
  so it proved the toolkit for nvcc's **default** architecture rather than for the
  GPU present. It now reads the card's compute capability (`sm_75` here) and passes
  it on; the `compile` line names it, `kernel.cu compiled for sm_75 to 4240 bytes`.
  A host with no GPU keeps nvcc's default and says so, because that is the honest
  sentence there: `for nvcc's default architecture (no GPU detected)`.
- **The `verify --json` document says what was tested.** `compile_arch` names the
  architecture the kernel was built for, `compile_failure` names the kind of failure
  (`host_compiler`, `architecture`, `other`) so a CI job can tell the two apart
  without matching prose, and `remedy` carries the sentence a human needs. All three
  are absent when `--compile` was not passed, and `compile_arch` stays absent then
  even though the machine's card is known, because that run proved nothing about it.
  Until 0.30.0 JSON mode printed no remedy at all: the sentence lived in the prose
  branch, which is the branch a CI log never reaches.
- **A build host can prove a toolkit for a card it does not have.** That is the
  reason `--arch` exists: CI runners have no GPU, and a release artefact has to be
  checked for the card that will run it. It takes `sm_75`, `compute_75` or `sm_90a`;
  `75`, `sm75`, `sm_` and `sm_75b` are refused with the shape to copy instead of
  being handed to nvcc, and `--arch` without `--compile` is refused rather than
  silently ignored, because a flag the user believes did something is worse than a
  flag that is missing.

### Fixed

- **An unsupported architecture was answered with compiler advice.** Every compile
  failure produced the GCC sentence, so `verify 11.8.0 --compile --arch sm_120` said
  `nvcc fatal : Value 'sm_120' is not defined for option 'gpu-architecture'` and then
  told the reader to reinstall a compiler that was never involved. Failures are now
  classified from what nvcc actually said, and the three remedies are different: an
  architecture this toolkit predates means a newer CUDA is the fix; an unsupported
  host compiler means change the compiler or the CUDA version; anything else means
  the tree is damaged and `--force` is the fix.
- **A failure with no known cause no longer borrows a cause.** When the message
  matches nothing, the report says so and keeps nvcc's own words instead of
  inventing a diagnosis.

## [0.29.0] - 2026-12-22

**Objective:** Make a bug report safe to paste in public, so the facts a maintainer needs stop competing with the things a user cannot publish.

### Added

- **`cudamgr bugreport`.** One markdown document containing the version, the
  platform, `doctor --json`, `list --json`, `current --json` and the last 80 log
  lines, with the private parts replaced before anything reaches stdout: the home
  directory becomes `~`, a username in a path becomes `<user>`, and
  `scheme://user:password@host` becomes `scheme://***@host`. `--output` writes a
  file, `--json` carries `report`, `redactions_applied` and `uploaded: false`. It
  uploads nothing.
- **Checksums survive the redaction on purpose.** A digest in a report is evidence:
  it is what a checksum-mismatch investigation needs. A redactor that eats hex
  strings would make those bugs unreportable, which is worse than the leak it
  prevents. There is a test that a 64-character SHA256 comes through untouched.
- **The bug-report form asks for the report instead of a loose field.** The issue
  template now has a required `cudamgr bugreport` box, with the redaction described
  where the reporter reads it, and the old `doctor` box became optional.

### Fixed

- **A stray JSON envelope in prose mode.** `--output` called `cli::json::emit`,
  which writes JSON whether or not `--json` was passed, so
  `cudamgr bugreport --output report.md` printed a `}` above its success line. The
  prose branch now prints only the sentence, and a test asserts the prose output
  contains no brace at all.
- **`~.cudamgr` instead of `~/.cudamgr`.** The first version of the home replacement
  swallowed the trailing separator. Both separators are handled now, for the Windows
  form as well, and two unit tests name the result they expect.

### Verified

- Spawned the real binary with `HOME=/tmp/.../alice-home`, `USER=alice` and
  `HTTPS_PROXY=http://alice:<secret>@corp-proxy:3128`: the report contains no
  `alice-home`, no `/home/alice`, no `alice:` and no secret, and does contain `~`
  paths and the proxy host. Nine unit tests and five integration tests, including one
  per redaction shape and one for each output mode.

## [0.28.0] - 2026-12-22

**Objective:** Make `doctor` and `current` stop recommending a command that refuses, now that 0.27.0 made that command refuse.

### Fixed

- **`doctor` told you to run `eval "$(cudamgr env)"` on a machine where it cannot
  run.** With a selection whose tree had been deleted, the summary said
  `The selected 12.6.3 is not on your PATH... Add `eval "$(cudamgr env)"` to your
  shell profile`, and that command exits 1 with "not on disk" (0.27.0). Advice that
  cannot work is worse than no advice: it costs the reader a round trip and teaches
  them the tool is guessing.
- **A stale `PATH` entry read as an active toolkit.** `rm -rf` on a tree leaves the
  profile's `export` behind, so `current` printed `active in this shell` for a
  directory that was not there, and `doctor` compared the ordering of a path that no
  longer existed. `PathShadow` now decides `Missing` before any `PATH` question, and
  the note names the toolkit directory, says no `PATH` change would help, and gives
  both repairs.
- **`Compatible` was a verdict about the machine that ignored the selection.** A host
  that can run CUDA with a selection pointing at nothing is not a clean bill of
  health, so the status moves to `compatible with warnings` when the selection is the
  only problem. It never moves a real verdict the other way.

### Verified

- A/B on the same registry fixture: the published 0.27.0 prints
  `The selected 12.6.3 is not on your PATH, so a plain nvcc runs /opt/cuda/bin/nvcc
  (13.5). Add `eval "$(cudamgr env)"` to your shell profile.` The working tree prints
  the tree path, "there is nothing to activate and no PATH change that would help",
  `cudamgr install 12.6.3 --force` and `cudamgr uninstall 12.6.3`.
- `current` in the same state prints
  `PATH      nothing to activate: the selected tree is not on disk` instead of
  `active in this shell`, with `PATH` containing the deleted directory.
- Both repairs the new message names were run end to end: `cudamgr uninstall 12.6.3
  --yes` clears the registry entry, and `cudamgr install 11.8 --minimal --yes
  --force` rebuilt a deleted tree from the archives already on disk, offline, exit 0,
  after which `list` showed no warning and `env 11.8.0` printed the export block.
- Two unit tests (`a_deleted_toolkit_is_missing_not_misordered`,
  `only_a_missing_selection_promotes_a_clean_status`) and two integration tests in
  `tests/ghost_toolkit_test.rs`. The status assertion lives in the unit test because
  the sandbox on this host already carries a glibc warning, so asserting the status
  in the integration test would have passed whether or not the selection counted.

## [0.27.0] - 2026-12-22

**Objective:** Stop handing a shell a toolkit that the disk says is gone, and make the registry's claim checkable in the four places that act on it.

### Fixed

- **`env` activated a deleted toolkit and reported success.** A registry entry whose
  directory had been removed exported `CUDA_HOME` at a path that was not there,
  prepended a dead `bin` to `PATH`, and exited 0. The shell hook runs `env` on every
  `cd`, so this was the state of every new prompt: the next `nvcc` failed with an
  error that named no cause, or the machine's older `/opt/cuda` won and the build
  used headers nobody chose. `env` now prints nothing on stdout (the hook evaluates
  it), explains on stderr, and exits 1, which leaves the shell exactly as it was.
- **`pin` wrote a pin to a version that does not exist.** The KB said `pin` resolves
  through `pick_version` so a pin cannot name an uninstalled version; the registry
  said the version existed, so it passed and put `12.6.3` into `.cuda-version`,
  breaking every `cd` into that tree. It now refuses before writing.
- **`use` warned and then printed a checkmark.** It said "nvcc not found, reinstall
  with --force" and "Active CUDA version is now 12.6.3" in the same breath, exit 0.
  A missing directory is now a refusal that does not touch the registry; a real tree
  without `nvcc` still selects, because a profile installed without the compiler is
  a legitimate install.
- **`current` called a deleted tree active.** It now prints
  `State  MISSING: the directory is not on disk.` with both repairs, and `--json`
  carries `missing: true`.

### Verified

- Against a registry naming a deleted tree: `env` exits 1 with 0 bytes on stdout and
  names the version, the path, `cudamgr install 12.6.3 --force` and
  `cudamgr uninstall 12.6.3`; `pin` exits 1 and writes no `.cuda-version`; `use`
  exits 1 and leaves `registry.json` byte-for-byte unchanged; `current` shows the
  MISSING line and `missing: true`.
- The hook itself, run through `bash` with `eval "$(cudamgr env 2>/dev/null)"`,
  leaves `CUDA_HOME` unset rather than pointing at the ghost.
- A tree that exists with no `nvcc` in it still activates (`env` exit 0) and reports
  `missing: false`, so the guard is about the directory and not about the compiler.
- Six integration tests in `tests/ghost_toolkit_test.rs`, one per claim above plus
  the partial-profile case. Before the change `env` exited 0 and printed the export
  block for the same fixtures, which is how the bug was found.

## [0.26.0] - 2026-12-22

**Objective:** Make the number the launch film puts on screen a measured, guarded fact instead of a plausible one, and fix the flag that `init` told people to use and then rejected.

### Added

- **One `cd` has a printed cost and a budget in CI.** The hook runs on every directory
  change, so its cost is paid in every shell forever and nobody had ever measured it:
  `cudamgr env --shell bash` takes 1.2 ms, the whole hook in a running shell 5.9 ms,
  and a fresh bash 10.5 ms. `tests/shells/run.sh` now times the hook over ten
  forced activations on every push, prints the mean, and fails above 25 ms. The
  film's "nvcc switches in 0.01 seconds" is true with headroom, and now it cannot
  quietly stop being true.
- **Leaving a pinned tree is checked, not just entering it.** Entering a repo with a
  `.cuda-version` applied the pin and was tested in bash, zsh and fish; `cd` back out
  was neither tested nor documented. It now restores the global `cudamgr use`
  selection in all three shells, under `env -i`, and the harness fails if it does not.
  A hook that only applies a pin leaves the last project's toolkit active in an
  unrelated directory, compiling against the wrong headers until something links.

### Fixed

- **`cudamgr init` rejected the flag its own error message recommended.** `env` takes
  `--shell`, `init` took a positional, and `init --shell github` answered "pass
  `--shell github`", which clashed with clap as an unexpected argument. Both spellings
  work, they must agree when both are given, and two different shells is an error that
  names both instead of silently picking one.
- **`init`'s argument is documented as `SHELL` in `--help`.** It read
  `[SHELL]` for a positional and now says `--shell <SHELL>` beside it, so the help and
  the error message describe the same command.

### Verified

- `tests/shells/run.sh` on this host: bash pin on cd PASS (`11.8.0` to `12.6.3`), bash
  back out of a pin PASS (`12.6.3` to `11.8.0`), `one cd costs PASS (mean 3 ms,
  budget 25 ms)`. zsh and fish were skipped by name here and run in CI, which installs
  both.
- Two integration tests in `tests/cli_integration_test.rs`: the two spellings produce
  byte-identical hooks, agreeing duplicate flags are accepted, disagreeing ones exit
  non-zero naming both, and `--shell github` is refused by name.
- Measured with two real toolkits in one root (13.5.1 and 11.8.0, installed offline):
  `cd /var/tmp/pp/proj-a` then the hook gives
  `CUDA_HOME=/var/tmp/gpu23/versions/13.5.1` and `nvcc --version` reports
  `Build cuda_13.5.r13.5`, while `proj-b` gives `11.8.0` and `Build cuda_11.8.r11.8`.

## [0.25.0] - 2026-12-22

**Objective:** Keep the list of installable CUDA versions when the network goes away, instead of swapping it for a table frozen into the binary.

### Added

- **`list --available` caches NVIDIA's version index and reads it offline.** Every
  successful fetch is written to `<root>/cache/version-index.json`, and a failed
  fetch reads that copy instead of falling straight through to the table compiled
  into this binary. The two are not the same list. Measured here: the live index
  named 24 installable versions, the built-in table named 33 including releases
  that have no redist manifest at all, so the "offline" answer could be larger and
  at the same time less true. The cached page answered with the 24.
- **`available_source` has a third value, `nvidia-index-cache`.** A cached list can
  be missing a release published since it was written, which is a different claim
  from a fresh fetch, and a script that reads `--json` should not have to guess.
  The text view says the same thing where a person reads it:
  `Version list: cached NVIDIA release index (under a minute old, network unreachable)`.

### Fixed

- **The fallback could only get quieter, never more informative.** The version
  index had one fallback (the built-in table) and no way to say how old the answer
  was. It now carries its provenance as a value rather than a string literal at each
  call site, so the two callers cannot drift, and a corrupt or empty cached page is
  ignored rather than parsed into a shorter list that looks like a complete one.
- **A misconfigured mirror is not a network failure.** The mirror URL is resolved
  before the fetch block, so a bad `CUDAMGR_MIRROR` still fails immediately with the
  reason instead of being caught by the cache fallback and served a stale list under
  a configuration error.

### Verified

- Online: `list --available` names 24 versions, writes an 18 KB cache file, and the
  JSON says `available_source: "nvidia-index"`.
- Offline with the cache (`CUDAMGR_MIRROR=https://127.0.0.1:1`): the same 24, the
  line reads `cached NVIDIA release index (under a minute old, network unreachable)`,
  and the JSON says `nvidia-index-cache`.
- Offline with no cache: `built-in registry (offline)`, 33 versions, and a `Cause:`
  line naming the closed port, which is the case that has to keep failing visibly.
- Two integration tests in `tests/offline_test.rs` against the closed port, plus unit
  tests for the age wording and the cache location.

## [0.24.0] - 2026-12-22

**Objective:** Stop `doctor` from calling a working compiler too new, and judge every GCC against the CUDA line this machine can actually run.

### Fixed

- **The GCC warning was about CUDA 12.x on machines that can run 13.x.** One
  hardcoded band decided every host: GCC above 13 was "too new", with advice to
  install a `gcc13`. On the machine this was found on (driver 620.85.02, ceiling
  13.5, GCC 16.2.1) CUDA 13.5.1 compiled a kernel and the program printed the
  right answer, so the warning described a toolkit that host cannot install and
  pointed at a package it does not need. The ceiling now comes from the driver's
  newest toolkit, where the numbers are 11 for 11.x, 13 for 12.x and 16 for 13.x,
  and the last one is a measurement rather than a release note.
- **Above what was measured is no longer called incompatible.** GCC 17 gets
  "newer than this project has measured with CUDA 13.5 (measured through GCC 16
  on x86_64). `cudamgr verify <version> --compile` settles it", which is true and
  gives the reader a way to answer it, instead of a verdict the project cannot
  support. `TooOld` names the minimum (GCC 5) the same way.
- **The compiler no longer drives the summary and the warnings apart.** The
  verdict is now one function, `judge_against_the_cuda_line`, so the
  `Compiler: ✅` line and the warning list cannot disagree, and the case for a
  machine with no driver is "nothing to judge", not an early return that drops
  the rest of the analysis.

### Verified

- `cudamgr doctor` on the host above: `Compiler: ✅ GCC 16.2.1`, no GCC warning,
  while gate 3 still explains why a 12.x toolkit cannot build there.
- The same binary with a fake `nvidia-smi` reporting 535.104.05 (ceiling 12.2):
  `Compiler: ⚠️ GCC 16.2.1` and
  "GCC 16.2.1 is newer than CUDA 12.2 supports (max GCC 13)." with the Arch hint,
  so the honest case still warns and names the line it is about.
- Kernel built and run with the 13.5.1 toolkit: `nvcc -arch=sm_75 add.cu`, output
  `device: NVIDIA GeForce GTX 1650 (sm_75), driver runtime 13050` and
  `c[1024] = 3072.0 (expected 3072.0)`, exit 0.
- Six assertions on the verdict per line in `src/system/tests.rs`, and a
  report-level test in `src/system/report.rs` that runs `doctor`'s own analysis
  for a 13.5 ceiling (no GCC finding) and a 12.2 ceiling (the warning above).

## [0.23.0] - 2026-12-22

**Objective:** Cache the one file that made an air-gapped install impossible, even with every byte already on disk.

### Added

- **The redist manifest is cached, and used when the index is unreachable.**
  0.22.0 made an install read the archives a previous `download` left behind, which
  was half the job: the manifest is the map that names every artifact, its URL and
  its digest, so without it the install failed before it looked at a single file.
  Each successful fetch is now written to
  `<root>/cache/manifests/redistrib_<full version>.json`, and a failed fetch falls
  back to that copy with one line on stderr saying so. A stale manifest is safe
  because the digests still decide; what it cannot do is invent an artifact that
  was never downloaded.

### Fixed

- **The fallback returned before it could run.** The first version of it used `?`
  inside the fetch chain, so a connection error left the function instead of
  producing an error for the cache check. Measured against a closed port, the
  install failed with exactly the message it printed before the feature existed.
  Every step now produces an error value, and the tests use an unreachable mirror
  rather than a unit test of the reader, because that is the shape of the bug.

### Verified

- Air-gapped sandbox: `CUDAMGR_MIRROR=https://127.0.0.1:1` (a closed port), the
  manifest cached, and 21 archives from an earlier `download 11.8`.
  `install 11.8 --minimal --yes` exits 0, prints
  `NVIDIA's index is unreachable; using the cached manifest for 11.8.0. Artifacts
  still have to match their published digests.`, reuses all six archives, and
  `verify 11.8` then reports `CUDA 11.8.0 works`.
- `tests/offline_test.rs`: two cases over that closed port, one where a cached
  manifest must be read (and the message must be `lists no artifacts`, not a
  connection error) and one where nothing is cached and the network error must
  still be the answer. No network, no fixture, runs anywhere.
- One unit test on `manifest_cache_path`, asserting the part that is a promise.

## [0.22.0] - 2026-12-22

**Objective:** Read the bytes that are already on disk instead of fetching them again.

### Fixed

- **`gc` could not see the partial downloads it existed to reclaim.** The collector
  listed one directory, `downloads/`, and `download` writes
  `downloads/<full version>/<file>.part`, so the entry it saw was a directory,
  directories were filtered out, and the answer was `nothing to reclaim`. Measured on
  an interrupted `download 11.8`: 798 MB under `downloads/`, and `cudamgr gc`
  reporting nothing. It now walks the tree, labels each finding by its path inside
  `downloads/`, prunes the empty version directory after the last file, and refuses
  anything that resolves outside the tree. Finished archives are not touched: they are
  what `download` was asked to produce.

- **A completed archive was downloaded again.** `PackageDownloader` had no
  "already here" check, so a re-install, a resumed `download`, or an artifact left by
  a previous attempt cost the full transfer again. `complete_at` now compares the
  digest, and the size when the manifest publishes one, before any request is made. A
  file with no published digest is never treated as complete.

### Added

- **`install` reads what `download` fetched.** The two commands used different trees
  and nothing joined them: `download` wrote `<root>/downloads/<full version>/`,
  `install` fetched into `<root>/cache` and deleted it after extraction. An install
  now looks for a verified archive in the download tree first, uses it in place
  without copying or deleting it, and says so.

### Verified

- Sandbox with an interrupted `download 11.8` (21 finished archives, one 358 MB
  `.part`): `gc --yes` reclaimed exactly 358 MB and left 440 MB of finished archives,
  and no `.part` remained.
- `install 11.8 --minimal` against that tree reused all six archives it needed and
  printed `(from the download cache, verified)` for each, exit 0; the archive count was
  21 before and 21 after, and the installed `nvcc` reports `release 11.8, V11.8.89`.
- `tests/gc_test.rs` grew three cases: a nested partial is found, labelled and
  reclaimed with its empty directory; a finished archive survives `gc --yes`; a
  symlinked `.part` pointing outside the tree is ignored. Eight cases in that file.
- One unit test over `complete_at`: matching digest, uppercase digest, wrong size,
  wrong digest, no digest to check, and a missing file.

## [0.21.1] - 2026-12-22

**Objective:** Stop claiming a PATH edit that cannot happen off Windows.

### Fixed

- **`uninstall`, removing the active version, said `CUDA was removed from your
  PATH` on Linux and macOS.** Nothing was removed, because no process can change
  its parent shell, and the shell that had activated the toolkit kept a directory
  that no longer existed. The sentence now differs by platform: on Windows the
  edit is real and it says so; elsewhere it says the shell still points at the
  deleted directory and names the two ways out. `active_removal_note()`
  (`src/cli/commands.rs`) holds the one string, split by `cfg`.

### Verified

- An adopted 12.6.3 tree with the selection active, then
  `cudamgr uninstall 12.6.3 --yes`: the new line is
  `This shell's PATH still points at the deleted directory. Open a new terminal,
  or run 'cudamgr use <version>' and then 'eval "$(cudamgr env)"'.`
- A unit test in `src/cli/tests.rs` asserts the Unix wording claims no edit, says
  what is true, and names the fix, and that the Windows wording keeps its claim.
- `docs/kb/shell-activation.md` records the before and after, because the mistake
  is a string that reads as helpful and is a lie about who did what.

## [0.21.0] - 2026-12-22

**Objective:** Ask the runtime half of the same question, because a program that loads the wrong `libcudart` names neither toolkit.

### Added

- **`cudamgr doctor` reports which `libcudart` the loader would pick.** 0.18.0
  taught it to name the `nvcc` your shell runs; this is the same bug one level
  down. `cudamgr env` prepends the selected `lib64` to `LD_LIBRARY_PATH`, a shell
  that already has a system CUDA earlier keeps it, and the loader takes the first
  directory with the soname the binary wants. A program linked against 12.6 then
  runs against 13.x and fails with a symbol or driver complaint that names
  neither. `doctor` now prints `libcudart on LD_LIBRARY_PATH: <path> (<major>)`
  and warns when it is not the selected runtime.

- **`lib_shadow` in the `doctor --json` document**, the same shape as
  `path_shadow` with the soname's major as its version. Absent on Windows, where
  the loader does not read that variable; the check declines to guess rather than
  reproduce a search order it cannot verify.

### Notes

- The check reads `LD_LIBRARY_PATH`, the variable this tool owns. The system
  linker cache is out of scope and is already covered by the installation
  detector. Stated in the KB because the boundary is not obvious.

### Verified

- Sandbox with an adopted 12.6.3 tree and a stand-in system library directory
  holding `libcudart.so.13`: the warning names both sides and `LD_LIBRARY_PATH`.
- In sync (selected `lib64` first): no block at all. Absent from the variable:
  the note says which runtime loads instead. No `LD_LIBRARY_PATH`: `none`.
- `tests/shadow_test.rs` grew three cases over those orders, and now covers nine
  end to end across the compiler and the runtime question.
- Eight unit tests over the pure parts: first entry wins, the highest soname in a
  directory stands for it, a directory without the runtime is skipped, a
  development symlink has no version, and the wording carries no dash.

## [0.20.0] - 2026-12-22

**Objective:** Answer the driver question at the moment a version is chosen, not after the download.

### Added

- **`list --available` names the driver ceiling and marks what it cannot run.** The
  list is what a user reads to choose, and it said nothing about the machine
  reading it. A version beyond the driver used to be discovered the expensive
  way: 1 to 3 GB downloaded, extracted, and then a program that compiled fine
  died with "CUDA driver version is insufficient for CUDA runtime version". The
  list now opens with `Driver: NVIDIA 580.65.06 runs CUDA up to 13.0` and appends
  `needs a newer driver` to the versions above it. Versions below the ceiling are
  left alone, because a marker on every line is noise, not information.

- **`list --available --verbose` gained a `This driver` column**, with `ok`,
  `needs a newer driver` and `unknown` side by side with the minimum driver. The
  three-way answer is deliberate: a missing driver is not a verdict about the
  version.

- **`driver`, `driver_max_cuda` and per-version `runnable` in `list --json`**,
  additive, with `runnable: null` when nobody could judge. `null` is not `true`.

### Verified

- Real host, driver 620.85.02 supporting CUDA 13.5: the list opens with that
  ceiling and no version is marked.
- With a stand-in `nvidia-smi` reporting 580.65.06 / CUDA 13.0, every version
  from 13.1 up is marked and 13.0 and below are not.
- `tests/available_test.rs`: three end-to-end cases over the stand-in driver, the
  ceiling line, the marker boundary at exactly the ceiling, and the JSON field.
  The verbose table is checked separately.
- One unit test over the helpers covering all three answers, including that an
  unjudgeable version produces no marker and no claim.

## [0.19.0] - 2026-12-22

**Objective:** Say that a shell will not run the version you just selected, at the moment you select it.

### Added

- **`cudamgr use` warns when the shell will still run another `nvcc`.** 0.18.0
  taught `current` and `doctor` to name the winner in `PATH`, but those are
  commands a user runs when they already suspect something. The person who just
  typed `use 12.6` is the one who can fix it in one line, and they are looking
  at the output. The warning names both `nvcc`s and where to move the line.

- **`use --json` carries `path_shadow`**, the same object `current` and `doctor`
  emit, computed after the registry write so it describes the new selection. The
  prose warning routes through `outln!`, so it goes to stderr in JSON mode and
  the document stays parsable.

### Verified

- Sandbox with a stand-in system toolkit ahead of an adopted 12.6.3 tree:
  `cudamgr use 12.6` printed `Active CUDA version is now 12.6.3` and then
  `Your shell runs /var/tmp/sh18sys/bin/nvcc (13.0) instead of the selected
  12.6.3`, followed by the existing shell instructions, which are the fix.
- `tests/shadow_test.rs` grew two cases: the warning at `use` time, and the
  `path_shadow` object in the `use` document, now six tests over the orders.

## [0.18.0] - 2026-12-22

**Objective:** Name the `nvcc` your shell actually runs, and say so when it is not the one you selected.

### Added

- **`cudamgr current` and `cudamgr doctor` report which `nvcc` wins in `PATH`.**
  `cudamgr use 12.6` changes what `cudamgr env` prints; it cannot change a shell
  that already has another CUDA earlier in `PATH`. The shell takes the first
  `nvcc` it meets, so `nvcc --version` kept printing 13.0 while every cudamgr
  command said 12.6 was selected, and nothing was broken enough to explain it.
  `current` now prints `Runs <path> (<release>)` under `Path`, and `doctor`
  prints the same line under `Which nvcc runs`.

- **A warning when the selected toolkit is shadowed.** It names both sides, the
  release each one reports, and the fix: move `eval "$(cudamgr env)"` after the
  system CUDA lines, or take the system one off `PATH`. When the selected bin is
  not in `PATH` at all, the warning says that instead, because the fix differs.

- **`path_shadow` in the `--json` document for `current` and `doctor`**:
  `resolved`, `resolved_version`, `active_dir`, `active_version`,
  `active_on_path`. `on_path` stays: it answers membership, which is a different
  question, and removing it would have broken parsers to save one field.

### Fixed

- **`current` no longer says `PATH: active in this shell` when another `nvcc`
  comes first.** That answer came from a membership test: the selected directory
  was in `PATH`, so it passed, and the compiler that ran was still the wrong
  one. Only an ordering comparison can see this, and that is what the check is
  now.

- **One `nvcc --version` parser instead of two.** The toolkit detector and the
  new resolution check read the same release line through `parse_release`.

### Verified

- Sandbox `/var/tmp/sh18` with an adopted 12.6.3 tree and a stand-in system
  toolkit at `/var/tmp/sh18sys/bin`:
  - selected directory first: `Runs /var/tmp/sh18/versions/12.6.3/bin/nvcc (12.6)`
    and `PATH active in this shell`, no warning.
  - selected directory present but second:
    `Runs /var/tmp/sh18sys/bin/nvcc (13.0)`, `PATH another nvcc comes first, see
    below`, and the warning naming both sides.
  - selected directory absent from `PATH`: the warning says it is not on `PATH`
    and names the `nvcc` that runs instead.
- `tests/shadow_test.rs`: four end to end cases over those orders, including that
  the warning appears, that "active in this shell" does not appear when it is
  false, and that `doctor --json` reports the same resolution.
- Nine unit tests over the pure parts: first entry wins, an in sync selection
  stays silent, a missing selection names its stand-in, a non-executable `nvcc`
  is not the winner, empty `PATH` entries are skipped, and the release parser.

## [0.17.0] - 2026-12-22

**Objective:** Say how fast a download is going and how long is left, and say it from one place instead of three.

### Changed

- **The download progress line reports throughput and an estimate.** It showed a percentage
  and a byte count, which on a 4 GB TensorRT wheel or a 1.1 GB cuDNN archive says nothing
  about whether to wait or go to lunch. It now carries `8.0 MB/s  ETA 00:01`, derived from
  bytes and one clock reading, with a long filename cut in the middle so the extension
  survives and the redraw stays on one row.

- **One renderer instead of three copies.** `install`, `cudnn install` and `tensorrt
  install` each had their own closure: the same 150 ms throttle, the same percentage
  arithmetic over `Option<u64>`, the same `\r` and the same closing newline. They had
  already drifted on what preceded the numbers. All three now call
  `src/install/progress.rs`.

### Fixed

- **The first progress report was dropped when it arrived inside the throttle window.** That
  report carries the resume offset, so a download picking up at 80% could spend its first
  150 ms showing nothing at all. The window is now backdated at construction, and a test
  asserts that the first call draws and that the last chunk is never dropped.

### Verified

- In a real pseudo-terminal (`script -qec`, so `stderr.is_terminal()` is true), installing
  12.6 minimal printed
  `[4/6] cuda_nvrtc-linu….6.85-archive.tar.xz  87.0%  28.5 MB / 32.8 MB  8.0 MB/s  ETA 00:01`
  and the install completed.
- Redirected (`install ... > log 2>&1`): zero carriage returns and zero rate lines, which is
  the CI and log-file case.
- Eight unit tests over the pure renderer: a known total, an unknown total (no percentage,
  no estimate), a zero-duration first chunk that must not divide by zero, mid-truncation
  that keeps the extension, the throttle dropping repeats but never the final chunk, and
  `mm:ss` versus `h:mm:ss` estimates.

## [0.16.1] - 2026-12-22

**Objective:** Accept the `.cuda-version` that a Windows editor actually writes, instead of a version that cannot exist.

### Fixed

- **A `.cuda-version` saved with a UTF-8 byte-order mark was rejected, with a message that
  contradicted itself.** The file named `\u{feff}13.5.1`, that matched no installed version,
  and the error read *"asks for CUDA 13.5.1, which is not installed. Installed: 12.6.3,
  13.5.1"*, the same version in both halves of one sentence. Notepad writes UTF-8 with a
  BOM and so does PowerShell 5.1's `Out-File -Encoding utf8`, which between them are how
  this file gets created on Windows. The mark is stripped before parsing; the rest of the
  file is untouched.

### Verified

- Reproduced on the published `0.16.0` binary with `printf '\xef\xbb\xbf13.5.1\n'` into a
  `.cuda-version`, then confirmed the same fixture resolves after the fix.
- Unit tests now pin every line ending a Windows editor produces (CRLF, lone CR, LF, no
  trailing newline), the BOM case, and a BOM in front of a comment line so a file that
  documents itself still works.
- Re-probed the neighbouring cases on the same binary while there: a state root containing
  spaces and non-ASCII (`/var/tmp/edge17/a b/ü`) resolves through `current` and `env`, and
  an unreadable `versions/` still lets `list` report the registry.

## [0.16.0] - 2026-12-22

**Objective:** Give a tree the registry lost a way back that does not cost a re-download, and prove it before believing it.

### Added

- **`cudamgr adopt <version>` registers a toolkit tree the registry no longer knows about.**
  A corrupt `registry.json` is quarantined to `registry.json.corrupt` and the tool carries
  on, which is right, but it also makes every installed toolkit an orphan, and until now the
  only remedy was `install --force`: recovering a 500-byte file by downloading every
  gigabyte again. `adopt` claims one tree, by exact name or unique prefix, without touching
  what is inside it.

  It is gated on the checks `cudamgr verify` already runs (nvcc answers, header present,
  runtime library present), because a directory name is not evidence of what is inside it:
  a tree that fails is refused with the failing checks named, and `gc` stays the command
  that removes it. The name must be digits and dots, the same rule the registry loader
  applies to entries it reads, so a directory called `backup` cannot become a version row. A
  tree held by a live install lock is refused, since that install writes its own entry when
  it finishes. Adoption twice is refused rather than tolerated.

- **`docs/kb/gc.md` covers both directions**, and the invariant "there is no adoption of
  unregistered directories" now says which part of it is load bearing: *silent* was the
  word, and a person asking once with a version in hand is not silent.

### Changed

- **The orphan advice in `list` names the levers that exist.** It said "re-run with the same
  `XDG_DATA_HOME` you installed under", which has not moved the registry since 0.13.5 and
  contradicted the line directly above it; the same panel already printed the registry path
  under `CUDAMGR_HOME` or `HOME`. It now says a tree is never adopted silently, names
  `cudamgr install <version> --force` for the first orphan and `cudamgr gc` for the rest.

### Verified

- `tests/adopt_test.rs`: a working tree is registered and its `nvcc` is byte-identical
  afterwards; a broken tree is refused with `nvcc` named and the registry unchanged; a
  second adopt of the same version is refused and leaves one row; an ambiguous prefix names
  both candidates and adopts neither.
- `src/cli/commands.rs::adopt_tests`: the name rule rejects `backup`, `12.6.old`,
  `12.6.3.bak`, `.locks` and `12.`; an exact name beats a prefix; `adopt 12` matches the 12
  line while `adopt 1` does not match `12.6.3`.
- By hand against a fake toolkit: `adopt 12.6` registered `12.6.3` and printed the four
  required checks; `adopt 13.5.1` on a tree whose nvcc exits 1 was refused with all three
  failures listed; `gc` then listed that same tree as reclaimable, which is the loop
  closing.

## [0.15.1] - 2026-12-22

**Objective:** Make verify stop answering "works" when this machine's driver cannot run the tree.

### Fixed

- **`verify` said `CUDA 13.5.1 works` on a driver that cannot run a single CUDA 13.5
  program.** It checked the tree (nvcc, headers, runtime library) and never the host, so the
  one command whose whole purpose is "does this actually work" answered the easier question.
  A `driver` check now appears in the report, as a `note` rather than a `FAIL`: installing on
  a build host for another machine is supported, so a stale driver is information, not a
  broken tree.

- **The summary line contradicted the note above it.** With the tree fine and the driver
  stale, the prose ended `✅ CUDA 13.5.1 works` directly under a note saying its programs fail
  at run time. It now says `CUDA 13.5.1 is installed correctly, but this machine cannot run
  it: <reason>`, and the exit code stays 0 because the tree did pass.

### Added

- **`runnable` in the `verify` document**, next to `ok`. `ok` is the tree and decides the
  exit code; `runnable` is the host and is false when the driver check fails. A CI job
  building an image gates on `ok`, and a job picking a toolkit for this machine gates on
  `runnable`, without either parsing prose.

- **`docs/kb/json-schema.md` documents the `verify` payload**, which it never had.

### Verified

- Real driver 620.85.02: `{"ok": true, "runnable": true}`, prose `✅ CUDA 13.5.1 works`.
- Fake `nvidia-smi` reporting 580.65.06, which is how detection works: `{"ok": true,
  "runnable": false}`, the `driver` check carries the ceiling and the required driver, the
  summary is the warning above, and the exit code is 0.
- A version that is not installed still exits 1, which was re-measured through `PIPESTATUS`
  after a probe of mine measured `tail` instead.

## [0.15.0] - 2026-12-22

**Objective:** Give the unregistered trees and dead partial downloads a way out, without ever touching something the registry claims or someone is using.

### Added

- **`cudamgr gc [--dry-run] [--yes]`.** `doctor` and `list` already reported unregistered
  trees as a warning with no next step, which is a diagnosis without a treatment: the user
  is told a gigabyte and a half is unclaimed and their options are to leave it or to
  `rm -rf` next to a registry they cannot see. `gc` reclaims two things and names them:
  directories under `versions/` that no registry entry claims, and `*.part` files left in
  `downloads/` by a transfer that was never retried.

- **`gc` reports by default, and `--yes` removes.** A contradictory `--dry-run --yes`
  resolves to the harmless reading. This differs from `uninstall` on purpose: that names one
  version and prompts, while `gc` takes no argument at all.

- **A tree an install is writing is skipped, not guessed at.** A registry entry is written
  at the end of an install, so an in-flight tree and one left by a killed install are
  identical on disk; the install lock is the only difference. `gc` takes it with
  `InstallLock::try_acquire`, reports the tree in `skipped_in_use`, and moves on.

- **`docs/kb/gc.md`** documents what is reclaimed, what is refused (registered trees, locked
  trees, anything outside the two directories, lock files), and the JSON payload.

### Changed

- **`InstallLock` gained `try_acquire`**, a non-blocking sibling of `acquire`, so `gc` can
  ask "is anybody working in this tree" without waiting for them to finish.

### Verified

- `tests/gc_test.rs` pins the sandbox with `CUDAMGR_HOME`, which is the only seam that
  moves the state root on Windows; the first CI run of this release failed there because
  `HOME` does not, and three tests asserted on a document that was an error.
- `tests/gc_test.rs`: a bare `gc` removes nothing and lists both categories; `--yes`
  reclaims exactly the orphan and the partial and keeps the registered tree; `--dry-run
  --yes` removes nothing; a second run finds nothing; and a tree held by a live
  `InstallLock` survives, appears in `skipped_in_use`, and is removed only after the lock is
  dropped.
- `src/cli/commands.rs::gc_tests`: the size walker counts a symlink out of the tree as zero
  and does not follow it, the partial filter matches only `*.part` inside `downloads/`, and
  `is_direct_child` refuses a path one level down.
- By hand on a sandbox: an orphan of 3 MB plus a 2 MB `.part` reported as 5.0 MB, reclaimed
  5,242,880 bytes with `--yes`, registered tree intact, second run a no-op; a symlink
  `versions/9.9.9 → /var/tmp/outside-dir` lost only the link.

**Objective:** Keep the knowledge that makes the next probe cheaper than this one.

### Changed

- **`docs/kb/testing.md` gains the two traps that cost time while probing released
  binaries:** a `HOME` that does not exist is a correct refusal, not a missing field, and
  the debug profile is not the release profile. Both produced confident wrong conclusions
  on 22 December 2026.

## [0.14.0] - 2026-12-22

**Objective:** Tell the user before the download when their driver cannot run the toolkit they asked for.

### Added

- **`install` checks the driver against the requested CUDA version, before downloading.**
  The mapping was already embedded (`data/compatibility.json`), and `doctor` and
  `list --available` already read it, but `install` did not: on a 580 driver,
  `cudamgr install 13.5` downloaded 154 MB, `nvcc` compiled happily, and the first program
  died with `CUDA driver version is insufficient for CUDA runtime version`, with nothing
  connecting that message to the command that caused it. The warning names the installed
  driver, the newest CUDA it can run, the driver the requested version needs, and the command
  that lists versions this machine can actually run.

  It never blocks. A toolkit is routinely installed to build for another machine, or for an
  image, and the driver of the host doing the installing has nothing to do with that. The
  wording says so explicitly, because a warning that implies a refusal it cannot enforce is
  the kind of message that teaches users to ignore warnings.

- **`driver` in the install document**, on both the dry run and the real install:
  `{ installed, max_cuda, required, adequate }`. `adequate` is `null` when either side is
  unknown, which is the normal answer inside a container where there is no `nvidia-smi`; an
  unknown driver is not a verdict. A CI job can gate on `adequate == false` without parsing
  the warning text.

### Changed

- **`docs/kb/toolchain-compatibility.md` documents gate 1** (driver) the same way it already
  documented the two gates that cost an afternoon each, with the warning as it prints and the
  document as it serialises.

### Notes

- Judged per CUDA **line**: a driver the table lists for `13.5` is adequate for `13.5.1`.
  Comparing full versions reported a warning on every patch release.
- Verified with a fake `nvidia-smi` earlier in `PATH` reporting `580.65.06`, which is how the
  driver is detected in the first place: the dry run warned, the real install of 13.5 warned
  exactly once and finished, and stdout stayed a single JSON document.

## [0.13.8] - 2026-12-22

**Objective:** Make the closed-pipe fix real in the artifact, not only in the test profile.

### Fixed

- **`0.13.6` did not ship its own fix.** The release profile had `panic = "abort"`, which
  makes `catch_unwind` a no-op: `main` had nothing to catch, so the panic still ended in
  `SIGABRT` and the released binary exited **134** where the changelog promised 141. Every
  test was green, because `cargo test` builds the debug profile, which unwinds. Measured on
  the published `v0.13.6` musl binary, with no panic message because the hook had silenced
  it: an abort with an empty stderr is the worst version of this bug, since it looks like a
  crash from nowhere.

  The abort setting is gone. A release binary now exits 141 on a closed pipe, verified
  locally on the fat-LTO artifact and, from this release on, by CI against the binary it is
  about to upload.

### Added

- **A smoke step in `.github/workflows/release.yml`** that runs `doctor | head -1` on the
  built artifact for both x86_64 Linux targets and fails the release unless the exit code is
  141. The gate is on the thing being shipped, which is where the difference between the two
  profiles lives.

- **`tests/release_profile_test.rs`** reads `[profile.release]` and refuses the setting, with
  the reason in the failure message. It ignores comments, because the table's own comment
  names the setting it forbids.

### Changed

- **The release binary is 639 KiB larger** (`5,355,088` to `6,008,872` bytes) because
  unwinding tables are compiled in. On a tool that downloads multi-gigabyte toolkits this is
  not a trade worth a second thought, and it buys `InstallGuard`'s cleanup on a panic as
  well as a quiet pipe.

## [0.13.7] - 2026-12-22

**Objective:** Make `install --dry-run` a real preview: the same document, and the deletion named.

### Fixed

- **A cuDNN an older release merged was deleted by `--force` with no warning at all.** The
  warning read the record and then dropped it when `files` was empty, and `files` only
  arrived in 0.13.0, so every tree merged by an earlier release was silently emptied of its
  cuDNN. `--force` over such a tree now says
  `this also deletes the cuDNN 9.5.1.17 merged into it (recorded by an older release, so the
  file list is unknown)`, and the document reports `removed_addon: "cuDNN 9.5.1.17"`. The
  record is no longer filtered: an empty file list means the extent is unknown, not that
  there is nothing to lose. Measured on a real forced reinstall of 12.6 over a legacy
  merge, which the warning named before the 82.5 MB download and which the tree then lost.

- **`install --dry-run` said nothing about the add-on a real run would delete.** The warning
  was emitted after the dry-run branch had already returned, so the one mode whose purpose
  is deciding printed a clean plan over a tree that was about to lose 1.1 GB of cuDNN. It
  now prints before either branch, on stderr in JSON mode, so the document stays parsable.

- **`install --dry-run --json` and `install --json` were two different documents.** The dry
  run had no `removed_addon` key, so a consumer that read the field from a real install got
  a missing key from a preview. Both paths now serialise one struct with nine fields:
  `dry_run`, `installed`, `version`, `location`, `profile`, `components`, `download_bytes`,
  `download_human`, `removed_addon`.

### Added

- **Unit tests for the two decisions that were wrong**, on the record shape rather than the
  command: a record with no `files` still reports the add-on, a record with two files counts
  them, and no record means no warning.

## [0.13.6] - 2026-12-22

**Objective:** Stop a closed pipe from looking like a crash, without giving up the cleanup that a crash would skip.

### Fixed

- **`cudamgr doctor | head -1` exited 134 and printed a Rust panic.** So did any command
  whose reader stopped early: `list | less` when the user quits, `--json | jq` when the
  filter has its value, `| head` in CI. Rust ignores `SIGPIPE`, so the next `println!` got
  `EPIPE` and the standard library panicked with `failed printing to stdout: Broken pipe`;
  the release binary aborted with `SIGABRT`. A successful command now exits 141, the
  `128 + SIGPIPE` a C tool reports, and says nothing.

  Resetting `SIGPIPE` to its default would have been two lines and wrong: `InstallGuard`
  removes a half-written toolkit by dropping, and a signal death runs no destructors, so a
  closed pipe during `install` would leave the exact tree that guard exists to prevent. The
  process unwinds first, every destructor runs, and only then does `main` translate the
  broken-pipe panic into the exit code.

  The match is on `failed printing to std` **and** a pipe cause, so a full disk still
  reports itself: `doctor > /dev/full` exits 101 with the real message rather than 141 in
  silence.

### Added

- **`src/cli/pipe.rs`** owns the panic hook and the exit code, with unit tests for the
  `.exe` case on Windows (error 232, error 109) and for the full-disk false positive.
- **`tests/broken_pipe_test.rs`** closes the read end of a spawned `doctor` and
  `list --json` and asserts 141 with no panic text.

## [0.13.5] - 2026-12-22

**Objective:** Make a missing home directory one answer instead of two, so no command reads another account's state.

### Fixed

- **`list`, `use`, `status` and `logs` read another home's registry when `HOME` was
  unresolvable.** `state_path()` fell back to `dirs::data_local_dir()`, which on Linux with
  `XDG_DATA_HOME` exported is the *legacy* registry location, so the fallback landed on a file
  full of absolute paths under the real home. `use 12.6 --json` therefore answered
  `ok: true` with `/home/real/.cudamgr/versions/12.6.3` for a process whose `HOME` did not
  exist, while `install` on the same machine correctly refused. A container between `docker
  run` and its first `mkdir` saw the difference. `state_path()` now returns a `Result` and
  every command reports the same error: `Cannot determine your home directory. Set
  CUDAMGR_HOME (or HOME) and retry.` The compatibility cache is the one caller that shrugs,
  because "no root" means "no cache" and therefore "fetch it".

### Changed

- **`docs/kb/invariants.md` gains "One state root, or a clear error"** with the command and
  output that showed the split, and the test that fails on v0.13.4.

## [0.13.4] - 2026-12-22

**Objective:** Make `--json` a promise the whole command set keeps, including a successful install.

### Fixed

- **`cudamgr install --json` printed the install plan and then no document at all.** The plan
  block used a bare `println!`, so on stdout it emitted prose, and the success path never
  emitted the envelope it promised. A real install into an empty home proved it: 267 bytes of
  table, no JSON. The plan lines now go through `OutputFormatter`, which writes to stderr in
  JSON mode, and the success path emits the same shape as `--dry-run` with
  `installed: true`.
- **`cudamgr download --json` printed a prose header on stdout** ahead of the document, so a
  valid run failed to parse. Header and per artifact progress now go to stderr.
- **`cudamgr use --json` printed prose.** It now emits
  `{ version, path, nvcc_present, shell_changed }`. `shell_changed` is always false and is in
  the document on purpose: a child process cannot export into its parent shell, and a script
  reading this cannot be left believing otherwise.

### Added

- **`removed_addon` in the install document.** A forced reinstall deletes the cuDNN merged
  into that tree, and the document names it (`"cuDNN 9.17.1.4"`) instead of leaving a caller
  to notice. Measured on a real forced reinstall.

### Changed

- **`docs/kb/json-schema.md` documents every payload and names no debt.** `env` and `init`
  print shell code by design, the same decision `completions` made, and the page says so
  rather than listing them as unfinished.

## [0.13.3] - 2026-12-22

**Objective:** Make `--json` mean the same thing on the three commands that accepted the flag and printed a table instead.

### Fixed

- **`cudnn list --json`, `tensorrt list --json` and `logs --json` printed prose.** The flag
  is global, so it was accepted everywhere, and the schema page listed these three as not yet
  covered. A CI job asking `cudamgr cudnn list --json | jq` got a parse error, which is the
  failure mode the one-document rule exists to prevent.

  Each now emits a document from the same source as its table:

  ```
  cudnn list     { installed: [..], with_cudnn }
  tensorrt list  { installed: [..], with_tensorrt }
  logs           { path, exists, bytes, lines }
  ```

  Two decisions are load bearing. A toolkit without the add-on appears with a null version
  rather than being omitted, so a gate gets `false` instead of an absent row. And
  `tensorrt list` carries `removable`, because a record written before 0.11.0 has a file
  count but no names, and `files: 0` would claim an install with nothing in it.

  `docs/kb/json-schema.md` documents all three and drops them from the not-yet-covered list.

## [0.13.2] - 2026-12-22

**Objective:** Give TensorRT the same replacement cleanup cuDNN got, so swapping a version stops leaving the old libraries on disk.

### Fixed

- **Replacing a TensorRT version left the previous version's libraries behind.** TensorRT
  puts the version in the file name (`libnvinfer.so.10.13.3`), so a newer merge writes new
  names beside the old ones instead of over them. The record then described only the new
  version, and `tensorrt remove` deletes only what the record names, so the old files stayed
  forever. A successful merge now deletes the previous record's names that it did not write,
  after the commit rather than before, because until then the merge can still roll its own
  copy back.

  This one is pinned by a unit test rather than a measured transcript: exercising it end to
  end means downloading the 4.39 GB wheel twice, once at each version. The cuDNN equivalent,
  same shape and same failure mode, was verified end to end and freed 439 MB of stale files.

## [0.13.1] - 2026-12-22

**Objective:** Stop a forced reinstall from destroying the cuDNN in the tree without saying so.

### Fixed

- **`cudamgr install <version> --force` deleted a merged cuDNN in silence.** Rebuilding a
  tree from scratch is deliberate: extraction only overwrites the files an archive contains,
  so without it a `--full` tree followed by `--minimal --force` keeps the full components
  while claiming to be minimal. The cost is that anything merged in goes with it, and until
  now the only trace was a log line. Measured on a real install: 53 files and 1.1 GB of
  cuDNN disappeared between two lines of normal output.

  The install now reads the target's cuDNN record before planning the download, so the
  warning arrives before the wait:

  ```
  ⚠️  CUDA 13.5.1 is being reinstalled, and this also deletes the cuDNN 9.17.1.4 merged into
      it (53 files). Put it back with: cudamgr cudnn install 9.17 --cuda 13.5.1
  ```

  The interactive question names the loss too, and the command prints a second line after the
  install that says what happened and how to undo it. The suggested restore command uses the
  `X.Y` form because that is what `cudnn install` accepts, and a record holds `9.17.1.4`.

## [0.13.0] - 2026-12-22

**Objective:** Make `cudnn install` reversible, and make replacing one cuDNN version stop leaving the previous one's libraries on disk.

### Added

- **`cudamgr cudnn remove [--cuda <version>] [--dry-run] [--yes]`.** Until now cuDNN could
  be merged into a toolkit and never taken out, while `tensorrt remove` had existed since
  0.11.0. Removal deletes only the paths the merge recorded, so the toolkit's own headers
  and libraries in the same two directories are untouched. A record written before 0.13.0
  names no files and is refused with a message that says so, rather than matched by
  pattern.

  Measured on a real CUDA 13.5.1 install: `--dry-run` reported 53 files and 1.1 GB, the
  removal freed both, the toolkit afterwards still compiled and ran a kernel, and
  `include/cuda.h` and `lib/libcudart.so` were still there.

### Fixed

- **Replacing a cuDNN version left the previous version's libraries behind.** Installing
  9.13 over 9.17 and then removing 9.17 left eight `libcudnn*.so.9.13.1` files, 439 MB, held
  by nothing. The merge now records what it wrote, and a successful merge deletes the paths
  the previous record named that it did not overwrite. Measured after the fix: `Removed 8
  files from the cuDNN 9.13.1.26 it replaced, 439.4 MB freed`, and no `9.13.1` file was
  left.

### Changed

- **`.cudamgr-cudnn.json` gains a `files` list.** It is `#[serde(default)]`, so every record
  written by 0.8.x through 0.12.x still loads and `cudnn list` is unaffected.

## [0.12.2] - 2026-12-22

**Objective:** Make a CUDA 13 install compile, and make the weekly job able to see a manifest split instead of discovering it in a user's first `nvcc`.

### Fixed

- **`cudamgr install 13.5 --minimal` installed a toolkit that could not compile anything.**
  Found by installing into an empty `HOME` and running the kernel rather than reading the
  plan. CUDA 13.0 split three things out of the components that carried them in 12.x, and a
  manifest key that is absent is skipped in silence, so `list`, `verify` and `doctor` all
  reported a healthy install:

  | Needed | 12.x | 13.x | Without it |
  |---|---|---|---|
  | `include/crt/*.h` | `cuda_cudart` | `cuda_crt` | `crt/host_config.h: No such file or directory` |
  | `nvvm/bin/cicc` | `cuda_nvcc` | `libnvvm` | `nvvm/bin/cicc: No such file or directory` |
  | Thrust, CUB, libcu++ | `cuda_cccl` | `cccl` | headers missing, no immediate error |

  Both namings are listed, so one component list covers every release. Measured after the
  fix: the same install compiles and runs a kernel that prints
  `cudamgr compiled and ran on the GPU: 2`.
- **`cuda_driver` is gone from `MINIMAL_COMPONENTS`.** It is not a key in the 11.8.0, 12.6.3
  or 13.5.1 manifest, so it selected nothing while making `docs/kb/invariants.md` describe a
  component that does not exist. The stub `libcuda.so` a build links against ships inside
  `cuda_cudart`, which the page now proves with the archive listing.

### Changed

- **The weekly upstream job installs and compiles on two CUDA releases, not one.** It pinned
  12.6.3, which is exactly why a 13.x component split could ship: no scheduled job ever
  installed a 13.x toolkit. The matrix is 12.6.3 on Ubuntu 22.04 and 13.5.1 on Ubuntu 24.04,
  each image chosen for the GCC band its CUDA accepts, and each row runs the real `nvcc` on
  a real kernel.

### Added

- **`minimal_profile_covers_the_cuda_13_manifest_split`** pins all six component names, so a
  later tidy up cannot trim the list back to the 12.x names and reintroduce this.

## [0.12.1] - 2026-12-22

**Objective:** Remove the last copy of a 2023 crate from the tree, and prove on Windows that the registry write it gates still behaves.

### Changed

- **`winreg` moves from 0.50.0 to 0.56.0, and `windows-sys` loses its oldest copy.**
  `winreg` 0.50.0 was the last dependency still asking for `windows-sys` 0.48.0, published
  in 2023, and it dragged four `windows_*` architecture crates along with it. 0.56.0 asks
  for `>=0.59, <=0.61`, a bounded range that resolves to the 0.61.1 already being compiled.
  The lock drops from 258 packages to 249.

  The one breaking change that touched this code is `RegValue.bytes` becoming
  `Cow<[u8]>`, so `src/config/path.rs` hands over the UTF-16 buffer it built instead of
  owning it in a `Vec`. `set_raw_value` is otherwise identical across the two versions,
  which matters because it decides whether a user's `%VAR%` entries in `PATH` survive a
  write or get flattened into literal directory names.

### Verified

- **The registry write was checked on Windows, not argued about.** This host has no
  Windows and no Wine, so the claim rests on CI: `windows-latest` runs the full suite and
  then `tests/windows-path/run.ps1`, which seeds a `%VAR%` entry in the real user `PATH`,
  writes it back through cudamgr, checks the type came back `REG_EXPAND_SZ`, and restores
  what was there. Both steps passed on this commit before the tag existed.

## [0.12.0] - 2026-12-22

**Objective:** Close the one security advisory carried as an exemption, by removing the crate instead of excusing it, without changing a single byte of what is already on disk.

### Changed

- **`chrono` is gone from the dependency tree, and with it the last advisory exemption.**
  RUSTSEC-2026-0543 says chrono is unmaintained, all versions, no patched release to move
  to. The old `deny.toml` entry argued it only stamped timestamps and never parsed
  untrusted input, which was true and did not help: an abandoned date library in a binary
  people keep installed is a future bug with nobody left to fix it.
  `src/system/timestamp.rs` replaces it with the four things this project used a date
  library for, in about 300 lines with tests. `cargo deny check` now passes with the
  exemption deleted, which is what proves the crate left the tree rather than merely
  stopped being called.

### Added

- **`dirs` moves from 5.0.1 to 7.0.0, reviewed on the source rather than the version
  number.** The dependency diff is 19 lines and behaviourally nothing: the known folder
  call passes a null handle where it used to pass `HANDLE::default()`, which is the same
  null, and the public API is identical when the `pub fn` lists are diffed. It does not
  reduce duplicates, whatever the lock diff suggests. See
  [docs/kb/dependencies.md](docs/kb/dependencies.md) for the open ended `windows-sys`
  requirement this brings along.
- **`docs/kb/dependencies.md` records the dependency policy and the triage order.** What
  `deny.toml` allows and why, how each of the two advisories that reached the tree was
  closed, and the five steps a new advisory goes through, including the rule that decides
  an exemption: name the direction of failure, and "fails closed" is the only acceptable
  answer.

### Fixed

- **Install timestamps sort by when they happened, not by how they are spelled.** A value
  stored as text put `2026-12-21T00:00:00Z` after `2026-12-21T00:00:00.5Z`, because `Z`
  sorts above `.`, so two installs a moment apart compared backwards. The new type keeps
  numbers and renders text, and a test asserts both halves of that difference.

### Compatibility

- **No migration, because the on-disk format did not change.** Registry and record files
  carry RFC 3339 strings and still load: a registry written by 0.11.1 was rewritten by the
  0.12.0 binary and its `install_date` came back byte for byte identical. A stamp in any
  other shape is refused with the offending value quoted in the error, rather than
  defaulted to 1970.

## [0.11.1] - 2026-12-22

**Objective:** The project states how it decides things, and offers itself to a neutral foundation in a draft anyone can check.

### Added

- **`GOVERNANCE.md` says how decisions are made, instead of describing a committee
  that does not exist.** One maintainer, a kernel-style `MAINTAINERS` map, tests as the
  contract, and a written rule for how a second maintainer is added: changes across more
  than one area, a release's worth of review, and the ability to run the signed release
  process. It also records what a donation would and would not change, starting with "the
  licence stays Apache-2.0".
- **`docs/foundation-proposal.md` is the text to send, marked as not sent.** It states
  what the project is with checkable rows (signed releases, mirrors, 300+ tests, a weekly
  job that installs from NVIDIA and compiles a kernel), why ownership by one person is
  the problem a foundation solves, which three foundations are the plausible homes, what
  is donated, and the four concrete asks: CI and release infrastructure, a security
  review, a second maintainer, and trademark stewardship. Nothing has been submitted, and
  the document says so in its first paragraph.

### Fixed

- **`LAUNCH.md` still listed TensorRT, `--json`, proxy support, self-update and mirrors
  as future work.** Every one of them shipped, and a launch page that describes the
  roadmap instead of the product is the kind of document this project has spent releases
  trying not to write. The list is kept as written, with what happened to each item beside
  it, and the three things that are actually left are named: a second maintainer, the
  TensorRT Python bindings, and dropping `chrono` with a migration.
- The proposal scopes the compiler ambition rather than promising it: three conditions
  that must hold first, and the honest smaller thing that exists today,
  `cudamgr verify <version> --compile`, which is not described as a compiler.

## [0.11.0] - 2026-12-22

**Objective:** TensorRT can be removed again, and only the files it wrote are touched.

### Added

- **`cudamgr tensorrt remove [--cuda <version>]` deletes the libraries a previous
  install merged, and nothing else.** TensorRT puts 6.6 GB into a directory it shares
  with the CUDA toolkit, and until now the only way back was `rm lib/libnvinfer*` by
  hand, which is a pattern match against a directory this tool does not own. The record
  written beside the toolkit now lists every file the merge created, and removal deletes
  exactly those: a neighbour file survives, and the record goes last so a partial failure
  can be finished rather than leaving gigabytes nobody can account for.
- **Names in the record are validated before use.** The record is a file on disk, so it
  is input: a name with a separator or a `..` is refused rather than resolved, and a test
  proves nothing outside the library directory can be deleted by editing the record.
- `--dry-run` prints the plan, with a file count and a size, and `--json` gives the same
  numbers as one document.
- `docs/kb/tensorrt.md` gains a Removing it section with the command, the three rules and
  the measured sizes; the README command table lists it.

### Fixed

- **A record written before 0.11.0 cannot be removed, and says so instead of guessing.**
  Those records carry a file count but no names, so the command refuses and names the two
  honest options: reinstall with this version and then remove, or delete the
  `libnvinfer*` files by hand. Matching a pattern would risk a user's own build in a
  directory the toolkit also writes to, which is not a risk worth taking to save a
  download.

## [0.10.1] - 2026-12-22

**Objective:** The numbers a reader is invited to trust are measured ones, and a named release stays named in the command that installs it.

### Added

- **`docs/kb/performance.md` records time and disk, and says which numbers are not
  measured.** A first install is when a person decides whether this tool is fast, and
  until now the only figures in the repository were byte counts from manifests with no
  elapsed time attached. The measured row: `--minimal`, 82.5 MB, 6 components, 45 seconds
  on a link delivering 1.8 MB/s, verification under a second, 549 MB on disk afterwards,
  observed with the 0.10.0 release binary in `ubuntu:24.04` as a non-root user with the
  state directory bind mounted. The two larger profiles are listed as **not measured**,
  with the reason: the link collapsed to 36 KB/s partway through and a stopwatch there
  would have recorded the network rather than the tool.
- The page gives the one command that finishes the table on any machine, and explains the
  three quantities that are easy to confuse: bytes downloaded, disk after extraction, and
  the peak during an install, which is close to three times the download because the
  cache and the staging directory coexist with the finished tree.

### Fixed

- **`update --check --version` told the user to run `cudamgr update --yes`.** On a mirror
  that command goes back to GitHub and defeats the flag that had just been used, so the
  hint now carries the version it was given: `cudamgr update --yes --version v0.10.0`.
  `tests/update/run.sh` grew a case that fails if the hint loses it again.

## [0.10.0] - 2026-12-21

**Objective:** A machine with no route to GitHub updates itself from a mirror, and the signature still decides what runs.

### Added

- **`cudamgr update --version <TAG>` names the release to fetch, and skips the only
  part of the command that has to reach GitHub.** `CUDAMGR_BASE_URL` already moved the
  bytes; what was missing was a way to say which release, so an air-gapped fleet could
  install toolkits from a mirror but never update the tool itself. The flag takes
  `v0.10.0` or `0.10.0`, and `update --check --version` answers offline.
- **The tag is validated before it becomes a URL path.** It arrives from a person or
  from an installer's environment and is joined onto a base URL, so the accepted
  alphabet is exactly what releases use: an optional `v`, then digits, letters, dots and
  hyphens, starting with a digit. A slash, a `..` or a query is refused by name before
  any request. `CUDAMGR_VERSION`, which `install.sh` and the update fixtures already
  used, goes through the same check.
- `docs/kb/self-update.md` gains an Air-gapped updates recipe and two rows in the case
  table; `docs/kb/network.md` records that the update origin is a third mirror surface.
  The README environment table lists `CUDAMGR_VERSION`.

## [0.9.0] - 2026-12-21

**Objective:** A machine with no route to NVIDIA installs the same toolkits from a mirror the operator controls.

### Added

- **`CUDAMGR_MIRROR` and `CUDAMGR_PYPI_MIRROR` replace the two origins this tool
  downloads from.** Air-gapped clusters, regulated sites and classroom labs have no
  route to `developer.download.nvidia.com` or `pypi.nvidia.com`, and a tool that
  cannot be pointed at a local copy is a tool those sites cannot use. The paths under
  each base stay NVIDIA's own, so an `rsync` copy or an Artifactory remote repository
  works as the mirror. Measured against the released binary: with
  `CUDAMGR_MIRROR=https://mirror.invalid`, the request goes to the mirror and the
  failure names that host instead of NVIDIA's.
- **A cleartext mirror is refused, by variable name, before any candidate version is
  tried.** The client already refused cleartext so a redirect cannot downgrade an
  install; what was missing was the refusal pointing at the setting a person can fix.
  Ten identical request failures across ten patch versions were how it used to read.
- `docs/kb/network.md` gains a Mirrors section with the resolution rule, the trust
  note, and the two measured messages. The README environment table lists both
  variables.

## [0.8.1] - 2026-12-21

**Objective:** A failed run leaves a log that can be sent, and `cudamgr logs` prints it instead of saying it is not implemented.

### Added

- **Every run now appends to `~/.cudamgr/logs/cudamgr.log`, and `cudamgr logs`
  reads it.** Until now the only record of a failure was the user's terminal, which
  had usually scrolled, and reproducing a 4 GB install to capture a warning is not a
  reasonable thing to ask. The file is capped at 2 MiB with one rotation, holds the
  same `warn` default as stderr, and duplicates stderr rather than replacing it.
  `cudamgr logs --lines 200` prints the end of it and `--path` names it.
- **`CUDAMGR_HOME` relocates the state root on every platform.** On Unix, `HOME`
  already did; on Windows `dirs::home_dir` reads the profile known folder, which no
  environment variable moves, so a Windows CI job could not sandbox the registry or
  the log and had to write into the runner's real profile. One variable the crate
  reads itself fixes both, and the integration suite now uses it instead of
  `HOME`/`USERPROFILE` gymnastics.
- The log file can never fail a command. If the directory cannot be created or the
  file cannot be opened, the program falls back to stderr and behaves exactly as it
  did before, which a test asserts with a `HOME` whose parent is a file.
- `tensorrt install` now warns when the toolkit has no cuDNN, and names
  `cudamgr cudnn install 9 --cuda <version>`. TensorRT loads cuDNN lazily for some
  layers, so the failure would otherwise arrive as a model error that names neither
  tool. `docs/kb/tensorrt.md` records the check and the reason.

### Fixed

- **`cudamgr logs` was a visible stub that answered "not yet implemented".** It was
  hidden from `--help` and documented in `docs/kb/triage.md` as "do not ask for it".
  It now works, is listed in `--help`, and the triage page asks for its output by
  default. A command that exists and refuses to act is worse than one that is absent.

## [0.8.0] - 2026-12-21

**Objective:** TensorRT runtime libraries install next to a toolkit's own, from the one source that needs no root and no NVIDIA account.

### Added

- **`cudamgr tensorrt install [version] [--cuda <version>]` installs TensorRT from
  NVIDIA's pip index.** TensorRT publishes no redistributable manifest: every
  `compute/tensorrt/redistrib_<x.y.z>.json` 404s and the product directory does not
  exist, so the cuDNN plan cannot be copied. The pip index is a PEP 503 page with a
  published `sha256` per file, which is enough for the same streamed verification
  every CUDA artifact gets. `--dry-run` prints the version, platform tag and
  download size before anything is fetched (11.5.0.63, `manylinux_2_28_x86_64`,
  4.39 GB measured against the live index on 21 December 2026). A real install
  merged 20 library files into CUDA 12.6.3, 6.6 GB in the toolkit, and
  `libnvinfer.so.11` loads with the toolkit's library path and no cuDNN beside it.
- **Version and platform are resolved, not assumed.** No version selects the newest
  published for that CUDA major; `11.5` selects the newest patch in that line. The
  platform tag is resolved per version, because coverage is not uniform: 11.5.0.63
  publishes only `manylinux_2_28_x86_64` and `win_amd64` for `cu12`, while `cu13`
  adds `aarch64`. When several manylinux tags exist the lowest glibc floor wins,
  since a wheel built against older glibc loads on a newer host and the reverse
  does not.
- **A version published for another CUDA major says so.** Asking for 11.0 on CUDA
  11 answers "TensorRT 11.0 is not published for CUDA 11. It is published for CUDA
  12, 13", which costs two index requests and is paid only on failure.
- `cudamgr tensorrt list` reports what each toolkit has from the record written
  beside it, the same rule `cudnn list` follows. The record is written last, and a
  failed merge removes what it copied, so a half-finished install is never reported.
- `docs/kb/tensorrt.md` replaces the "not implemented" page: what was probed, why
  the pip index is the source, which wheel a machine gets and why, and the gap that
  remains. `README.md` gains the command and the runtime-only caveat.

### Fixed

- **A `.whl` was rejected as an unsupported archive format.** Extraction dispatched
  on the suffix and knew only `.zip` and `.tar.xz`. A wheel is a zip, and the
  existing guards (no entry chooses where it lands, 32 GiB extracted-byte budget)
  apply unchanged.
- **The download size printed as `0 B` for a 4.1 GB wheel.** `HEAD` was read through
  `Response::content_length()`, which reports the body a response carries and a
  `HEAD` response carries none. The header is now read directly.

## [0.7.7] - 2026-12-21

**Objective:** A toolkit download inside a minimal container works, and a certificate problem names itself instead of looking like a network outage.

### Fixed

- **Every download failed in an image that ships no certificates, with a message that blamed
  the network.** `ubuntu:24.04` has no `/etc/ssl/certs` until `ca-certificates` is installed,
  so TLS had nothing to verify NVIDIA against and reqwest reported `error sending request`.
  Measured with `--gpus all`, a non-root user and a bind-mounted state directory: the plan
  failed before a byte moved. The client now loads the built-in Mozilla root store alongside
  the operating system store, so NVIDIA's own certificate verifies in an image that carries
  none, while a corporate CA installed in the system store keeps working exactly as before.
  The same command in the same image now prints `Download 82.5 MB across 6 components`, and a
  real `install 12.6 --minimal` followed by `verify 12.6` passes all five checks.

### Added

- A transport failure now also checks whether the machine has a readable certificate bundle
  (the six distribution paths, plus `SSL_CERT_FILE`) and says so when it does not. That is the
  residual case a built-in root store cannot cover: a proxy that re-signs TLS with an internal
  CA. The line stays silent when a bundle exists, because a wrong "install ca-certificates"
  costs more than saying nothing. Unit tests cover a missing file, an empty placeholder and a
  dangling symlink, which is how Alpine ships `/etc/ssl/cert.pem` before its bundle package.
- `webpki-roots` is now an allowed licence (CDLA-Permissive-2.0, Mozilla's root
  list published as data), recorded in `deny.toml` with the reason: it is the trust store
  that makes a container work, and the audit failed before the allowance was written down.
- `docs/kb/network.md` has a Certificates section with the measurement, both root stores, and
  the mount that is needed on Arch and CachyOS hosts, where `/etc/ssl/certs/ca-certificates.crt`
  is a symlink into `/etc/ca-certificates` and mounting only the first directory leaves TLS
  broken the same way.

## [0.7.6] - 2026-12-21

**Objective:** Inside a GPU container, `doctor` sees the driver instead of telling you to install one you already have.

### Fixed

- **Drivers from the 620 series onward were invisible to `doctor` when there was no `modinfo`
  to fall back on.** Those drivers renamed the fields in `nvidia-smi`'s header from
  `Driver Version:` and `CUDA Version:` to `KMD Version:` and `CUDA UMD Version:`. On a host
  the module lookup covered for it; in a container there is no module, so a machine whose GPU
  and driver both worked was told "No NVIDIA driver detected" and advised to install drivers.
  Found by running the released binary in `ubuntu:24.04` with `--gpus all`, which is now a
  fixture. Both headers are parsed, and a header with no version in it still yields nothing
  rather than a guess.

### Added

- `docs/kb/containers.md`: what a container can and cannot see of the driver, the measured
  before and after of this defect, the two flags that decide whether CUDA works, and the one
  thing a container does not fix, which is the image's libc.
- A container section in the first-run page, with the commands that were actually run.
- `tests/docs_commands_test.rs` now also runs `sh -n` over every shell block on that page, so
  a quoting error in an example fails the suite instead of a reader's afternoon.

## [0.7.5] - 2026-12-21

**Objective:** A first run ends with the one command that starts it, naming the newest version the driver can actually run.

### Added

- **`doctor` told you everything about the machine and never what to type.** On a machine
  with a driver and no toolkit, the first Next Step is now
  ``Start here: `cudamgr install 13.5 --minimal`, then `cudamgr verify 13.5 --compile`.``
  The version is the driver's own ceiling, so it cannot be one that fails to load. The step
  is absent when a toolkit is already installed or no driver was found, since neither is a
  first run. Three tests hold those three states; the fourth case, a manifest of a machine
  with a system CUDA and no managed one, is the run this repository makes every day.

## [0.7.4] - 2026-12-21

**Objective:** The first ten minutes are written down and checked against the binary, so a new user is not reading a stale page.

### Added

- [docs/first-run.md](docs/first-run.md): driver check, version choice, install, activation,
  the `verify --compile` proof, per project pins, and a table of the messages that actually
  appear when a host is wrong. Quoted output is from a real run on this machine, including the
  glibc and GCC warnings, not invented.
- `tests/docs_commands_test.rs` keeps it honest: every `cudamgr` command in the page must exist
  in `--help`, every flag must appear in that command's help, and every relative link must
  resolve. It found the page's `--minimal` and `--compile` claims true, and failed on purpose
  when one was changed to a flag the binary does not have.

## [0.7.3] - 2026-12-21

**Objective:** When nvcc refuses the compiler on Windows, cudamgr names the compiler it found and the command that selects one nvcc accepts.

### Changed

- **`verify --compile` on Windows used to say "nvcc failed: ...".** It now reads the `cl`
  banner, parses the build window out of nvcc's own sentence ("build versions 19.20 and
  19.44"), and says to select a toolset inside it with `vcvars64.bat -vcvars_ver=<version>`
  rather than to install an older compiler that is very likely already on the machine.
  Four tests hold the shape, including one that a failure with no known cause keeps nvcc's
  own words instead of inventing a reason.

### Fixed

- The weekly `upstream` job on Windows reports "does a kernel compile here" instead of a
  warning. Measured on 2026-12-21: the default toolset is MSVC 14.52 and nvcc refuses it,
  and `-vcvars_ver=14.44.35207` compiles. The step now tries each installed toolset and
  names the one that worked, so the platform is verified weekly rather than assumed.
- Workflow PowerShell is parsed before it runs. `scripts/extract-pwsh-blocks.sh` pulls every
  `shell: pwsh` block out of the workflows and `tests/pwsh/run.sh` checks that each one
  parses, with a negative case proving the check rejects a scope-qualified variable. It
  caught two instances of that bug in the compile step before either reached a runner.

## [0.7.2] - 2026-12-21

**Objective:** Your PATH keeps its `%VAR%` references after the installer runs, and a test on a real registry proves it.

### Fixed

- **`install.ps1` expanded the `%VAR%` references in your user PATH.** It read the value with
  `[Environment]::GetEnvironmentVariable('Path', 'User')`, which resolves `REG_EXPAND_SZ` and
  returns `C:\Users\you\tools` where the stored value said `%USERPROFILE%\tools`. Writing
  that back turned a reference into a literal path, so it stopped following the profile and
  stopped following any variable a tool had put there. The value is now read raw, with the
  value kind from the same key, and written back unchanged apart from the new directory.
  This is the same class as the 0.2.0 bug that rewrote the value as `REG_SZ`, one layer in.

### Added

- `tests/windows-path/run.ps1`, run by the `windows-latest` CI job against the real registry:
  it seeds a `REG_EXPAND_SZ` PATH holding `%USERPROFILE%`, runs the installer twice, and
  asserts the kind survives, the reference stays literal, the directory is first, and the
  second run does not duplicate it. It restores the value in `finally`. The old mock could
  not have caught the expansion bug, because it returned whatever the shim was told to.
- `CUDAMGR_RELEASE_PUBKEY` for `install.ps1`, which `install.sh` has had since 0.7.0, so a
  Windows fleet that signs its own mirror can name its key. It is also the seam that lets the
  Windows test run with a throwaway key and no network.

## [0.7.1] - 2026-12-21

**Objective:** The Windows installer verifies the release signature by itself, with nothing else installed.

### Fixed

- `install.ps1` checked the signature only when it found `openssl` on `PATH`, and printed a
  warning when it did not. On a clean Windows machine, which is the machine a one line
  install exists for, that meant installing an unverified binary and being told so
  afterwards. The installer now carries an ed25519 verifier written in PowerShell, checked
  against the RFC 8032 vectors and the failures that matter, with a test that fails when the
  copy inside `install.ps1` drifts from the copy under test.
- `install.ps1` gained `CUDAMGR_BASE_URL`, which `install.sh` has had since 0.3.0, so a
  Windows fleet can point at its own mirror. The mirror has to carry `SHA256SUMS.sig` beside
  the assets, because a mirror cannot opt out of verification.

## [0.7.0] - 2026-12-21

**Objective:** A release you can verify without trusting the machine it came from.

### Added

- `SHA256SUMS` is signed, and both installers and `cudamgr update` refuse a release
  whose signature does not verify. The checksum alone only ever proved a file arrived
  whole: it travels with the binary, so a mirror or a compromised host can rewrite both.
  A signature pinned in the repository is the first thing here that answers "who made
  this", which is the question the whole tool rests on, since it downloads and runs
  NVIDIA's toolchain on a machine the user cares about.
- The key is pinned in three places with a test tying each pair together, because a
  signature checked against a key nobody publishes is theatre. `install.ps1` checks it with
  openssl when it can find one (Git for Windows ships it) and says plainly what it could not
  check when it cannot, since .NET has no ed25519. `cudamgr update` verifies on Windows
  either way, because that path is the binary.

## [0.6.23] - 2026-12-21

**Objective:** A self update can come from your own mirror, and whatever it cannot verify it refuses.

### Added

- `cudamgr update` can be pointed at a mirror with `CUDAMGR_BASE_URL` and pinned to a tag
  with `CUDAMGR_VERSION`, with the semantics `install.sh` already uses. Cleartext `http://`
  is refused except on loopback, so a test server or a sidecar works and a network mirror
  does not silently downgrade.
- `tests/update/run.sh` and its CI step: five cases against a local release tree, three of
  them proving a refusal leaves the binary byte for byte identical. A self-updater that
  installs unverified bytes is worse than no self-updater, and until now the refusal was
  covered only by unit tests that never reached the network.

### Changed

- The releases page now shows the changelog entry for the tag, objective first, instead
  of GitHub's generated list of commit subjects. `scripts/release-notes.sh` extracts it
  and the release job refuses to publish without one, so the page a stranger reads and
  the page we wrote cannot drift. `tests/release_objective_test.rs` requires every entry
  to open with a sentence saying what a user can now do.

## [0.6.22] - 2026-12-21

**Objective:** Update in place instead of re-running the installer by hand.

### Added

- `cudamgr update` replaces the binary you are running with the newest release, and
  `cudamgr update --check` asks without downloading anything. Until this, a fix reached
  only the people who remembered the `curl | sh` line and re-ran it: the PowerShell hook
  that did not parse stayed broken for two minor releases precisely because there was no
  path short of re-reading the README.
  The rules are the installer's, because a second code path that verifies differently is a
  second chance to get it wrong: resolve `/releases/latest` by redirect and fall back to
  the API, require a `SHA256SUMS` line whose second field is exactly this asset, and write
  the new file beside the old one before renaming it over, so an interrupted update cannot
  leave a machine with no `cudamgr`.
- Everyone on 0.6.22 or later can stop running the installer by hand. Anyone older still
  needs it once.

## [0.6.21] - 2026-12-21

**Objective:** The PowerShell activation works on the platforms it claims, and a real pwsh proves it.

### Fixed

- `cudamgr init powershell` printed a hook that is not valid PowerShell:
  `'cudamgr' env --shell powershell` is a quoted string followed by a bare word. A profile
  that sourced it printed a parse error on every new session and the hook never ran. It
  needs the call operator, `& 'cudamgr' env ...`. Shipped in this state for two minor
  releases because every assertion on that output looked for substrings, not a parse.
- The PowerShell activation split `PATH` on `;` on every platform. PowerShell follows the
  platform and uses `:` on Linux and macOS, so the first activation merged the user's whole
  `PATH` into one entry. The separator is now decided by the renderer.
- The PowerShell activation assigned `$env:Path`. Environment variable names are case
  sensitive off Windows, so it set a variable nothing reads and the activation did nothing
  there. It uses `$env:PATH`.

### Added

- `tests/pwsh/run.sh`, run by the `shells` CI job on every push: parses both rendered
  PowerShell scripts with a real `pwsh`, executes the activation, and checks that `PATH`
  grew by one entry, kept its existing entries, and does not gain a second copy when
  applied twice. Each of the three bugs above was re-introduced to confirm the harness
  fails on it, by name.

## [0.6.20] - 2026-12-21

**Objective:** A real install from the network is checked every week, and the registry migration stops carrying entries it does not own.

### Added

- `.github/workflows/upstream.yml`: a weekly job that installs a real toolkit from
  NVIDIA's servers, verifies it, and compiles a kernel with the `nvcc` it just
  downloaded. Every other job runs against fixtures, which pass while a redist URL has
  moved or a manifest has changed shape. Measured green on `ubuntu-22.04`: install 11 s,
  550 MB, compile 1 s. It runs on dispatch too (`gh workflow run upstream.yml`).

### Fixed

- The 0.6.19 registry migration carried every entry, including ones whose tree lives
  under a different root. The old file is found through `dirs::data_local_dir()`, which a
  sandbox `HOME` does not move, so on a machine with `$XDG_DATA_HOME` exported a scratch
  home inherited the real registry and `install 12.6.3` answered "already installed at
  /home/you/.cudamgr/versions/12.6.3" for a version that was not in that home. The
  migration now keeps only entries under the root it is migrating into, and clears
  `active_version` if that version was not carried. A file that is not valid JSON is
  still copied byte for byte so the loader can quarantine it.

## [0.6.19] - 2026-12-21

**Objective:** All state lives in one directory, and an existing registry moves there once.

### Changed

- All of CudaMgr's state now lives in one directory, `$HOME/.cudamgr`: the toolkit
  trees, `registry.json`, the compatibility cache, the config and the download cache.
  It used to be three roots that disagreed. The registry followed
  `dirs::data_local_dir()`, which is `$XDG_DATA_HOME` on Linux, `%LOCALAPPDATA%` on
  Windows and `~/Library/Application Support` on macOS, while the trees followed
  `$HOME`. The compatibility cache was hardcoded to `$HOME/.local/share/cudamgr` on
  every non-Windows host, which is a Linux path written on macOS.
  The symptom was not a crash. `HOME=/tmp/x XDG_DATA_HOME=/tmp/y cudamgr install` wrote
  the tree under `/tmp/x` and the record of it under `/tmp/y`, so a CI job that isolated
  one variable got an empty `list` and downloaded the toolkit again, and a user backing
  up `~/.cudamgr` did not back up the file that says what is in it.
- `$XDG_DATA_HOME` is now deliberately ignored, which departs from the XDG base
  directory spec. The trees are multi-gigabyte and have always been in `~/.cudamgr`, so
  following the spec for the small files only would keep the split that caused this.
- An existing registry at the old location is copied to the new one once, on the first
  command that loads it, and the old file is left in place so a rollback still finds it.

### Added

- `tests/state_layout_test.rs`: seeds a registry at the old location and checks the
  upgrade still lists the toolkit, then removes the old file and checks the state-root
  copy is what is read. A second test runs `uninstall` and checks the write lands in the
  state root and never in the data directory. Both fail on the old layout, which is how
  they were verified.

## [0.6.18] - 2026-12-21

**Objective:** You can ask whether a toolkit on disk actually works, including compiling on it.

### Added

- `cudamgr verify <version>` answers a question `list` cannot: is the tree on disk
  usable, or does it merely exist? It runs `nvcc --version`, looks for the header a
  first program includes and for the runtime library, and reports each check with the
  evidence it saw. A truncated extract, a tree half restored from a backup and a
  toolkit unpacked for the wrong platform all look the same to a file listing.
- `cudamgr verify <version> --compile` goes one step further and compiles a small
  kernel, which catches the failure that wastes the most time and that no file check
  can see: a host compiler the toolkit refuses. It needs no GPU, so it is usable in CI.
  The remedy printed is chosen from the check that failed, because "reinstall" is the
  right advice for a damaged tree and the wrong advice for an unsupported `g++`.

## [0.6.17] - 2026-12-21

**Objective:** An installed tree records what installed it, and a candidate can be published without moving latest.

### Added

- A completed install writes `.cudamgr-toolkit.json` into the toolkit tree, recording
  the version, the profile, how many artifacts were extracted and when.
  `list --verbose` reads it and shows the profile, which it could not answer before: a
  tree from a `--minimal` install and one from `--full` were indistinguishable to
  everything except a file count. A tree from an older release says `not recorded`
  rather than guessing. The file is a record, not a lock: an install never fails because
  it could not be written.
- Release candidates: a tag containing `-rc.` is published as a GitHub prerelease, so
  `/releases/latest` keeps resolving to the last stable build while the candidate is
  downloadable by URL. This is the gap named in `docs/kb/process.md`: until now a broken
  release was discovered by users rather than by holding the artifact first.
  `docs/kb/releasing.md` documents the two step flow.

## [0.6.16] - 2026-12-21

**Objective:** A hostile path name can no longer run commands.

### Security

- A path containing a newline could execute commands when a user ran
  `eval "$(cudamgr env)"`, which is the documented way to activate a toolkit. The first
  line of the printed script is a comment carrying the toolkit path, and a comment ends
  at the newline, so a path of `/tmp/evil\nid > /tmp/PWNED\n#` put `id > /tmp/PWNED` on a
  line of its own. Reproduced against the published `0.6.14` binary: sourcing the output
  wrote the output of `id` to a file. Reachable through `HOME` and through an
  `install_path` in `registry.json`, so it is the same threat model as the deletion bug
  fixed in `0.6.15` and not a theoretical one. Fixed in three places: control characters
  in a comment are replaced, the registry rejects an install path containing any, and the
  executable path in the shell hook is quoted instead of being pasted into `$( )` bare
  (a directory with a space broke the hook, a directory with `$(` nested a substitution).

### Added

- `tests/env-safety/run.sh`: five hostile paths (newline, `$( )`, backticks, semicolon,
  quote break) rendered into an activation script, sourced by a real `sh`, with a marker
  file that proves whether anything ran. Verified to fail on the published `0.6.14` and
  pass on this release, and it runs in CI.

## [0.6.15] - 2026-12-21

**Objective:** A corrupted registry entry can no longer delete a directory outside the install tree.

### Security

- A registry entry could make `uninstall` delete a directory outside the install tree.
  The containment check used `Path::starts_with`, which compares components, so an
  `install_path` of `<root>/versions/../../VICTIM` passed it while resolving somewhere
  else entirely. Reproduced against the published `0.6.14` binary: it printed
  "Uninstalled CUDA 12.6.3", exited 0, and the directory was gone. Anything that can
  write `~/.local/share/cudamgr/registry.json` as the user could choose the directory,
  and a corrupted file could do the same by accident. Fixed in two places: the registry
  filter drops any entry whose version is not digits and dots or whose path contains a
  parent component, and `uninstall` refuses to delete through one even if an entry gets
  past the filter. Retested with the same trap: the entry is dropped with a warning,
  the command fails with "not installed", and the directory survives.

### Added

- `tests/adversarial.rs`: randomized and truncation input on the parsers that read
  things this program does not control (NVIDIA's index, `registry.json`, hostile
  version strings). It found the deletion bug above within minutes of first running.

### Added

- `MAINTAINERS` and `scripts/get-maintainer.sh`, adapted from the Linux kernel's
  `MAINTAINERS` and `get_maintainer.pl`: one file that maps every source path to an
  area, an owner, a status and the `docs/kb/` page to read first. The letters are the
  same on purpose, and `get-maintainer.sh <path>` answers the question for a file.
  There is no `L:` mailing list entry, because there is no mailing list.
- `tests/maintainers_test.rs` keeps the map honest: every file under `src/`, `tests/`
  and `scripts/` must belong to an area, every `P:` must exist, every area must name a
  maintainer and a status from the kernel's vocabulary, and no pattern may use a
  Windows separator. It found four uncovered files the first time it ran, which is
  what it is for.
- `docs/kb/process.md`: what was taken from the kernel's process documents and what
  was deliberately left, with the source documents named so a disagreement can be
  checked rather than argued.
- `CONTRIBUTING.md` now states the commit contract in the order the kernel asks for
  (problem, user visible impact, evidence, then the change), including the `Fixes:`
  tag that makes a fix backportable.

## [0.6.14] - 2026-12-21

**Objective:** The last command that deletes anything now takes the lock first.

### Fixed

- `uninstall` takes the toolkit lock before deleting anything. It was the fourth and
  last writer on a versions tree and the only one that removes, so
  `uninstall 12.6.3` running against `install 12.6.3 --force` could delete a tree while
  it was being written. After waiting, uninstall re-reads the registry, because the
  process it waited for may have been another uninstall: that case now reports
  "already uninstalled" and exits 0, where it would previously have failed with
  "version is not installed". `--json` emits `removed: false` there, one valid
  document. Verified with two parallel uninstalls of one version and with `flock`
  holding the lock, in both prose and JSON mode.

## [0.6.13] - 2026-12-21

**Objective:** The cuDNN and download commands wait on the same lock as install.

### Fixed

- `cudnn install` and `download` take the same destination lock that `install` takes
  in `0.6.12`, so the two remaining ways to write into a toolkit tree at the same time
  as something else are closed. cuDNN extracts into the toolkit's own `include/` and
  `lib/`, which `install <same version> --force` rewrites; `download` writes the same
  `<artifact>.part` paths under its output directory. Both were checked by holding the
  lock with `flock` and watching the command wait, rather than by trusting the wiring.
- The waiting line is one sentence for all three commands, "Waiting for another
  cudamgr to finish with <path> (lock <path>)", because it said "installing" for a
  download.

## [0.6.12] - 2026-12-21

**Objective:** Two installs of one version at the same time leave one usable tree.

### Fixed

- Two installs of the same version started at the same time no longer collide. They
  shared one `<artifact>.part` file in the cache and one destination tree, so one of
  them died with `Rename ...cuda_cudart-...tar.xz.part into place: No such file or
  directory (os error 2)` while the other reported success. Reproduced against the
  released `0.6.10` binary; the quiet version of the same race is worse, because two
  extractions into one prefix can leave a tree that exists and is listed but does not
  match the version it claims. Installs now take an exclusive advisory lock on the
  destination (`<versions>/.locks/<version>.lock`) for the whole run, so the second
  one waits, says why, and then succeeds. Different versions take different locks and
  still install in parallel, which was retested.
- Registering a version that is already registered replaced nothing, so a reinstall
  or a second concurrent install left two entries for one toolkit and `list` printed
  the same path twice. `add_version` replaces by version now, and `install` writes the
  entry in one `update` instead of a stale "is it already there" check plus a remove
  and an add. Reproduced with two installs of `12.6.3` started together.
- `list` no longer reports the lock directory as an orphaned CUDA version. It said
  `1 directory under .../versions is not in the registry` on the first run that had
  one, and no CUDA version starts with a dot, so dot directories are skipped as
  metadata.

### Notes

- `std::fs::File::lock` is used directly rather than a new crate: it was stabilised in
  Rust 1.89, this project's MSRV, and maps to `flock` and `LockFileEx`. The kernel
  releases it when the process dies, so a killed install cannot block the next one.

## [0.6.11] - 2026-12-21

**Objective:** Going offline says why, and names the proxy it tried.

### Added

- `list --available` says why it fell back to the built-in version list, and names
  the proxy when one is configured:
  `Version list: built-in registry (offline)`, then `Cause: ...`, then
  `Proxy: http://corp-proxy:3128 from HTTPS_PROXY. If that proxy cannot reach
  NVIDIA, unset it or add developer.download.nvidia.com to NO_PROXY.` The same
  proxy line is printed for transport failures, so a download that dies part way
  through does not end on `error sending request` with no next step. Credentials
  in a proxy URL are never printed, only `(credentials hidden)`.
- `docs/kb/network.md`: what the client does about proxies, certificates and being
  offline, with the proxy behaviour measured against the released binary rather
  than assumed. Two results are worth knowing: `HTTP_PROXY` alone has no effect on
  an https URL, and `NO_PROXY` bypasses as expected. A minimal local `CONNECT`
  proxy logged `CONNECT developer.download.nvidia.com:443` while
  `list --available` reached the live index, so the positive case is covered too.

### Changed

- `DEVELOPER.md` no longer lists "proxy support" and the "Windows PATH registry
  code path" as uncovered. Neither was closed by this release: the proxy claim was
  never checked, and the Wine job has been exercising the `REG_EXPAND_SZ` round
  trip against the shipped `.exe`. A stale gap list costs the same trust as a
  stale test.

## [0.6.10] - 2026-12-21

**Objective:** Concurrent installs cannot interleave, and production code never reaches a shell.

### Fixed

- Two `cudamgr install` runs started at the same time could both succeed and leave
  only one toolkit in the registry, with the other reported as an orphan by `list`.
  Every mutation loaded the registry, changed one entry and wrote the whole file
  back, so whichever run saved last erased the entry the other had just added. The
  registry now re-reads the file inside the mutation (`Registry::update`) and applies
  the change to what is on disk at that moment, so the window shrinks from the length
  of an install to microseconds. Both trees stay installed either way, so this was
  never data loss on disk, only lost bookkeeping. Reproduced before the fix with two
  parallel installs (`11.8` and `12.6`): both exited 0, both directories existed, one
  registry entry survived. With the fix both entries survive, and a unit test
  (`a_stale_handle_does_not_erase_another_entry`) fails on the old semantics.
  This is narrower, not a lock: two writers landing inside the same microsecond
  window can still overwrite each other. `docs/kb/invariants.md` says so explicitly
  so nobody reads "atomic" as "serialised".

- `tests/no_shell_test.rs` failed on `windows-latest` since it was added: its
  allowlist compared `/`-separated paths against a Windows `Path::display()`, so the
  legitimate `cmd /C ver` exemption never matched and the guard flagged it. The
  path is normalised now, with a test that fails on Linux if that regresses. Caught
  only because the run that introduced the guard was never confirmed.

### Changed

- Prose in the README, docs, launch material and code comments no longer uses the
  em dash as punctuation, in line with the project's writing style. Two kinds of
  dash were deliberately kept: the five program-output strings in
  `src/cli/commands.rs` (`Driver: NVIDIA 620.85.02 — supports CUDA up to 13.5` and
  friends), because the launch video and the gallery screenshots already show that
  wording and changing it would make published artefacts disagree with the binary;
  and lines that quote that output, because a quotation has to stay verbatim.
  `docs/audits/` is untouched: those are dated records of specific runs, and
  rewriting them would be editing evidence.

### Added

- `tests/no_shell_test.rs`: production code must not run a command through a shell.
  Written after a security-review email flagged a `bash -c` in
  `src/config/session.rs`, that line is inside `mod tests` and is not in the shipped
  binary, and a hostile `.cuda-version` was tested three ways with no execution
  because the pinned value is only a lookup key. The guard makes the answer to that
  question a test rather than a memory.

## [0.6.9] - 2026-12-20

**Objective:** The Windows runner executes the uninstall test instead of skipping it.

### Fixed

- The `uninstall --json` test added in `0.6.8` failed on `windows-latest`: it aimed
  the registry at a temporary directory with `HOME`/`XDG_DATA_HOME`, but `dirs`
  resolves `data_local_dir` through the known-folder API on Windows and ignores both
  and so the fixture pointed at a registry nobody would read. It is now `#[cfg(unix)]`
  with the reason written down, rather than setting variables that do nothing.
  Windows registry behaviour is covered where it can actually be checked: the Wine
  job, against the shipped `.exe`.

## [0.6.8] - 2026-12-20

**Objective:** The uninstall command answers in JSON on every platform.

### Fixed

- **`uninstall --json` ignored `--json` entirely.** It prompted even with no TTY,
  printed prose, and exited **0** when the prompt was declined, so a script saw a
  successful uninstall while the 550 MB tree was still on disk. It now emits one
  document on both outcomes, and `--json` requires `--yes`, because a machine mode
  has nobody to answer a prompt. Third time this class has appeared (`install
  --dry-run` in 0.5.11, `cudnn install --dry-run` in 0.6.3); the old guard test only
  held argument-free commands, which is why it missed this one, so it now also
  covers `uninstall` with a fake install and asserts the refusal exits non-zero and
  leaves the tree alone.

### Added

- `tests/shells/run.sh` now also checks that the hook fires: with two versions
  installed and a project pinned to the older one, `cd` into it must switch
  `CUDA_HOME` in bash, zsh and fish. Each shell uses a different mechanism
  (`PROMPT_COMMAND`, `add-zsh-hook chpwd`, `--on-variable PWD`), so the unit tests
  cannot cover it. Verified against the released 0.6.7 binary in Alpine:
  `before=11.8.0 after=12.6.3` in all three, 6/6 checks.

## [0.6.7] - 2026-12-20

**Objective:** The fish shell stops duplicating PATH, and every supported shell is tested by that shell.

### Fixed

- **fish accumulated a duplicate `PATH` and `LD_LIBRARY_PATH` entry on every
  `cd`.** `cudamgr env --shell fish` filtered with `string match -v -- '<root>/'`,
  but `string match` takes a *glob*, and a glob with no wildcards matches only the
  whole string, so the pattern removed nothing. bash used `grep -vF`, a substring
  match, and stayed idempotent, which is why this survived: the shell hook runs the
  snippet on every directory change, so a fish user's `PATH` grew for as long as
  they kept working. The pattern is now `'*<root>/*'`. Sourcing the rendered snippet
  twice in real fish 4.8.1 showed `path=1->2 lib=2` before and `path=1->1 lib=1`
  after. The unit test asserted only that `string match -v` appeared, which is how
  it passed while broken; it now asserts the literal pattern.

### Added

- `tests/shells/run.sh` and a CI job that runs it: bash, zsh and fish each apply the
  activation twice and must end with exactly one toolkit entry. Only a real shell
  distinguishes a glob from a substring, which is the whole reason this bug shipped.
- `tests/windows-wine/run.sh` grows two assertions for the `HKCU\Environment\Path`
  rewrite: an expandable value must stay `REG_EXPAND_SZ` with its `%VAR%` entries,
  and a plain `REG_SZ` value must stay plain with a literal `100%done` intact. These
  run the real `winreg` calls against Wine's registry instead of modelling them.

## [0.6.6] - 2026-12-20

**Objective:** The symlink test runs on Windows too.

### Fixed

- The symlink test added in `0.6.5` failed on `windows-latest`: `#[cfg(unix)]` was
  on the `symlink` call but not on the test, so on Windows the link never existed
  and the assertion failed for a reason unrelated to the code. Tests only, no
  behaviour change, but it is why `0.6.5`'s CI was red.

## [0.6.5] - 2026-12-20

**Objective:** A toolkit tree that exists on disk but not in the registry shows up in list.

### Added

- `list` now reports toolkit directories under `~/.cudamgr/versions` that the
  registry does not contain, and names the registry file it read. The registry
  lives at `dirs::data_local_dir()/cudamgr/registry.json`, so it follows
  `XDG_DATA_HOME`: install with one value and later run under another (a
  different shell, cron, `sudo`, or an XDG change) and the tree is still on disk
  while `list` reports nothing. Nothing adopts those directories, that is
  deliberate, so the least it can do is say they exist and where it looked.
  Found while building an ARM cuDNN verification: an exported `XDG_DATA_HOME`
  meant a `HOME=`-only test still read the real registry.

## [0.6.4] - 2026-12-20

**Objective:** The doctor ends in steps a person can take, and a script proves an installed toolkit compiles.

### Fixed

- `doctor`'s "Next Steps" listed confirmations instead of steps. On a healthy
  machine all three visible slots were filled by "GPU … detected", "NVIDIA driver
  … detected", "Sufficient disk space …", "Compatible compiler … detected" and
  "1 existing CUDA installation(s) detected", each repeating a line printed a
  few lines earlier in the summary, so the genuine advice was what got
  truncated to "... and N more". A healthy host now ends with no step list at
  all, because there is nothing to do.

### Added

- `scripts/gpu-smoke.sh` compiles and runs a kernel with an installed toolkit on
  a real GPU, and fails unless the result matches the CPU-computed answer. This
  is what closes the "a real GPU compile" gap in `docs/audits/go-no-go.md`;
  verified with 12.6.3 and 11.8.0 on a GTX 1650. It picks a host compiler the
  toolkit line accepts (CUDA 11.x stops at gcc 11), which is the failure a naive
  `apt-get install g++` in `ubuntu:24.04` produces.

## [0.6.3] - 2026-12-20

**Objective:** The cuDNN plan answers in JSON when asked for JSON.

### Fixed

- `cudamgr cudnn install --dry-run --json` printed the prose plan and ignored
  `--json`, the same mistake `install` made until `0.5.11`. It now emits one
  document with `cudnn_version`, `variant`, `release_date`, `cuda_version`,
  `location`, `archive`, `download_bytes`, `download_human` and `replaces`.
  `replaces` is the one to read before a real run: a second cuDNN install
  overwrites the first inside the same toolkit. Failure keeps one document and
  exit 1. See [docs/kb/json-schema.md](docs/kb/json-schema.md).

### Changed

- `docs/kb/platforms.md` records that the ARM binary's cuDNN *plan* resolves
  `cudnn-linux-aarch64-…` under emulation. The install itself has not been run on
  ARM, so the x86_64-only caveat on the completed path is unchanged rather than
  quietly dropped.

## [0.6.2] - 2026-12-20

**Objective:** A reinstall no longer claims a broken toolkit is already installed, and it clears the old tree first.

### Fixed

- `install` no longer answers "already installed" about a toolkit that cannot
  compile. If the registered tree has lost `bin/nvcc`, an interrupted extract, a
  deleted file, a half-written tree, it now says so and rebuilds instead of
  refusing and leaving `--force` as the only way out. The same `has_nvcc` test
  drives the `[no nvcc]` marker in `list`, so the two views cannot disagree.
- Installing over an existing directory now clears it first. Extraction only
  overwrites the files an archive contains, so `install 12.6 --full` followed by
  `install 12.6 --minimal --force` used to leave the full components on disk
  while reporting the `minimal` profile. A prefix that exists is now one this run
  produced, which is the same promise `InstallGuard` already made for failures.
  Verified by planting a file in `versions/12.6.3/bin/` and installing over it.

### Changed

- `docs/kb/invariants.md` now records both, and corrects an earlier note that
  claimed unregistered directories are adopted at load time. They are not: the
  registry is read from disk and never scanned.

## [0.6.1] - 2026-12-20

**Objective:** The doctor stops reporting no sudo on accounts that have it.

### Fixed

- `doctor` reported `user, no sudo` on accounts that can sudo whenever `$USER`
  was unset, which is every process started by `env -i`, cron, a systemd unit or
  some container runtimes. The group lookup keyed off `$USER` and gave up when it
  was missing instead of asking the kernel who the uid belongs to. It now falls
  back to `getpwuid`, so the answer depends on the account, not on whether the
  caller happened to export the variable. Found while recording the launch video,
  which runs the binary under `env -i` and showed the wrong line on screen.

## [0.6.0] - 2026-12-20

**Objective:** A Jetson or a Grace machine installs from the same tool as everything else.

### Added

- **Linux aarch64.** One static `aarch64-unknown-linux-musl` binary installs
  Jetson and Grace/Hopper toolkits. NVIDIA publishes *two* ARM platform keys and
  they are not interchangeable, for 12.6.3 `cuda_nvcc` is 45.54 MB under
  `linux-aarch64` and 43.94 MB under `linux-sbsa`, so the resolver takes an
  ordered candidate list per component, `["linux-aarch64", "linux-sbsa"]`, the
  same order and fallback `install/cudnn.rs` already used. An unrecognised host
  still gets an empty list rather than a guess.

  Verified end to end on 2026-12-20 under `qemu-aarch64-static`, not by
  inspection: `install 12.6 --minimal` fetched six `*-linux-aarch64-*` archives
  and verified every checksum; the resulting `bin/nvcc` is an ARM aarch64 ELF;
  and that `nvcc`, run in an `ubuntu:24.04` arm64 userland, printed
  `Cuda compilation tools, release 12.6, V12.6.85`. The dry run's
  `download_bytes` of 80784272 is exactly the `linux-aarch64` sum for those six
  components (x86_64 is 86502196, `linux-sbsa` 77956172), which is how the
  platform choice is pinned down rather than assumed.

  The release job builds it in `messense/rust-musl-cross:aarch64-musl`; an
  `gcc-aarch64-linux-gnu` build would link the builder's glibc 2.39 and refuse to
  start on older ARM distros, which is the trap the x86_64 musl build exists to
  avoid. See [docs/kb/platforms.md](docs/kb/platforms.md).

### Fixed

- `install.sh` no longer refuses aarch64, and no longer claims NVIDIA ships
  x86_64 redistributables only, it does not, and the audit had that recorded as
  open item M2. An unsupported architecture now gets a message naming what *is*
  supported, from both the installer and the planner.

## [0.5.11] - 2026-12-20

**Objective:** A dry run answers in JSON when asked for JSON, and cargo binstall can find the archive.

### Fixed

- `cudamgr install <version> --dry-run --json` printed the prose plan and ignored
  `--json`, while the flag's own help says it is accepted after any subcommand.
  A CI job that wanted the plan without the download got a human table to parse.
  It now emits one envelope with `version`, `location`, `profile`, `components`,
  `download_bytes` and `download_human`. The byte count is the one to budget
  against; `download_human` is MiB wearing an MB label (NVIDIA's manifest calls
  the same 86.5 MB). Verified on both paths: a resolvable version emits one
  document and exit 0, an absent one emits one failure document with
  `kind: "install"` and exit 1, prose on stderr.
  See [docs/kb/json-schema.md](docs/kb/json-schema.md).

### Added

- `[package.metadata.binstall]` in `Cargo.toml`, so `cargo binstall cudamgr`
  works once the crate is on crates.io. It is not the default template: our
  release assets are named `cudamgr-<target>.tar.gz` with no version in the
  filename, and Windows needs `pkg-fmt = "zip"`. Verified against the v0.5.10
  release, the template resolves for `musl`, `gnu` and `windows-msvc`, the
  declared `bin-dir` member exists and runs in each archive, and an unsupported
  target 404s rather than silently building from source. The channel is inert
  until publish, which is why the README does not mention it yet; see
  [docs/kb/install-pipeline.md](docs/kb/install-pipeline.md).

## [0.5.10] - 2026-12-20

**Objective:** A .cuda-version naming a version this machine does not have says so, at the moment it is needed.

### Fixed

- A `.cuda-version` naming a version this machine does not have now says so in
  those words, and names the file. It printed `Version not found: CUDA 12.6.3 is
  not installed`, a non-sequitur for the person actually hitting it, a teammate
  who cloned a repo with a committed pin and never had that toolkit. The message
  now names the file, lists what *is* installed, and gives both ways out:
  `cudamgr install <version>`, or remove the file to fall back to whatever
  `cudamgr use` selected. The behaviour is unchanged, a stale pin still fails
  rather than silently compiling against a toolkit the project did not ask for,
  because the shell hook reruns the resolution on every `cd` into the tree, and
  silence there would be worse than noise. See
  [docs/kb/invariants.md](docs/kb/invariants.md).

## [0.5.9] - 2026-12-20

**Objective:** The version you selected is no longer called active, and the first run audit is written down.

### Changed

- `list` marks the version `cudamgr use` picked as `(selected)`, not `(active)`.
  It printed `(active)` for the selection and `(active in PATH)` for the system
  toolkit in the same output, so "active" meant two things at once, usually the
  moment after `install`, when nothing is on `PATH` yet. `current` already called
  it selected. The JSON `active` field keeps its shape; see
  [docs/kb/json-schema.md](docs/kb/json-schema.md) for exactly which question it
  answers in `installed[]` versus `detected[]`.

### Added

- [docs/audits/first-run.md](docs/audits/first-run.md): the install → `doctor` →
  `install` → `use` → `env` path, run against the published release with an empty
  `HOME`, including what it does not cover.

## [0.5.8] - 2026-12-20

**Objective:** The doctor stops reporting failures that are not failures, and its advice matches the system in front of it.

### Fixed

- `doctor` no longer prints `Admin: ❌` on every machine that is not running as
  root. The field means "this process is root", but it read as "you are not
  allowed", which is doubly wrong for a tool that installs entirely under your
  home directory. It now reports one of `root`, `user, can sudo`, or
  `user, no sudo`, from `/etc/group` membership of `wheel`/`sudo`/`admin`, no
  subprocess, so `doctor` still does not spawn `sudo`. With no root needed, the
  ordinary case reads `ℹ️  user, can sudo. CudaMgr installs to your home, no
  root needed`.
- The advice for a too-new GCC is no longer an `apt-get` command shown to
  everyone. On Arch the message was telling people to run `sudo apt-get install
  -y g++-13` on a machine with no `apt-get`, and the obvious Arch equivalent does
  not exist: the official repos ship `gcc` 16.x and no `gcc13` (checked against
  the package API). The sentence now follows the detected package manager,
  measured `apt` command on Debian/Ubuntu, an honest "take it from the AUR or a
  container" on Arch, and a distro-neutral form everywhere else.

## [0.5.7] - 2026-12-20

**Objective:** The Windows exe starts on a machine with no Visual C++ redistributable.

### Fixed

- The Windows `.exe` no longer requires the Visual C++ redistributable. Rust's
  MSVC target links `VCRUNTIME140.dll` dynamically by default, and that file is
  not part of a fresh Windows install, so the program died before printing a
  line with "VCRUNTIME140.dll was not found" on exactly the machine a new user
  has. Every release up to `0.5.6` had this, because nobody had executed the
  `.exe`, it is visible from the artifact's import table without Windows, which
  is how it was found. The release build now links the runtime statically
  (`-C target-feature=+crt-static`) for the Windows target only, and the
  packaging step fails the release if `VCRUNTIME140` comes back.

### Changed

- `docs/kb/platforms.md` no longer claims Windows is "compiled but not executed".
  `CI` runs `cargo test` on `windows-latest` and executes 222 tests there on
  every push; what remains unverified is a person installing the product on a
  machine with a GPU, not the code paths themselves.

## [0.5.6] - 2026-12-20

**Objective:** The doctor reports the glibc of the build you actually installed.

### Fixed

- `doctor` reports glibc on the build `install.sh` actually installs. `0.5.5`
  read it through `gnu_get_libc_version`, which only exists in the glibc build,
  and `install.sh` defaults to the static **musl** build for portability, so the
  field was absent for almost everyone. The musl build now asks the host's `ldd`
  (and treats a "musl libc" banner as "no glibc to report"), so an Ubuntu machine
  gets its glibc whichever binary it runs.

  The distinction that matters is host versus binary: a musl binary on a glibc
  host still compiles CUDA through that host's headers, so it still needs the
  warning. The gnu build keeps using the symbol, which cannot describe a
  different libc than the one it runs on.

## [0.5.5] - 2026-12-20

**Objective:** The doctor refuses to call a system ready to compile when its glibc is too old.

### Added

- `doctor` reports **glibc**, and refuses to call a system ready to build when
  glibc makes that impossible. At glibc 2.41 and newer, CUDA 12.x cannot compile
  anything: its `math_functions.h` and glibc's `bits/mathcalls.h` both declare
  `rsqrt`, `cospif` and `sinpif` and disagree about `noexcept`. No host compiler
  and no flag fixes it - GCC 13, 14 and 15 all fail, and so does `nvcc -ptx`,
  because the host preprocessor runs even for device-only output. Measured
  boundary: 2.39 (`ubuntu:24.04`) compiles, links and runs; 2.41 (`25.04`) fails
  with four of these errors; 2.42 (`25.10`) with six.

  This is a second, separate wall from the too-new-GCC one, and it needs a
  different answer: the compiler can be installed, the libc has to be worked
  around by building in a container. `doctor` now says which one you hit.
  `--json` carries it as `system_info.glibc` (`can_compile_cuda12`), absent off
  glibc rather than `false`, because musl and Windows have no such conflict.

## [0.5.4] - 2026-12-20

**Objective:** The doctor stops recommending a PPA that Ubuntu 24.04 does not need.

### Fixed

- `doctor` no longer tells a user on Ubuntu 24.04 to pass
  `-allow-unsupported-compiler`. That flag silences the version check and then
  fails inside libstdc++ on the `__bf16` type CUDA 12.6 cannot parse, so it
  trades a clear error for a confusing one. The warning now names the recipe that
  works: install `g++-13` and pass `-ccbin g++-13`. Measured by compiling and
  linking one program three ways - GCC 13 succeeds and the binary runs, GCC 14 on
  `ubuntu:24.04` and GCC 15 on `ubuntu:25.10` both stop at `__bf16`. The same
  correction is in `docs/kb/ci.md`, `docs/kb/triage.md` and the action's README,
  because all three repeated it.

## [0.5.3] - 2026-12-20

**Objective:** JSON output is one document again, and a resumed download no longer reports a stale digest.

### Fixed

- `--json` output is one document on stdout again. A command that printed its
  payload and *then* failed printed a second document on top of it, so
  `cudamgr doctor --json | jq .` failed with a parse error instead of reporting
  the system. `doctor` is the command that does this by design: it reports the
  machine and only afterwards returns an error when the verdict is
  `Incompatible`. The payload is now the whole document for that run, it already
  contains `compatibility_status` and the findings behind it, and the non-zero
  exit code plus stderr carry the rest. There is a test asserting that
  concatenating the payload and the error envelope is not valid JSON, so the
  shape cannot come back.
- The CDN-less install path no longer reports a stale checksum after a resumed
  download (see `0.4.0` for the resume itself).

### Changed

- `package.homepage` now points at <https://cudamgr.github.io> rather than
  duplicating `repository`, which is what crates.io displays.

## [0.5.2] - 2026-12-20

**Objective:** Activating a version no longer aborts a shell that runs set -e.

### Fixed

- `eval "$(cudamgr env)"` no longer aborts a shell that has `set -e` and
  `pipefail`. The emitted script filtered `LD_LIBRARY_PATH` through `grep -v`,
  which exits 1 when it removes *every* entry, the state the previous activation
  leaves behind, and under `pipefail` that failed the assignment and killed the
  caller. The first `eval` worked and the second one silently ended the script,
  which is why it survived until a CI job switched toolkits twice. Both the
  pipeline and the script's final status are now guarded.

## [0.5.1] - 2026-12-20

**Objective:** The env file parser that 0.5.0 shipped is fixed, and that is the whole of the patch.

## [0.5.0] - 2026-12-20

**Objective:** A CI system can consume the environment as KEY=value lines.

### Added

- `cudamgr env --shell github`, which prints `KEY=value` lines instead of shell
  code, so `cudamgr env --shell github >> "$GITHUB_ENV"` is the whole CI
  integration. Values are emitted unquoted and unexpanded because that is how a
  runner reads the file, the `bash` dialect's `export X='...'` quoting is wrong
  for it. `PATH` is left out on purpose: GitHub ignores it from `$GITHUB_ENV` and
  provides `$GITHUB_PATH` for directories. `cudamgr init github` refuses with an
  explanation rather than printing a hook that does nothing.

### Fixed

- `env --shell github` no longer starts its output with a `#` comment header.
  GitHub's file-command parser rejects the whole `$GITHUB_ENV` file with
  `Invalid format '...'` when it meets a line that is not `KEY=value`, so the one
  helpful comment made the integration fail completely. Found by running the
  action on a real runner, and now pinned by a test that rejects any line that is
  not `KEY=value`.

## [0.4.0] - 2026-12-20

**Objective:** Machines can read the output: --json, and completions for every shell.

### Added

- `--json` for machine-readable output, on `doctor`, `list` and `current`. One
  JSON document on stdout and nothing else; progress lines, spinners and traces
  move to stderr, so `cudamgr doctor --json | jq -e '.ok'` never chokes on a
  stray `✅`. A failed run keeps the same envelope with `ok: false` and an
  `error.kind` token, and the exit code is unchanged. The flag is a clap global,
  so it parses before or after the subcommand, and `CUDAMGR_JSON=1` turns it on
  for a whole CI job. Envelope versioned by `schema_version`, documented in
  [docs/kb/json-schema.md](docs/kb/json-schema.md). The payload is the same
  `SystemReport` the text view prints, so the two cannot drift apart.

- `cudamgr completions <shell>` for bash, zsh, fish, PowerShell and elvish.
  Completes subcommands, flags and fixed-value arguments. A closed pipe exits 0
  quietly instead of panicking, so `cudamgr completions bash | head` behaves.

### Fixed

- Windows: five defects from the audit, each with a test proven to fail before the
  fix. An install no longer aborts on a read-only file and then deletes the
  partial prefix. `clear_existing` retries with backoff and clears the attribute
  (W-10). CUDA discovery reads `CUDA_PATH_V<x>_<y>` and the
  `GPU Computing Toolkit\CUDA` registry key, so a toolkit installed outside
  `%ProgramFiles%` is found (W-20). The `NVTweak` fallback no longer reports the
  four-part kernel version where a CUDA ceiling is expected, so `doctor` answers
  "no driver" instead of inventing one (W-21). A card above 4 GiB no longer
  reports ~4095 MB, because `AdapterRAM` is a `uint32` and its two wrapping
  values are now read as unknown (W-22). `cudamgr use` and `cudamgr doctor` no
  longer contradict each other about PATH: both read the registry and the running
  shell through one function, which also stops one non-UTF-8 entry from making the
  whole PATH look empty (W-24).

## [0.3.0] - 2026-12-19

**Objective:** A download that dies can resume, and doctor stops trusting a driver table compiled into the binary.

### Added

- Resumable downloads. A transfer streams into `<destination>.part` and only
  renames into place once the SHA256 matches, so a file at the final path is
  always complete. A dropped transfer resumes with a `Range` request, and the
  digest is computed across the existing prefix plus the new bytes so it still
  covers the whole artifact exactly once. Transient failures retry three times
  with backoff; a checksum mismatch deletes both files. Verified by killing a real
  710 MB download at 205 MB and resuming it to a checksum that matches NVIDIA's.

### Fixed

- `doctor` reports the current driver table. The compile-time fallback was a
  hand-copied duplicate of `data/compatibility.json`, so refreshing the JSON
  changed nothing: the binary kept reporting data from 2026-02-21 and hedged a
  620 driver at "13.1 or newer". The table is now `include_str!` of the JSON, and
  the data is derived from NVIDIA's release-notes tables, which added 620/13.5,
  615/13.4, 610/13.3 and 595/13.2.

## [0.2.0] - 2026-12-19

**Objective:** The release that survives a real Windows machine and an old glibc, with resumable downloads and a landing page.

### Fixed

- Downloads are no longer capped at 60 seconds. `reqwest`'s `.timeout()` is a
  deadline for the entire request, not an idle read timeout, so any artifact that
  took longer than a minute failed mid-stream with `error decoding response body`.
  A 700 MB cuDNN archive died at roughly 60%; a 3.3 GB `--full` install could
  never have finished on any connection. Now `.read_timeout()`, which is what the
  code always claimed.
- Verification no longer re-reads every artifact. The digest computed while
  streaming is compared directly, so a `--full` install does not read 3.3 GB
  twice.
- Windows: the PowerShell activation path works. `cudamgr env --shell powershell
  | Invoke-Expression` could never have applied an environment, because the
  emitted assignment spanned five lines and `Invoke-Expression` receives one
  string per line. The payload is now complete statements only.
- Windows: the stale `PATH` filter matched nothing, so `$env:Path` grew on every
  activation and every `cd`. The pattern is now a properly escaped PowerShell
  wildcard, and it also removes forward-slash entries written by earlier builds.
- Windows: the shell hook redirected stderr to `2>/dev/null`, which PowerShell
  reads as a file name, so the hook errored on every directory change.
- Windows: `install.ps1` rewrote the user `PATH` as `REG_SZ`, silently freezing
  every `%VAR%` entry in an expandable `PATH`. The value kind is preserved.
- Windows: `install.ps1` now sets TLS 1.2 before its first network call, and the
  documented one-liner carries `-UseBasicParsing` so it works on Server Core.
- Linux: `install.sh` installs the static musl build by default. The gnu build
  needs glibc 2.39 and `liblzma`, so it refused to start on Ubuntu 22.04, Debian
  12 and RHEL 9. `CUDAMGR_LIBC=gnu` still selects the native build.
- `install.sh` resolves the latest release from the `/releases/latest` redirect
  instead of the rate-limited API, with the API kept as a fallback.

### Added

- `cudamgr cudnn install <version> --cuda <version>` and `cudamgr cudnn list`.
  cuDNN is published outside the CUDA manifest with its own SHA256-signed
  archives; CudaMgr resolves it, picks the build matching the toolkit's CUDA
  major, verifies the digest and merges it into the toolkit's `include/` and
  `lib/` so the activation you already use finds it. Verified against the real
  702.8 MB archive: a program compiled against the installed headers and linked
  against the installed libraries reports `cudnn runtime version: 90501`.
- A landing page at <https://cudamgr.github.io>, and a 20-second recording of a
  real session in `assets/demo/`.
- `docs/kb/`, a maintainer knowledge base: the module map, the install pipeline,
  and the invariants each with the bug that produced it.
- `docs/audits/`, holding the Windows audit (25 findings) and the v0.1.1 release
  verification.

### Changed

- Releases are published rather than drafted. `install.sh` resolves
  `/releases/latest`, so a draft release leaves every installer on the previous
  build - which is how v0.1.1 sat unpublished behind its own install fix.

## [0.1.1]

**Objective:** Installing a toolkit no longer aborts with Permission denied under concurrency.

### Fixed

- Installing a toolkit no longer aborts with `Permission denied` when two
  component archives contain the same file. NVIDIA ships `LICENSE` as mode
  `0444`, and an owner cannot reopen a read-only file for writing, so the second
  component failed halfway through. Files are now replaced rather than
  overwritten in place, which fixes `cudamgr install 11.8` and every other
  version whose components share a path.
- A failed install now removes the partially extracted toolkit instead of
  leaving it on disk, so a retry starts from a clean target and a broken tree is
  never mistaken for an installed version.

## [0.1.0]

**Objective:** First public release: install, pin and switch CUDA toolkits without root.

### Added

- `cudamgr install` downloads NVIDIA's official CUDA redistributables, verifies
  every artifact against the SHA256 published in the redist manifest, and
  extracts them under `~/.cudamgr/versions`.
- `cudamgr env` prints shell code that activates a version, for bash, zsh, fish
  and PowerShell. It sets `CUDA_HOME`, `CUDA_PATH`, `PATH` and
  `LD_LIBRARY_PATH`, and removes previously activated versions so they cannot
  stack.
- `cudamgr pin` writes a `.cuda-version` file, and `cudamgr init` prints a shell
  hook that applies it automatically on `cd`, per-project toolkits, like
  `.nvmrc`.
- `cudamgr current` reports the active version, why it was selected, and whether
  `nvcc` is reachable.
- `cudamgr list --available` lists installable versions from the compatibility
  registry; `cudamgr list --verbose` shows size and path per install.
- Install profiles: `--minimal` (compiler, runtime, headers), the default
  toolkit profile (plus core maths libraries), and `--full`. GPU driver
  libraries, Nsight, docs and demo suites are never installed into a user
  prefix.
- `install --dry-run` prints the plan, version, location, profile, download
  size, without downloading anything, and `install` confirms before starting a
  large download and refuses when the target filesystem is too small.
- `cudamgr doctor` reports GPU, driver, compiler, storage and the newest CUDA
  version your driver supports, with a suggested fix rather than a bare failure.
- `cudamgr uninstall` removes a version, refusing to delete anything outside the
  install directory.

### Security

- `cudamgr` builds against rustls, so it needs no system OpenSSL and cannot be
  broken by an OpenSSL version the TLS binding does not support.
- Archive extraction rejects absolute paths, `..` components and symlink
  entries, and enforces a ceiling on extracted bytes.
- HTTP is HTTPS-only, with connect and read timeouts and a bounded redirect
  policy; a redirect may not downgrade to plain HTTP.
- Partial downloads are deleted on failure, and state files are written
  atomically so an interrupted run cannot corrupt the registry.

### Known limitations

- x86_64 only. NVIDIA's redistributables are resolved for `x86_64`; other
  architectures are refused with a clear message instead of downloading
  binaries that cannot run.
- macOS is not supported; NVIDIA stopped shipping a modern CUDA toolkit for it
  after 10.2.
- `cudamgr download` does not resume an interrupted transfer.
- No cuDNN or TensorRT installation yet.

[Unreleased]: https://github.com/cudamgr/cudamgr/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/cudamgr/cudamgr/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/cudamgr/cudamgr/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/cudamgr/cudamgr/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/cudamgr/cudamgr/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/cudamgr/cudamgr/releases/tag/v0.1.0
