# Roadmap

What shipped, what it proved, and what is next. Two rules hold this file together, and
both are enforced by `tests/roadmap_test.rs` rather than by memory:

1. **Every release has one objective**, written before the work starts and tested after
   it lands. The sentence is the first line of every `CHANGELOG.md` entry, and
   `tests/release_objective_test.rs` refuses an entry without one.
2. **This file may not describe a release that already shipped as if it were ahead.** The
   current crate version must appear in the shipped table, and the planned table may only
   name versions above it.

A plan that drifts from the code is worse than no plan: it tells a reader the project is
doing something it is not. So the tables are short, the objectives are the same sentences
the changelog uses, and where a row says "measured", the command is in the repository.

## Shipped

The ten releases below are one arc: three commands a person runs when something is wrong
(`doctor`, `verify`, `current`) had been answering questions about the *host* while the
*card* and the *selection* were the things going wrong.

| Version | Objective | What proved it |
|---|---|---|
| 0.24.0 | Stop `doctor` calling a working compiler too new: judge every GCC against the CUDA line this driver can run | `tests/compiler_line_test.rs`, measured on GCC 16.2.1 with 13.5.1 and 12.6.3 |
| 0.25.0 | Keep the list of installable versions when the network goes away instead of swapping it for a frozen table | `tests/offline_test.rs`, `available_source: nvidia-index-cache` in `--json` |
| 0.26.0 | Put a number on the shell hook: one `cd` measured against a budget, in bash, zsh and fish | `tests/shells/run.sh` (25 ms budget, 5.9 ms measured), `tests/pwsh/run.sh` |
| 0.27.0 | Stop handing a shell a toolkit the disk says is gone | `tests/ghost_toolkit_test.rs`, six shadow states |
| 0.28.0 | Make `doctor` and `current` stop recommending the command 0.27.0 made refuse | `tests/shadow_test.rs`, `status_accounting_for_selection` |
| 0.29.0 | Make a bug report safe to paste in public | `tests/bugreport_test.rs`, redaction tests with digests preserved |
| 0.30.0 | Make `verify --compile` prove the toolkit against the card that is here, and stop blaming the host compiler for an architecture nvcc has never heard of | `tests/verify_arch_test.rs`, measured on 13.5.1 and 11.8.0 |
| 0.31.0 | Answer "can this toolkit build for my card at all" from the toolkit's own list | `tests/verify_arch_test.rs`, `nvcc --list-gpu-arch` on both toolkits |
| 0.32.0 | Stop calling a GPU that cannot be named a GPU that is not there | `tests/verify_arch_test.rs`, a fake `lspci` without `nvidia-smi` |
| 0.33.0 | Let `doctor` say whether the selected toolkit fits the card, without compiling anything | `tests/doctor_toolkit_test.rs`, a fake Blackwell card and 11.8.0 |
| 0.34.0 | Make the roadmap a fact a test holds, so the plan cannot drift from the crate | `tests/roadmap_test.rs`, checked by breaking both tables on purpose |
| 0.35.0 | Let one command answer "is every toolkit on this machine still good" | `tests/verify_all_test.rs`, a registry of two fakes, one of them failing |
| 0.36.0 | Turn the `doctor` warning about a card the selected toolkit cannot build for into the command that fixes it | `tests/doctor_toolkit_test.rs`, a fake Blackwell card with 11.8.0 selected and 13.5.1 installed |
| 0.37.0 | Put the facts a maintainer reads first at the top of a bug report, instead of 200 lines into an embedded document | `tests/bugreport_test.rs` and the `at_a_glance` unit tests, including what a missing value does |
| 0.38.0 | Answer a Windows first run with the prompt that has a compiler, instead of calling a healthy toolkit damaged | the `no_host_compiler` unit tests and `tests/verify_arch_test.rs`, over nvcc's own message |
| 0.39.0 | Turn a pasted `nvcc` error into a cause and a fix, instead of a trip through the knowledge base | `tests/explain_test.rs`, six tests over the three known shapes, a file, stdin and an empty message |
| 0.40.0 | Run the health check against NVIDIA's own toolkit on every upstream run | `upstream.yml` runs `verify --all` on Linux and Windows, and a dispatch run is green |
| 0.41.0 | Answer the card-versus-toolkit question when toolkits are installed and nothing is selected | `tests/doctor_toolkit_test.rs`, two sandboxes with no active version |
| 0.42.0 | Prove the card-versus-toolkit answer where the compiler is `nvcc.exe` | `tests/doctor_stub_test.rs` compiles its fakes with `rustc` and runs on `windows-latest` |
| 0.43.0 | Give `explain` the MSVC answer with the toolset window in it, instead of "select an older compiler" | `tests/explain_test.rs`, over the sentence quoted in `toolchain-compatibility.md`, with the window from nvcc in `--json` |
| 0.44.0 | Answer the card question for a toolkit the registry does not own, which is what most `apt` and NVIDIA-runfile users have | `tests/doctor_stub_test.rs`, an empty registry and a stub `nvcc` on `PATH`: `managed: false`, the version, and the card |
| 0.45.0 | Say why `verify --all` skips a detected system toolkit, instead of leaving it out as if it passed | `tests/verify_all_test.rs`, a registry plus a `CUDA_HOME` tree: `skipped[]` with the reason, and the empty-registry error naming it |
| 0.46.0 | Hold `docs/kb/json-schema.md` to the documents the binary actually prints | `tests/json_schema_test.rs`: seven commands checked from the page's own shapes, and it fails when a fabricated field is added |
| 0.47.0 | Let `explain` and `verify` name the same failure the same way when the message is about a toolkit's own files, not a compiler | `the_two_commands_read_every_quoted_message_the_same_way`, over the four messages `toolchain-compatibility.md` quotes |
| 0.48.0 | Make `doctor` say what a wrong `CUDA_HOME` costs, instead of leaving the variable to be discovered by a failing build | `a_cuda_home_that_is_not_a_toolkit_is_named_with_the_one_to_use`, in `tests/cli_integration_test.rs` |
| 0.49.0 | Let `cudamgr env --json` be read by a script, so a CI job stops parsing a shell fragment | `env_answers_scripts_with_json_and_shells_with_a_fragment`, including the variable-only case |
| 0.50.0 | Answer "which toolkit will this shell get" for a directory passed as an argument, without a `cd` | `current_answers_for_a_directory_without_changing_into_it`, over a pin two levels up and an unpinned sibling |
| 0.51.0 | Health-check the toolkit the registry does not own, which is what an `apt` or NVIDIA-runfile user has | `a_system_toolkit_is_checked_when_it_is_asked_for` and `a_machine_with_only_a_distro_toolkit_can_be_checked`, with the default still skipping |
| 0.52.0 | Explain the linker error a hand-written compile line produces, instead of leaving `undefined reference to cudaMalloc` unexplained | `a_missing_runtime_gets_the_link_line_answer` and the MSVC case, over a real `nvcc -c` object linked by gcc |
| 0.53.0 | Give the sentences the binary prints one house style, with no em dash, so the output reads the same on a terminal, in a bug report and on the site | `the_sentences_the_binary_prints_carry_no_dashes`, which fails when one is put back |
| 0.54.0 | Hold the landing page's version labels to the crate, so the site cannot describe an older build than the one that ships | `the_landing_page_names_the_series_that_ships`, which fails on a page that still says 0.53 while the crate is 0.54.0 |
| 0.55.0 | Explain the runtime mismatch a program hits after a driver change, instead of leaving `CUDA driver version is insufficient for CUDA runtime version` unexplained | `a_driver_that_is_too_old_gets_the_ceiling` and `a_driver_that_cannot_be_read_is_not_guessed_at`, both proved against a real ceiling |
| 0.56.0 | Explain `cannot find -lcudart` as a search path problem, instead of leaving it unclassified next to the missing-runtime answer | `a_library_that_cannot_be_found_asks_for_a_search_path` and `the_msvc_missing_library_reads_the_same`, over the line ld actually printed |
| 0.57.0 | Mark in `list` which installed toolkits the driver on this machine can actually run, so the answer does not need a second command | `a_toolkit_the_driver_cannot_run_says_so` and `no_driver_means_no_claim`, against a stub `nvidia-smi` with a known ceiling |
| 0.58.0 | Hold the README's command table to the subcommands the binary has | `every_subcommand_has_a_row` and `every_row_names_a_subcommand_that_exists`, both proved by editing the table |
| 0.59.0 | Answer a whole build log instead of one message: name each failure it recognises, with the line it came from, and quote the rest | `a_log_with_two_failures_names_both_by_line`, over a log with an architecture refusal on line 3 and an undefined reference on line 8 |
| 0.60.0 | Have `doctor` say which toolkit on this machine the driver cannot run, so an `apt` user gets that answer without `verify --all --include-system` | `a_detected_toolkit_the_driver_cannot_run_says_so` and `the_note_is_earned_twice`, against a stub `nvidia-smi` |
| 0.61.0 | Warn at the moment of selection, when the version a person has just picked cannot run on this machine's driver | `selecting_a_version_the_driver_cannot_run_says_so` and `an_unreadable_driver_makes_no_claim`, against a stub `nvidia-smi` |
| 0.62.0 | Stop `gc` from deleting a partial download that a resume would have used, and say how much it would have saved | `yes_removes_the_orphans_and_keeps_the_registered_tree`, which now asserts the partial survives and `--include-partials` takes it |
| 0.63.0 | Say why a version has no build for this platform, instead of answering a Grace or Jetson user with "No redist manifest found" | `tests/platform_gap_test.rs`, and a cached manifest through `install` against an unreachable mirror: `linux-x86_64` named as the key looked for, `linux-sbsa` named as the one it lists |
| 0.64.0 | Let `gc` see the archives a finished install leaves beside the tree, and take them only when asked | `tests/gc_archives_test.rs`, seven tests: reported and kept by default, taken by `--include-archives`, and kept when the tree has no marker |
| 0.65.0 | Explain a missing CUDA header as an include path problem, instead of answering that the message is not recognised | `tests/explain_headers_test.rs`, six tests, plus the measured `g++` line on CUDA 13.5.1 and the `-I` that fixes it |
| 0.66.0 | Have `doctor` say how much disk each installed toolkit takes, and how much of it is archives `gc` could reclaim | `tests/doctor_space_test.rs`: a registered tree the scan never finds, a size the registry gets wrong, and a marked archive set |
| 0.67.0 | Let `doctor --json` carry each toolkit's disk use and the reclaimable archives, so a script does not parse the summary | `tests/doctor_json_space_test.rs`, three tests: both sizes in the document, the zero a markerless install leaves, and one size in both views |
| 0.68.0 | Show each installed toolkit's size in `list`, measured on disk, so the three commands that report a tree size agree | `tests/list_size_test.rs`, three tests over a registry `size_bytes` that is wrong |
| 0.69.0 | Measure a tree with one walk that never follows a symlink, so a `lib64 -> .` layout cannot hang `doctor` and a `lib64 -> targets/...` cannot double the number | `tests/size_walk_test.rs`, three Unix fixtures, plus `/opt/cuda` reading 17.5 GB before and 6.0 GB after against `du -sb`'s 6.39 GB |
| 0.70.0 | Have `gc` name the toolkits it is not reclaiming and why, so a machine short of space gets a list instead of a total | `tests/gc_kept_trees_test.rs`: a tree with a marker, one without, and an orphan that does go, with `registered` in `--json` |
| 0.71.0 | Have `doctor` count the partial downloads in its `Reclaimable:` line, so its number and `gc`'s cannot disagree | `tests/doctor_reclaimable_total_test.rs`: both kinds named, both commands printing the same two numbers, and the flag-only case |
| 0.72.0 | Have `uninstall` say how much disk it freed, measured before the tree goes, so the number cannot be the registry's stale record | `tests/uninstall_freed_test.rs`: a registry `size_bytes` of 1 and a tree of 2 MiB, with the sentence and the ghost case |
| 0.73.0 | Stop the arch fixtures from executing a file another thread may still be holding open, so the suite stops failing once in twenty parallel runs | `the_fake_nvcc_is_never_a_file_this_process_writes`, plus 25 consecutive green `cargo test --lib` runs against the one-in-twenty red measured before |
| 0.74.0 | Have `doctor --verbose` list the same toolkits, with the same units, as the summary, so one machine is not described two ways | `tests/doctor_verbose_parity_test.rs`: two registered trees of known size, both named in the verbose report with their megabytes, the summary rows equal to the verbose rows as text, and one reclaimable sentence in both views |
| 0.75.0 | Print the free space `doctor` measured in the unit it measured, so a nearly full disk is not `0 GB available` | `tests/doctor_storage_unit_test.rs`, three tests: 900 MB of free space stays 900 MB, an older cache still renders its gigabytes, and the document carries the bytes |
| 0.76.0 | Say which volume the free-space figure describes, so a reader whose `~/.cudamgr` is on a second disk is not told the wrong one | `tests/doctor_storage_volume_test.rs`, three tests: the probe's `install_path` is the state root, the line reads `available for ~/.cudamgr`, and both views print one sentence |
| 0.77.0 | Refuse an install for the space it actually needs, compared as bytes, so a volume with room is not refused for rounding | `tests/install_space_test.rs`, four tests: 2.5 GiB free holds 2.1 GiB needed, 2 GiB does not, 900 MB holds 664 MB, and an unmeasured volume never blocks |
| 0.78.0 | Stop `doctor` calling a machine incompatible for having less than six gigabytes free when it is not installing anything | `tests/doctor_space_status_test.rs`, two tests: 2 GB free is a warning that names the figure and the volume, and a roomy volume is not warned about |
| 0.79.0 | Have `install --dry-run` answer whether the install fits, from the measurement the refusal reads, so the one command run before a multi-gigabyte download can say yes or no | `tests/install_fit_test.rs`, four tests: the `Space` line with the volume and the tripled requirement, nothing written, a plan that cannot fit saying it would be refused, and the document carrying `fits`/`needed_bytes`/`available_bytes` |
| 0.80.0 | Cache the cuDNN manifest the way the CUDA one is cached, so an add-on install and its preview work with no network | `tests/cudnn_offline_test.rs`, two tests: a seeded cache answers with `CUDAMGR_MIRROR=https://mirror.invalid`, and an empty cache is still an error that names the manifest |
| 0.81.0 | Have the cuDNN preview answer whether the download fits, from the measurement its refusal reads, now that its manifest can be read offline | `tests/addon_fit_test.rs`, three tests: an archive that fits names the volume and `900.0 MB`, a 2 TB archive says it would be refused, and the document carries `fits`/`needed_bytes`/`available_bytes` |
| 0.82.0 | Cache the TensorRT wheel index the way the CUDA and cuDNN manifests are cached, so a TensorRT install and its preview work with no network | `tests/tensorrt_offline_test.rs`, three tests: a seeded page answers `11.5.0.63` first, an empty cache is an error naming the index and its URL, and an unreachable mirror is not reported as an empty index |
| 0.83.0 | Have the TensorRT preview answer whether the wheel fits, from the measurement its refusal reads, now that its index can be read offline | `tests/tensorrt_fit_test.rs`, three tests: a remembered 300 MiB wheel fits with `900.0 MB` named, a 2 TiB one says it would be refused, and the document carries the three fields |
| 0.83.1 | Stop the fit tests from assuming the home directory is the one they set, so Windows runs the same assertions as Linux | `tests/install_fit_test.rs`, `tests/addon_fit_test.rs`, `tests/tensorrt_fit_test.rs` and `tests/doctor_storage_volume_test.rs` asserting the figure and the volume, and a green `CI` run on the commit |
| 0.84.0 | Have `gc` account for the cache directory: the manifests, indexes and remembered sizes it could drop, so the one directory nobody looks at is not the one that grows forever | `tests/gc_cache_test.rs`, four tests: every cached file named with its size and kept by default, `--yes` alone keeping them, `--include-caches` taking 100 KiB and saying so, and the flag refused without `--yes` |
| 0.85.0 | Have `doctor` name the cache the same way `gc` does, so the two commands that report reclaimable bytes keep agreeing after 0.84.0 | `tests/doctor_cache_test.rs`, four tests: 100.0 KB named in the summary with `--include-caches`, the same sentence in both views, `cache_bytes` equal to the sum of `gc`'s items, and no sentence on a machine with no cache |
| 0.86.0 | Group the cache lines in `gc` by kind, so a machine with a year of cached manifests gets one line with a total instead of a wall of them | `tests/gc_cache_grouped_test.rs`, three tests: six manifests as one line with `60.0 KB`, `--include-caches` still taking all eight files, and `cache_groups` adding up to `caches[]` |
| 0.86.1 | Stop the cache grouping from reading only the Linux separator, so a Windows machine groups its manifests instead of calling them `other` | `the_cache_kind_reads_both_path_separators` in `src/cli/tests.rs`, which feeds a Windows-shaped name on any host, and a green Windows job |
| 0.86.2 | Stop three tests from racing over state they share with the rest of the process, so the same commit stops passing and failing on alternating runs | `stub()` in `tests/doctor_stub_test.rs` compiling under a process-wide lock, both stubs built in `Sandbox::new` so neither test depends on the other, five green runs of that file where it failed three in a row before, the six signature tests taking `KEY_LOCK`, and five consecutive green `cargo test --lib` runs |
| 0.87.0 | Answer the card question for every toolkit `doctor` lists, which is what `verify --all` tells a user it does, instead of for one of them | `tests/doctor_all_cards_test.rs`: two registered toolkits whose stub `nvcc` lists end at `compute_120` and `compute_90` on an `sm_120` card, `card_supported` true and false on the two rows, the same two notes in `doctor` and `doctor --verbose`, and the unchanged single answer in `toolkit_arch` |
| 0.88.0 | Warn at selection time when the toolkit `use` just picked cannot build for the card in this machine, because today that surfaces as a compiler error in someone else's project | `tests/use_card_warning_test.rs`: `use` on the `compute_90`-only tree against an `sm_120` card prints the card and points at `cudamgr doctor`, `use` on the tree that supports it prints neither, and the registry shows the selection happened in both cases |
| 0.89.0 | Keep the archive of the toolkit in use, because that one file is how a machine with no network reinstalls the tree it is actually running | `tests/gc_selected_archive_test.rs`: the selected tree's archive stays and is named with the reason, another tree's archive is still taken, `doctor` reports one reclaimable archive instead of two, and the text view names the kept file |
| 0.90.0 | Explain the archive `gc` keeps, because a smaller total with no explanation reads like a file the command missed | `tests/gc_selected_archive_test.rs`: the `doctor` sentence names the kept archive and the reason, the document carries `kept_archive_version` and `kept_archive_bytes`, and the same run still reports one reclaimable archive |
| 0.91.0 | Let `cudamgr logs` follow the file while a long install runs, because the command it points at today is a snapshot taken after the fact | `tests/logs_follow_test.rs`: `--follow` prints the tail, then a line appended while it is running, then rereads a rotated file; an empty log reads as waiting; `--follow --json` and `--follow --path` are refused with the reason |
| 0.92.0 | Finish the rotated file in `logs --follow`, because the writer moves the lines it just wrote to `cudamgr.log.1` and the follower was watching the other path | `tests/logs_rotation_test.rs`: a line appended to `cudamgr.log.1` after the rename is printed, the new file is then followed from its first line, and each line appears exactly once |

## Planned

These are intentions with an objective and a way to check it, not promises with dates.
Each one is small enough to ship in a day and to prove with a command in this repository.
An item leaves this table by shipping, not by being reworded.

| Version | Objective | Done when |
|---|---|---|
| 0.93.0 | Make `cudamgr logs --follow` stop on Ctrl-C with a sentence instead of a bare signal, because the reader is left without knowing whether the command died | `tests/logs_interrupt_test.rs`: sending the interrupt prints one closing line and exits 0, and the file is left untouched |

Two things are deliberately not on this list. A macOS build, because CUDA left macOS after
10.2 and NVIDIA publishes nothing modern for it. And a compiler of our own: `nvcc` is
NVIDIA's, and a reimplementation would be a second source of truth about a target that
already has one. What this project can own is the *find, install, prove and explain* part
of the toolchain, and that is what the planned rows are.

## How a row gets here, after two that should not have

On 23 December the Planned table briefly held two rows for work that had already shipped: a
resumable download (0.3.0, verified by killing a real 710 MB transfer at 205 MB) and the driver
ceiling in the bug report (0.37.0's at-a-glance block). Both were written from memory by an
author who had just spent a day in that code and did not check. The table is a public promise,
and a promise about the past is the one kind of staleness a reader cannot forgive.

So a row is written like this, in order:

1. `grep -i "<the capability>" CHANGELOG.md`. If it is there, the row is a bug report, not a
   plan, and the shipped code is what gets fixed.
2. Read the command's own `--help` and its handler. A row that describes a flag the binary
   already accepts is the same mistake one step further along.
3. Name the test the row will add, and make sure that name does not exist yet.
   `a_planned_row_cites_a_proof_that_does_not_exist_yet` in `tests/roadmap_test.rs` enforces
   the third step and only the third step, which is why the first two are written down.

## Where the plan comes from

Not from a calendar. Every row above started as one of these:

- A user-visible lie, found by running the released binary somewhere it had not been run
  before. 0.30.0 to 0.33.0 all came from one afternoon of measuring `verify --compile` on
  a real toolkit pair.
- An invariant the knowledge base already stated and the code did not hold. `docs/kb/`
  is the maintainer's memory; when a page says "silence is not evidence", a release that
  prints an invented pass is overdue.
- An upstream change. NVIDIA's version index, the redist URL layout, a driver rename
  (`KMD Version:` replaced `Driver Version:` in the 620 series) and a new architecture
  each cost a release when they landed.

`docs/kb/process.md` holds the release mechanics: the objective line, the gates that must
pass, and the two rules the release workflow learned the hard way.
