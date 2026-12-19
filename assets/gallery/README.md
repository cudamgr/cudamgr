# Gallery assets

The Product Hunt gallery frames, rendered at 1270x760 from real sessions against
real NVIDIA redistributable archives. Nothing here is mocked up: every version
string, path, size and `nvcc` banner comes from an actual run, and the numbers
match what `cargomgr`-free installs actually print.

| Frame | Shows |
|---|---|
| `01-doctor.png` | `cudamgr doctor`: GPU, driver, compute capability, compiler, free space |
| `02-switch.png` | `cudamgr list`, `use 11.8`, `eval "$(cudamgr env)"`, `nvcc --version` |
| `03-project.png` | Two repos pinned by `.cuda-version`, `cudamgr current` in each |
| `04-install.png` | One-line installer verifying a checksum, then `install 12.6 --minimal` |
| `05-cudnn.png` | `cudnn install 9.5 --cuda 12.6`, `cudnn list`, and a program linked against it reporting `cudnn runtime version: 90501` |

Regenerate with `python3 build.py` (needs Chromium and JetBrains Mono). The
script writes the HTML and screenshots it headless, so the frames stay in sync
with the CLI's real output instead of drifting into hand-made mockups.
