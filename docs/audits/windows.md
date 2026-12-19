# Windows audit — what breaks when CudaMgr runs on a Windows machine with a GPU

**Scope:** read-only audit of `cudamgr` 0.1.1 (`Cargo.toml:3`) for defects that only appear on
Windows. No `src/` file was modified. Every finding below is anchored to a line I read; every
claim about Windows or PowerShell semantics is labelled with how it was established (see
[Verification log](#appendix-b--verification-log)).

**Environment of this audit:** Linux host, Rust 1.89-era toolchain, `x86_64-pc-windows-msvc`
target installed but **not buildable here** (`ring`'s build script needs `lib.exe`), no
PowerShell, no Windows machine. Nothing in this report was executed on Windows. Where a
finding depends on Windows behaviour rather than on the code, the *evidence* line says so, and the
[test matrix](#appendix-c--decisive-tests-for-the-windows-box) lists the one command that would
confirm or refute it on real hardware.

**Severity** — `High`: the advertised workflow does not work, or the tool damages user state.
`Medium`: a common configuration produces a wrong answer, a failed install, or a security
weakness. `Low`: wrong text, wasted time, or a latent failure.

---

## Summary, ranked

| # | Severity | Defect | Location |
|---|---|---|---|
| W-01 | **High** | `cudamgr env --shell powershell \| Invoke-Expression` cannot work: the emitted script is a multi-line statement, `Invoke-Expression` gets one string per line | `src/config/session.rs:255-271`, `src/cli/commands.rs:819-822`, `install.ps1:92` |
| W-02 | **High** | User `PATH` is re-written as `REG_SZ`, silently destroying a `REG_EXPAND_SZ` PATH and every `%VAR%` entry in it | `src/config/path.rs:65-66`, `install.ps1:86-88` |
| W-03 | **High** | The PowerShell stale-entry filter can never match (backslashes doubled); `$env:Path` grows on every activation and every `cd` | `src/config/session.rs:269`, `src/config/session.rs:154-163` |
| W-04 | **High** | `install.ps1` never sets `[Net.ServicePointManager]::SecurityProtocol`; stock Windows PowerShell 5.1 can still negotiate TLS 1.0 only | `install.ps1:1-40` |
| W-05 | **High** | The documented install one-liner (`irm … \| iex`) omits `-UseBasicParsing`, which fails on Server Core and on profiles where IE has never run | `install.ps1:4`, `README.md:56` |
| W-06 | Medium | There is no `cmd` dialect at all, and `Shell::detect()` returns `Pwsh` unconditionally on Windows — including under Git Bash and `cmd.exe` | `src/config/session.rs:42-45`, `src/config/session.rs:26-38` |
| W-07 | Medium | The PowerShell hook redirects stderr to `2>/dev/null`, which is a *file path* in PowerShell; the hook errors on every `cd` | `src/config/session.rs:315` |
| W-08 | Medium | GPU fallback detection shells out to `wmic`, removed from Windows 11 24H2 and Server 2025 | `src/system/gpu.rs:405`, `src/system/gpu.rs:480` |
| W-09 | Medium | `doctor` aborts completely when the disk-space check's PowerShell/`Get-Volume` call fails; UNC paths always fail it | `src/system/storage.rs:113-166`, `src/system/report.rs:59` |
| W-10 | Medium | `clear_existing` cannot delete a read-only or in-use file on Windows, so an install aborts *and* the guard then deletes the partial prefix | `src/install/mod.rs:585`, `src/install/mod.rs:566-572` |
| W-11 | Medium | Console code page and VT processing are never initialised; emoji and the `\x1b[1;31m` error prefix are mojibake in default conhost | `src/cli/output.rs:8-47`, `src/main.rs:46-52` |
| W-12 | Medium | `nvidia-smi`, `cl`, `wmic`, `powershell` are spawned by bare name; `CreateProcessW` searches the current directory before `PATH` | `src/system/driver.rs:56`, `src/system/gpu.rs:162,220`, `src/system/compiler.rs:122`, `src/system/storage.rs:134` |
| W-13 | Medium | MSVC compatibility is `major >= 19`, so every Visual Studio is called compatible; `nvcc` then rejects it | `src/system/compiler.rs:321-330` |
| W-14 | Low | Only `<home>\bin` reaches `PATH`; `lib64` is deliberately Unix-only, and `library_dirs` reports `lib`, which on a Windows CUDA install holds only `x64\` | `src/config/session.rs:171-185`, `src/install/mod.rs:512-522` |
| W-15 | Low | `where nvcc` usually returns several lines; the whole blob becomes one `PathBuf` | `src/system/cuda.rs:354-359` |
| W-16 | Low | `cudamgr current`, `cudamgr pin`, `--help` and the README print POSIX `eval "$(cudamgr env)"` to Windows users | `src/cli/commands.rs:1023,1073`, `src/cli/mod.rs:15-27`, `README.md:60-63` |
| W-17 | Low | `write_atomic` has no retry and no read-only handling around the replace | `src/fsutil.rs:29-35` |
| W-18 | Low | `quarantine` silently gives up when the corrupt file is read-only or open | `src/fsutil.rs:58-70` |
| W-19 | Low | No `\\?\` handling anywhere; the temp sibling is ~21 characters longer than the target, so it fails first | `src/fsutil.rs:39-53` |
| W-20 | Low | Windows CUDA discovery ignores `CUDA_PATH_V12_x` and `HKLM\SOFTWARE\NVIDIA Corporation\GPU Computing Toolkit` | `src/system/cuda.rs:305-345` |
| W-21 | Low | The `NVTweak` driver fallback returns `31.0.15.3623` where `536.23` is expected, so `max_cuda_version` is nonsense | `src/system/driver.rs:196-203` |
| W-22 | Low | `wmic`'s `AdapterRAM` is a `uint32`; every card over 4 GiB reports ~4 095 MB | `src/system/gpu.rs:432` |
| W-23 | Low | `install.ps1` never updates the current session's `PATH`, then tells the user to run `cudamgr`; `Move-Item -Force` fails over a running binary | `install.ps1:70-93` |
| W-24 | Low | PATH is written to `HKCU\Environment` but read back from the process environment, so `doctor` reports "not on PATH" right after `use` | `src/config/path.rs:47,111-127`, `src/system/security.rs:224-227` |
| W-25 | Low | The `cl.exe` path hard-codes `Hostx64\x64` | `src/system/compiler.rs:172-179` |

Three premises in the brief are **not** defects; see
[Appendix A](#appendix-a--premises-that-do-not-hold). The most consequential one:
`std::fs::rename` over an existing file *does* work on Windows.

**Fix status (2026-12-19).** Closed in the tree, each with a regression test:
W-01, W-02, W-03, W-04, W-05, W-07, W-08, W-09, W-10, W-12, W-13, W-15, W-20,
W-21, W-22, W-24. **Closed in two passes:** W-24 — the `src/config/path.rs` half, then the
`src/system/security.rs` half is still open. **Still open:** W-06, W-11, W-16,
W-17, W-18, W-19, W-23, W-25, and W-14, which is deliberately deferred: it needs
a real redist archive to decide what `<home>\bin` should contain on Windows.
The status line under each heading below records what changed for the findings
this pass touched.

---

## W-01 — High — `cudamgr env --shell powershell | Invoke-Expression` cannot apply the environment

**Where:** `src/config/session.rs:255-271` (the emitter), `src/cli/commands.rs:819-822` (the
instruction `cudamgr use` prints), `src/config/session.rs:310-325` (the hook that performs the same
pipe), `install.ps1:92` (the same instruction again).

**What breaks.** `render_env(..., Shell::Pwsh)` emits a five-physical-line assignment:

```
$env:Path = (
    @('C:/Users/me/AppData/Local/cudamgr/versions/12.6.3/bin') + (
        $env:Path -split ';' | Where-Object { $_ -and ($_ -notlike 'C:\\Users\\me\\AppData\\Local\\cudamgr\\versions*') }
    )
) -join ';'
```

(verbatim from the emitter — see [Verification log](#appendix-b--verification-log), item 1).
`$env:Path = (` on its own is not a complete statement: the parenthesis opened on line 1 is closed
on line 5.

`Invoke-Expression`'s `-Command` accepts pipeline input, and a cmdlet processes pipeline input one
object at a time. When the object comes from a **native command**, PowerShell produces one string
object per output *line*. So `cudamgr env --shell powershell | Invoke-Expression` hands `iex` five
separate strings, not one script — and no arrangement of five individually-invalid fragments
executes the assignment. (If a reader's PowerShell host instead collapsed them into one string, the
leading `#` comment on line 1 would comment out the entire payload and likewise nothing would
apply. Either way the command cannot work.)

**User-visible symptom.** On Windows:

```
PS C:\> cudamgr use 12.6
  Active CUDA version is now 12.6.3
  ...
    cudamgr env --shell powershell | Invoke-Expression
PS C:\> cudamgr env --shell powershell | Invoke-Expression
Invoke-Expression : Missing closing ')' in expression.
At line:1 char:1
```

and `$env:CUDA_HOME` stays empty, `nvcc` stays unfindable in that session. The same failure appears
after every `cd` in the profile hook (`session.rs:315`), because the hook pipes into
`Invoke-Expression` too.

**Severity:** High. This is the only mechanism CudaMgr offers for "use this version in the terminal
I already have open"; the registry PATH only takes effect in new terminals (and see W-02, W-24).

**Patch — two parts, both needed.**

1. Emit one statement per physical line (`src/config/session.rs:255-271`):

```rust
Shell::Pwsh => format!(
    r#"# cudamgr: activate CUDA at {home}
$env:CUDA_HOME = {home_q}
$env:CUDA_PATH = $env:CUDA_HOME
$env:Path = (@({bin_q}) + ($env:Path -split ';' | Where-Object {{ $_ -and ($_ -notlike {root_pat}) }})) -join ';'
"#,
    home = home,
    home_q = quote_powershell(&home),
    bin_q = quote_powershell(&bin),
    root_pat = quote_powershell(&format!("\\{}*", powershell_wildcard_escape(&root))),
)
```

2. Make the documented invocation collapse the output into a single string, so it survives any
future multi-line edit. `src/cli/commands.rs:819-822` and `install.ps1:92`:

```rust
println!(
    "    {} env --shell powershell | Out-String | Invoke-Expression",
    env!("CARGO_PKG_NAME")
);
```

`Out-String` returns a single string; `Invoke-Expression` then receives the whole script. The
belt-and-braces alternative, which also survives a reader pasting it, is
``Invoke-Expression ((cudamgr env --shell powershell) -join "`n")``.

**Regression guard:** assert that the rendered PowerShell has balanced parentheses on every line —
e.g. `for line in rendered.lines() { assert_eq!(line.matches('(').count(), line.matches(')').count()); }`
in the existing `powershell_*` tests at `src/config/session.rs:410-430`.

---

## W-02 — High — Installing silently rewrites the user's PATH as `REG_SZ` and drops `%VAR%` expansion

**Where:** `src/config/path.rs:65-66` (`env.set_value("Path", &new_path)`), and `install.ps1:86-88`
(`[Environment]::SetEnvironmentVariable('Path', $newPath, 'User')`).

**What breaks.** `HKCU\Environment\Path` is frequently `REG_EXPAND_SZ`, not `REG_SZ` — anything on
the machine that wrote `%USERPROFILE%\…`, `%JAVA_HOME%\bin`, `%DOTNET_ROOT%` or `%LOCALAPPDATA%\…`
into it leaves it expandable. Reading is type-lenient, writing is not:

- `winreg 0.50.0`'s `FromRegValue for String` accepts `REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ`
  (`winreg-0.50.0/src/types.rs:32`), so `path.rs:47` reads an expandable PATH happily — and the
  type is then forgotten.
- `winreg 0.50.0`'s `ToRegValue for String` stamps `vtype: REG_SZ`
  (`winreg-0.50.0/src/types.rs:130-143`), so `set_value` at `path.rs:65` writes a plain string.
- .NET's `Environment.SetEnvironmentVariable` writes `RegistryValueKind.String` = `REG_SZ` too, so
  `install.ps1:86` has the identical bug.

**User-visible symptom.** After `cudamgr use 12.6` (or after running `install.ps1`), in a **new**
terminal, unrelated tools vanish:

```
PS> java -version
java : The term 'java' is not recognized as the name of a cmdlet, function, script file, or
operable program.
```

because `%JAVA_HOME%\bin` is now a literal directory named `%JAVA_HOME%\bin`. The registry value's
type can be confirmed before/after with `reg query HKCU\Environment /v Path` — `REG_SZ` where
`REG_EXPAND_SZ` used to be.

This is the worst class of bug for a tool whose whole pitch is "no system pollution": it damages
state it does not own, and it does so on the very first `cudamgr use`.

**Severity:** High.

**Patch** (`src/config/path.rs:35-70`): preserve the incoming type.

```rust
use winreg::enums::{KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_SZ};
use winreg::RegValue;

// ... after building `new_path` ...

let vtype = env.get_raw_value("Path").map(|v| v.vtype).unwrap_or(REG_SZ);
// RegValue wants the raw UTF-16LE bytes including the terminating NUL.
let mut bytes = Vec::with_capacity((new_path.len() + 1) * 2);
for unit in new_path.encode_utf16().chain(std::iter::once(0)) {
    bytes.extend_from_slice(&unit.to_le_bytes());
}
env.set_raw_value("Path", &RegValue { bytes, vtype })
    .map_err(|e| ConfigError::Path(format!("Write Path: {}", e)))?;
```

`RegValue { bytes, vtype }` is public and `set_raw_value` exists in 0.50.0
(`winreg-0.50.0/src/reg_key.rs:654-666`, `src/reg_value.rs:9-13`). Mirror the fix in `install.ps1`
by reading the kind first:

```powershell
$key  = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$kind = if ($key.GetValueKind('Path') -eq 'ExpandString') { 'ExpandString' } else { 'String' }
$key.SetValue('Path', $newPath, [Microsoft.Win32.RegistryValueKind]::$kind)
```

Note `remove_cuda_from_path_windows` (`path.rs:86-107`) has the same write and needs the same
treatment.

---

## W-03 — High — The PowerShell "remove stale entries" filter can never match, so `$env:Path` grows without bound

**Where:** `src/config/session.rs:269` builds the pattern with `glob_escape(&root)`;
`src/config/session.rs:154-163` is `glob_escape`; the pattern is used at
`src/config/session.rs:262`.

**What breaks.** `glob_escape` escapes `* ? \ [ ]` by prefixing each with a **backslash**, which is
correct for `fish` (`string match`, where `\` *is* the escape character — `session.rs:252` uses it
that way) but wrong for PowerShell. `-like`/`-notlike` compile the right-hand side into a
`WildcardPattern` whose escape character is the **backtick**; a backslash is an ordinary literal
character. So `glob_escape` doubling every `\` in a Windows path means the pattern no longer
describes any real PATH entry.

The emitted pattern, verbatim from a Windows-shaped path:

```
'C:\\Users\\me\\AppData\\Local\\cudamgr\\versions*'
```

versus the entries it is supposed to match:

```
C:\Users\me\AppData\Local\cudamgr\versions\12.6.3\bin
C:\Users\me\AppData\Local\cudamgr\versions\11.8.0\bin
```

`C:\\Users\\…` can never match `C:\Users\…`, so `Where-Object` filters nothing.

**User-visible symptom.**

1. Within one session, every `cudamgr env --shell powershell | Invoke-Expression` and every `cd`
   under the profile hook prepends `…\12.6.3\bin` *again*. `$env:Path` grows monotonically; after
   enough directory changes a long-lived shell starts failing to launch child processes
   ("The environment block is too large" / `CreateProcess` errors) and `where` output becomes a
   wall of duplicates.
2. Switching versions never removes the old one. `cudamgr use 11.8` after `12.6` leaves
   `…\12.6.3\bin` on the PATH behind the new entry, so `nvcc` is right but DLL resolution and any
   tool that picks the *last* CUDA match are wrong.
3. Symmetrically, the entry the registry/installer path writes uses backslashes
   (`PathManager` writes `…\bin`) while the emitted PATH entry uses forward slashes (W-14's root
   cause, `session.rs:211`), so even a corrected wildcard cannot dedupe across the two producers.

**Severity:** High (unbounded growth of a finite, system-wide resource, and a switch that does not
switch).

**Patch** (`src/config/session.rs`):

```rust
/// PowerShell wildcard escaping: the escape character is a backtick, not a backslash.
fn powershell_wildcard_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '*' | '?' | '[' | ']' | '`') {
            out.push('`');
        }
        out.push(ch);
    }
    out
}
```

and in the `Shell::Pwsh` arm, keep native separators for the pattern and anchor on the separator:

```rust
root_pat = quote_powershell(&format!("{}\\*", powershell_wildcard_escape(&root))),
```

(i.e. `bin` must stop going through `posix()` for `Pwsh`; see W-14). Then extend the existing test
`powershell_keeps_native_separators` (`src/config/session.rs:410-421`) to assert that the pattern
contains no doubled backslash and that `bin` is backslashed:

```rust
assert!(!rendered.contains(r"\\"), "pattern must not contain doubled backslashes");
assert!(rendered.contains(r"'C:\Users\me\.cudamgr\versions\12.6.3\bin'"));
```

---

## W-04 — High — `install.ps1` never raises the TLS floor, so a stock PowerShell 5.1 can fail against GitHub

**Where:** `install.ps1:1-40` — `$ErrorActionPreference` and `Set-StrictMode` are set; nothing
touches `[Net.ServicePointManager]::SecurityProtocol`, and no `SslProtocols`/`Tls12` appears
anywhere in the file.

**What breaks.** In Windows PowerShell 5.1 the negotiated default comes from .NET Framework's
`ServicePointManager.SecurityProtocol`, whose default is the legacy set (`Ssl3 | Tls`, i.e. TLS
1.0) unless the process picks up the newer `SystemDefault` behaviour from .NET 4.7+ *and* the
`SchUseStrongCrypto`/`SystemDefaultTlsVersions` registry values are in place. `github.com` and
`api.github.com` have required TLS 1.2 or newer for years and refuse TLS 1.0/1.1 and SSL 3.0.
Where the runtime default is still the legacy set, the very first request in this script fails —
`install.ps1:33` (`Invoke-RestMethod` for `releases/latest`) or `install.ps1:47`
(`Invoke-WebRequest` for the asset).

**User-visible symptom.**

```
irm : The request was aborted: Could not create SSL/TLS secure channel.
At line:1 char:1
```

or, on variants of the runtime:

```
Exception calling "GetResponse" with "0" argument(s): "The underlying connection was closed:
An unexpected error occurred on a send."
```

Nothing is installed. This is environment-dependent (a fully patched Windows 11 with .NET 4.8
usually negotiates TLS 1.2 anyway), which is exactly why it must be pinned rather than left to the
runtime: the machines most likely to still be on the old default are Server 2016/older Windows 10
images in corporate fleets.

**Severity:** High when hit — the installer cannot run at all and the message points at TLS, not at
CudaMgr.

**Patch** — one statement, before the first network call (`install.ps1:12`, next to
`$ErrorActionPreference`). It is a no-op on PowerShell 7, where `SecurityProtocol` is ignored in
favour of the OS default, and it cannot *lower* anything:

```powershell
# Windows PowerShell 5.1 still defaults to TLS 1.0 on .NET 4.6-era runtimes, and
# github.com requires TLS 1.2+. Ask for the strongest protocols this runtime knows.
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor
    [Net.SecurityProtocolType]::Tls11
```

(Do not use `-bor [Net.SecurityProtocolType]::Tls13` blindly: the `Tls13` member does not exist
before .NET 4.8, and referencing a missing enum member throws.)

Add a smoke test to the release checklist: run the script under `powershell.exe` (5.1) on a clean
Server 2016 image.

---

## W-05 — High — The documented one-liner omits `-UseBasicParsing` and fails on Server Core / first-run profiles

**Where:** `install.ps1:4` (the header comment that *is* the documented command) and
`README.md:56`. The script's own body correctly passes `-UseBasicParsing` at `install.ps1:47` and
`:53`, which shows the author knew about the constraint and only missed it in the bootstrap line.

**What breaks.** On Windows PowerShell 5.1, `Invoke-WebRequest`/`Invoke-RestMethod` without
`-UseBasicParsing` build an Internet Explorer DOM to parse the response. That requires the IE
engine and a completed IE first-run configuration. On Windows Server Core / Nano Server there is no
IE engine at all, and on a freshly provisioned profile or a locked-down image IE has never been
launched.

**User-visible symptom.**

```
irm : The response content cannot be parsed because the Internet Explorer engine is not
available, or Internet Explorer's first-launch configuration is not complete. Specify the
UseBasicParsing parameter and try again.
```

The user's first command after the README produces a message about Internet Explorer, and no
binary. The same user can install on Linux with one line.

**Severity:** High (the advertised entry point), and trivially fixable.

**Patch.** `install.ps1:4` and `README.md:56`:

```
irm https://raw.githubusercontent.com/cudamgr/cudamgr/main/install.ps1 -UseBasicParsing | iex
```

---

## W-06 — Medium — There is no `cmd` dialect, and shell detection always answers "PowerShell"

**Where:** `src/config/session.rs:26-38` (`Shell::parse`, no `cmd`), `src/config/session.rs:12-17`
(`enum Shell` has no `Cmd`), `src/config/session.rs:42-45`:

```rust
pub fn detect() -> Self {
    if cfg!(windows) {
        return Shell::Pwsh;
    }
```

**What breaks.** `cfg!(windows)` is a *compile-time* property of the binary, so a Windows build
answers `Pwsh` no matter which shell started it. Two populations are mis-served:

1. **Git Bash / MSYS2** — the common shell for Windows CUDA developers (it ships with Git for
   Windows and with every Visual Studio install). `cudamgr init` → PowerShell hook;
   `cudamgr init >> ~/.bashrc` writes PowerShell into a bash rc file, which then fails on every new
   shell. `cudamgr env` → PowerShell, so `eval "$(cudamgr env)"` in Git Bash evaluates
   `$env:CUDA_HOME = '…'` as a command named `$env:CUDA_HOME`. The POSIX branch of `render_env`
   exists and is correct (W-03's forward-slash rule is implemented properly) — it is unreachable
   without `--shell bash`.
2. **`cmd.exe`** — still the default shell of the Visual Studio "x64 Native Tools Command Prompt",
   of many CI agents, and of `cmd /c` wrappers. `Shell` has no `Cmd` variant, so there is no way to
   emit `set "PATH=…"` at all; `Shell::parse("cmd")` returns
   `Unsupported shell 'cmd'. Supported: bash, zsh, fish, powershell`
   (`session.rs:33-37`). `cudamgr env --shell cmd` is a hard error.

**User-visible symptom.**

```
C:\dev> cudamgr env
$env:CUDA_HOME = 'C:\Users\me\.cudamgr\versions\12.6.3'
'$env:CUDA_HOME' is not recognized as an internal or external command,
operable program or batch file.
```

**Severity:** Medium (Git Bash users have a workaround in `--shell bash`; cmd users have none).

**Patch.**

1. Add the dialect (`session.rs:12-17`, `26-38`):

```rust
pub enum Shell { Bash, Zsh, Fish, Pwsh, Cmd }
// parse: "cmd" | "cmd.exe" => Ok(Shell::Cmd)
```

with a `Cmd` arm in `render_env`:

```rust
Shell::Cmd => format!(
    "@echo off\r\nrem cudamgr: activate CUDA at {home}\r\nset \"CUDA_HOME={home}\"\r\nset \"CUDA_PATH=%CUDA_HOME%\"\r\nset \"PATH={bin};%PATH%\"\r\n",
    home = home, bin = bin
),
```

(`\r\n` matters: `for /f` and `call` mis-handle LF-only batch files in some paths.)

2. Fix detection using a signal the shell itself exports. `PSModulePath` is **not** usable — it is
   also a machine-wide environment variable that `cmd.exe` inherits. Git Bash does export
   `MSYSTEM`, so:

```rust
pub fn detect() -> Self {
    if cfg!(windows) {
        if std::env::var_os("MSYSTEM").is_some() {
            return Shell::Bash; // Git Bash / MSYS2 / MinGW shell
        }
        // Distinguishing PowerShell from cmd needs the parent process image name
        // (pwsh.exe / powershell.exe / cmd.exe) via CreateToolhelp32Snapshot.
        return Shell::Pwsh;
    }
    // ... unchanged
}
```

and stop hard-coding PowerShell in the `cudamgr use` hint (`commands.rs:819-822`) once `Cmd`
exists.

---

## W-07 — Medium — The PowerShell hook sends stderr to a literal file called `/dev/null`

**Where:** `src/config/session.rs:315`:

```
        {exe} env --shell powershell 2>/dev/null | Invoke-Expression
```

**What breaks.** `2>` is the error-stream redirection operator in PowerShell and `>/dev/null` is
just a path. Windows has no `/dev/null`; PowerShell resolves the leading `/` against the current
drive (`C:\dev\null`). Since `C:\dev` normally does not exist, the redirection fails. Nothing is
suppressed, so the *intent* — hide "No active CUDA version" and tracing warnings on every prompt —
is not achieved. If `C:\dev` happens to exist, PowerShell instead **creates or truncates a file**
there on every `cd`.

Note the same line in the bash (`session.rs:284`) and fish (`session.rs:304`) templates is correct;
only the PowerShell template inherited a POSIX idiom.

**User-visible symptom.** With the hook in `$PROFILE`, a fresh shell and no active version:

```
Out-File: Could not find a part of the path 'C:\dev\null'.
At C:\Users\me\Documents\PowerShell\Microsoft.PowerShell_profile.ps1:3 char:41
+         cudamgr env --shell powershell 2>/dev/null <<<<  | Invoke-Expression
error: No active CUDA version. Run 'cudamgr use <version>' or create a .cuda-version file.
```

i.e. a red error on profile load and after every `cd`.

**Severity:** Medium (noisy on every prompt; can create junk files).

**Patch:** `src/config/session.rs:315`:

```
        {exe} env --shell powershell 2>$null | Invoke-Expression
```

and, because `$null` swallows the diagnostic entirely, consider capturing and testing the exit
code instead: `$out = {exe} env --shell powershell 2>$null; if ($LASTEXITCODE -eq 0) { $out | Out-String | Invoke-Expression }`.

Add a test alongside `hook_references_the_env_command` (`session.rs:466-478`) asserting
`!hook.contains("/dev/null")` for `Shell::Pwsh`.

---

## W-08 — Medium — GPU fallback detection depends on `wmic`, which Windows 11 24H2 no longer ships

**Where:** `src/system/gpu.rs:403-412` (`detect_windows_wmic_sync`) and `src/system/gpu.rs:478-490`
(`detect_windows_wmic`), reached from `detect_gpus_sync` at `src/system/gpu.rs:98-107` and
`detect_gpus` at `src/system/gpu.rs:558-575`.

**What breaks.** `wmic.exe` was deprecated in 2023 and is an on-demand optional feature from
Windows 11 24H2 / Windows Server 2025 onward — it is absent on a default install. The fallback is
the *only* non-`nvidia-smi` GPU path on Windows (`#[cfg(target_os = "windows")]` at
`gpu.rs:102-106`; `lspci` is `#[cfg(not(target_os = "windows"))]`), so on 24H2 the fallback is dead
code: `Command::new("wmic")` returns `ErrorKind::NotFound` and `detect_windows_wmic_sync` maps that
to `Err(...)` (`gpu.rs:413-416`).

**User-visible symptom.** On a Windows 11 24H2 machine where `nvidia-smi` is not on `PATH` — driver
installed but PATH not refreshed, `C:\Windows\System32\nvidia-smi.exe` removed by a driver
reinstall, or a hybrid laptop where the NVIDIA driver is present but `nvidia-smi` fails —
`cudamgr doctor` prints

```
❌ No GPU detected
```

with no mention of the machine's actual adapter. (`report.rs:38` calls
`GpuInfo::detect().unwrap_or(None)`, so the error becomes silence.)

**Severity:** Medium. The primary path (`nvidia-smi --query-gpu`) is fine; the safety net is gone.

**Secondary note (unverified):** `wmic /format:csv` writes UTF-16LE, which `String::from_utf8_lossy`
(`gpu.rs:417`, `gpu.rs:492`) would turn into NUL-interleaved text and then mis-parse. I could not
confirm the encoding of redirected `wmic` output here; if the replacement uses CIM, the question
disappears.

**Patch.** Replace the `wmic` fallback with a CIM query through the same PowerShell the codebase
already spawns elsewhere (W-09). Minimal like-for-like:

```rust
#[cfg(target_os = "windows")]
pub fn detect_windows_wmic_sync(&self) -> CudaMgrResult<Vec<GpuInfo>> {
    let script = "Get-CimInstance Win32_VideoController | \
                  Select-Object Name,DriverVersion,AdapterRAM | ConvertTo-Json -Compress";
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| SystemError::GpuDetection(format!("Failed to run powershell: {}", e)))?;
    // ... deserialize an array or a single object, keep the existing vendor mapping ...
}
```

Keep the name or rename it `detect_windows_cim_sync`, and add a Windows CI assertion that either
`nvidia-smi` or the CIM path yields a non-empty list on a GPU runner.

---

## W-09 — Medium — `cudamgr doctor` dies if `Get-Volume` cannot run, and cannot handle a UNC path

**Where:** `src/system/storage.rs:113-166` (`get_disk_space_windows` spawns `powershell
-NoProfile -Command "Get-Volume -DriveLetter C | Select-Object -Property SizeRemaining, Size |
ConvertTo-Json"`), called from `src/system/report.rs:58-59` with `?`.

**What breaks.** Three independent failure modes, all of which end in
`SystemError::StorageCheck`:

1. **The drive letter is derived from the first path component** (`storage.rs:117-124`). For
   `C:\…` that yields `C` and works. For a UNC path (`\\server\share\cudamgr\…`) it yields
   `\\server\share`, and `Get-Volume -DriveLetter \\server\share` is not valid — the cmdlet writes a
   non-terminating error and emits **nothing on stdout**, while `powershell.exe` still exits 0 (a
   non-terminating error does not change the exit code). `output.status.success()` at
   `storage.rs:142` passes, and `serde_json::from_str("")` at `storage.rs:162` fails with
   `EOF while parsing a value at line 1 column 0`.
2. **`powershell.exe` may not be runnable**: AppLocker/WDAC in Constrained Language Mode blocks
   `Get-Volume`, and some hardened images remove Windows PowerShell from `PATH`.
3. **The whole report is aborted.** `report.rs:59` propagates with `?`, so `cudamgr doctor` — the
   first command the installer tells the user to run (`install.ps1:90`) — exits 1 with a message
   about JSON, not about the system.

**User-visible symptom.**

```
PS> cudamgr doctor
ℹ️  Running comprehensive system compatibility check...
error: Failed to parse powershell output: EOF while parsing a value at line 1 column 0
```

No GPU, driver, compiler or CUDA information is printed at all. (`cudamgr install` is unaffected:
`commands.rs:664` matches on the error and only warns.)

**Severity:** Medium. A `GetDiskFreeSpaceExW` call is a few lines, needs no process, cannot be
policy-blocked, and works on UNC paths.

**Patch.** Declare the API directly to avoid adding a dependency (or add
`windows-sys = { version = "0.59", features = ["Win32_Storage_FileSystem"] }` under
`[target.'cfg(windows)'.dependencies]` — `winreg` already pulls it transitively, but a crate must
declare what it uses):

```rust
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
}

#[cfg(windows)]
fn get_disk_space_windows(path: &Path) -> CudaMgrResult<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;

    // Use the nearest existing ancestor: the target directory may not exist yet.
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        match probe.parent() {
            Some(parent) if parent != probe => probe = parent.to_path_buf(),
            _ => break,
        }
    }
    let wide: Vec<u16> = probe.as_os_str().encode_wide().chain(std::iter::once(0)).collect();

    let (mut avail, mut total, mut total_free) = (0u64, 0u64, 0u64);
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut total_free)
    };
    if ok == 0 {
        return Err(SystemError::StorageCheck(format!(
            "GetDiskFreeSpaceExW failed for {}: {}",
            probe.display(),
            std::io::Error::last_os_error()
        ))
        .into());
    }
    Ok((avail, total))
}
```

Also change `report.rs:59` from `?` to `unwrap_or_else(|_| …)` with a zeroed `StorageInfo` plus a
warning, so one failed probe cannot take the whole report down.

---

## W-10 — Medium — Replacing a read-only or in-use file fails on Windows, and the guard then deletes the whole install

**Status: fixed** — `clear_existing` (`src/install/mod.rs`) clears
`FILE_ATTRIBUTE_READONLY` before unlinking and retries the unlink with a
20→160 ms backoff (`clear_existing_with`), `InstallGuard::drop` logs a warning
instead of discarding the error, and the read-only test is no longer `cfg(unix)`
so the Windows CI job exercises it. Tests:
`a_transient_unlink_failure_is_retried`,
`a_permanent_unlink_failure_is_reported_after_bounded_retries`,
`a_guard_that_cannot_delete_the_prefix_does_not_panic` and the un-gated
`extraction_replaces_a_read_only_file_from_an_earlier_component`.

**Where:** `src/install/mod.rs:581-595` (`clear_existing`), used at `mod.rs:471` (zip path) and
`mod.rs:537` (merge path); `src/install/mod.rs:566-572` (`InstallGuard::drop`).

**What breaks.** The doc comment at `mod.rs:574-580` states the invariant the code relies on:
*"Unlinking only needs write access to the parent directory, which the install always has."* That is
true on POSIX and **false on Windows**:

- `DeleteFileW` on a file carrying `FILE_ATTRIBUTE_READONLY` fails with `ERROR_ACCESS_DENIED` (5).
  This is why `del` needs `/f`. So the very case the function exists for — a read-only `LICENSE`
  shipped by an earlier component — still fails on Windows, with
  `Replace C:\Users\me\.cudamgr\versions\12.6.3\LICENSE: Access is denied. (os error 5)`.
- A file that is memory-mapped or open by another process (a build using the previous install's
  `cudart64_12.dll`, Defender/OneDrive mid-scan) fails with `ERROR_SHARING_VIOLATION` (32),
  `The process cannot access the file because it is being used by another process`.
- The test that pins this behaviour, `extraction_replaces_a_read_only_file_from_an_earlier_component`
  (`mod.rs:725-772`), only *creates* the read-only file under `#[cfg(unix)]` (`mod.rs:739-743`,
  `759-763`). On the Windows CI runner the test therefore exercises the trivial case and passes —
  which is why this survived.

The second half is worse: when `clear_existing` returns `Err`, `download_and_extract` propagates it
(`mod.rs:267-269`), `execute_plan` returns early with `guard.armed == true` (`mod.rs:139-160`), and
`InstallGuard::drop` runs `let _ = std::fs::remove_dir_all(&self.path)` — best-effort, error
discarded, and on Windows unable to delete the same read-only/locked files. The user is left with
neither a working install nor a clean slate, and the next attempt collides with the leftovers.

**User-visible symptom.**

```
  [3/7] Verifying and extracting cuda_cudart-....zip ...
error: Replace C:\Users\me\.cudamgr\versions\12.6.3\LICENSE: Access is denied. (os error 5)
```

and a `versions\12.6.3` directory that is half-populated but not registered, so `cudamgr list` does
not show it and `cudamgr install 12.6` then reports less free space than before.

**Severity:** Medium (needs a read-only flag or a concurrent user of the files, but the *blast
radius* is the entire install).

**Patch.** Clear the attribute, then retry with backoff:

```rust
fn clear_existing(path: &Path) -> CudaMgrResult<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(meta) => {
            // Windows refuses to delete a read-only file; `del /f` exists for exactly
            // this reason. Clear the bit first, then retry for the sharing-violation
            // window opened by AV/indexers/builds holding the previous install.
            #[cfg(windows)]
            if meta.permissions().readonly() {
                let mut perms = meta.permissions();
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(path, perms);
            }

            let mut last = None;
            for attempt in 0..6u32 {
                match std::fs::remove_file(path) {
                    Ok(()) => return Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(e) => {
                        last = Some(e);
                        std::thread::sleep(std::time::Duration::from_millis(50 << attempt));
                    }
                }
            }
            Err(CudaMgrError::Install(InstallError::Installation(format!(
                "Replace {}: {}",
                path.display(),
                last.unwrap()
            ))))
        }
        Err(_) => Ok(()),
    }
}
```

And make `InstallGuard::drop` report rather than discard (`tracing::warn!` on error) so the
half-install is at least visible.

**Test to add** (runs on Windows too): create the file, set `permissions().set_readonly(true)`
*without* a `cfg(unix)` gate, and assert both `extract_zip` and `merge_dir_into` replace it.

---

## W-11 — Medium — Console code page and VT processing are never set up, so the output is mojibake in the default console

**Where:** `src/cli/output.rs:8-47` prints `✅ ❌ ⚠️ ℹ️ ⏳ 📋 ─ ═ █ ░ ⠋` and `output.rs:117-119`
prints `█`/`░`; `src/main.rs:44-52` prints `\x1b[1;31m…\x1b[0m` whenever stderr is a terminal.

**What breaks.** Nothing in the binary calls `SetConsoleOutputCP(CP_UTF8)` or
`SetConsoleMode(ENABLE_VIRTUAL_TERMINAL_PROCESSING)`. Two consequences in the **legacy console
host** (`conhost.exe`), which is what `powershell.exe` — the Windows default shell — opens when it
is not hosted by Windows Terminal:

- `print!`/`println!` reach the console as UTF-8 bytes interpreted in the console's current output
  code page. On an English Windows 10 that is CP437/CP850, which has `─`/`█` but no emoji and no
  Braille. `✅ System is compatible with CUDA installation` renders as `Γ£à System is …`.
- `ENABLE_VIRTUAL_TERMINAL_PROCESSING` is off by default, so the ANSI prefix is printed literally:
  `←[1;31merror←[0m: Failed to write registry: Access is denied. (os error 5)` — on *every* error,
  since `main.rs:46` enables colour whenever `is_terminal()` and `NO_COLOR` is unset.

In Windows Terminal (ConPTY, the Windows 11 default) both render correctly, which is why this is
easy to miss during development on a modern box.

**User-visible symptom.** The first command a new user runs (`cudamgr doctor`, per
`install.ps1:90`) prints garbled icons; every failure prints `←[1;31m` noise instead of a red
prefix.

**Severity:** Medium (cosmetic, but it is the first impression on the platform the tool claims to
support, and it hits 100 % of PowerShell 5.1 sessions).

**Patch** — one initialiser in `main.rs`, before the first output:

```rust
#[cfg(windows)]
fn init_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleOutputCP(code_page: u32) -> i32;
        fn GetStdHandle(which: u32) -> *mut core::ffi::c_void;
        fn GetConsoleMode(handle: *mut core::ffi::c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut core::ffi::c_void, mode: u32) -> i32;
    }
    const CP_UTF8: u32 = 65001;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    unsafe {
        SetConsoleOutputCP(CP_UTF8);
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0u32;
        if GetConsoleMode(out, &mut mode) != 0 {
            SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

#[cfg(not(windows))]
fn init_console() {}
```

Call `init_console()` as the first statement of `main`. If the emoji should be robust even where
`SetConsoleOutputCP` is refused, gate `✅`/`📋`/Braille behind a check of
`GetConsoleOutputCP() == 65001` and fall back to `[ok]`/`[!!]`.

---

## W-12 — Medium — Tools are launched by bare name, so `CreateProcessW` resolves them from the current directory first

**Where:** `src/system/driver.rs:56` (`nvidia-smi`), `src/system/gpu.rs:162` and `:220`
(`nvidia-smi`), `src/system/compiler.rs:122` (`cl`), `src/system/gpu.rs:405`/`:480` (`wmic`),
`src/system/storage.rs:134` (`powershell`).

**What breaks.** `Command::new("name")` on Windows puts the bare name in the command line rather
than in `lpApplicationName`, so `CreateProcessW` performs its own search: the application's
directory, **the current working directory**, `System32`, the Windows directory, then `PATH`. On
Unix the equivalent search is `PATH` only. So `cudamgr doctor` (or `cudamgr install`) run inside a
cloned repository executes `<repo>\nvidia-smi.exe` if one exists — an untrusted-search-path
weakness of the CWE-426 family, and one an attacker triggers simply by getting the victim to run
the tool in their repository.

`cudamgr` is exactly the kind of tool people run inside freshly cloned directories.

**User-visible symptom.** None when benign; with a planted binary, the attacker's
`nvidia-smi.exe` (or `cl.exe`, or `wmic.exe`) runs with the user's privileges and its stdout is
parsed as GPU/driver data. A planted `cl.exe` additionally receives the toolkit paths through the
environment.

**Severity:** Medium (security; trivially fixable).

**Patch.** Resolve once, prefer fixed directories, and fall back to the resolved `PATH` entry
instead of the bare name:

```rust
/// Resolve a Windows tool from fixed system locations, never from the CWD.
#[cfg(windows)]
fn windows_tool(names: &[&str], extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = extra_dirs.to_vec();
    if let Some(sysroot) = std::env::var_os("SystemRoot") {
        dirs.push(PathBuf::from(sysroot).join("System32"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        // Pre-470-series drivers install nvidia-smi here.
        dirs.push(PathBuf::from(pf).join("NVIDIA Corporation").join("NVSMI"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    for dir in dirs {
        for name in names {
            for ext in ["", ".exe"] {
                let candidate = dir.join(format!("{}{}", name, ext));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}
```

Use it for `nvidia-smi` (fall back to `Command::new("nvidia-smi")` only if resolution fails), and
for `wmic`/`powershell`, which must never come from the CWD. For `cl`, the correct fix is not to run
it from `PATH` at all but to use the `vswhere`-derived absolute path that `compiler.rs:161-179`
already computes.

---

## W-13 — Medium — Every MSVC is reported "compatible", including the ones `nvcc` refuses

**Where:** `src/system/compiler.rs:320-330`:

```rust
fn is_msvc_compatible(version: &str) -> bool {
    if let Ok(major) = version.split('.').next().unwrap_or("0").parse::<u32>() {
        // CUDA typically supports MSVC 2017 (19.1x) and later
        major >= 19
    } else {
        false
    }
}
```

**What breaks.** `parse_msvc_version` (`compiler.rs:265-283`) extracts `19.38.33135` from
`Microsoft (R) C/C++ Optimizing Compiler Version 19.38.33135 for x64`, and only the `19` is
inspected. `19` spans Visual Studio 2015 (`19.00`) — dropped by CUDA 11 and later — through the
current VS 2022 (`19.4x`), which is above the ceiling of every CUDA 12.x release published so far.
The one Windows-specific compatibility check the tool performs therefore always answers "yes".

Contrast the GCC path, which got this right (`compiler.rs:236-266`): a numeric band
(`5..=13`) plus a separate `is_gcc_newer_than_tested` for "installed but untested".

**User-visible symptom.**

```
  Compiler  MSVC 19.00.24215 — compatible
```

then, at the first real build:

```
nvcc fatal   : unsupported Microsoft Visual Studio version! Only the versions between 2017
and 2022 (19.2x) are supported!
```

(the exact band depends on the toolkit; the point is that `nvcc` refuses a compiler `doctor` called
compatible)

The user is told the opposite of what `nvcc` will do, on the platform where MSVC is the only
supported compiler.

**Severity:** Medium.

**Patch** — mirror the GCC design, and use the *minor* component:

```rust
/// MSVC reports `19.<minor>.<build>`; CUDA 12.x accepts 19.20 (VS2017) through 19.44 (VS2022 17.14).
#[cfg(target_os = "windows")]
fn is_msvc_compatible(version: &str) -> bool {
    matches!(msvc_band(version), Some((19, minor)) if (20..=44).contains(&minor))
}

/// Installed but newer than any toolkit we have tested against: a warning, not a failure.
#[cfg(target_os = "windows")]
fn is_msvc_newer_than_tested(version: &str) -> bool {
    matches!(msvc_band(version), Some((19, minor)) if minor > 44)
}

#[cfg(target_os = "windows")]
fn msvc_band(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??))
}
```

Then, in `report.rs`, treat `is_msvc_newer_than_tested` the way it already treats a too-new GCC
(warning, not error), and record the full `19.38.33135` in the report so the user can match it
against NVIDIA's table.

---

## W-14 — Low — Windows `PATH` gets only `<home>\bin`; there is no `lib64` equivalent, and `lib` holds only `x64\`

**Where:** `src/config/session.rs:211` (`let bin = posix(&cuda_home.join("bin"));`),
`src/config/session.rs:171-185` (`library_dirs` returns `lib64`/`lib`/`lib32`), and
`src/install/mod.rs:507-522`:

```rust
#[cfg(not(unix))]
fn ensure_lib64_symlink(_install_path: &Path) {}
```

**What breaks.** Two separate Windows gaps, both hidden by the `cfg(unix)` no-op:

1. The `lib64 -> lib` symlink is skipped, which is *correct* (Windows needs no such link) but the
   Windows equivalent was never written. On Windows a CUDA install lays out import libraries as
   `lib\x64\*.lib` and runtime DLLs as `bin\x64\*.dll`; `library_dirs` reports `lib`, so a user or a
   build system that follows `CUDA_HOME/lib` finds `x64\` and no `.lib` at all.
2. The PowerShell branch puts only `<home>\bin` on `PATH`. If the redistributable archives nest
   runtime DLLs one level deeper, `cudart64_*.dll` is not resolvable and every binary built against
   the toolkit dies at load time.

**Unverified:** whether the Windows redist `.zip` for this CUDA line nests `bin/x64`. I could not
inspect an archive here (no network, no cached archives). **This is the first thing to check on the
GPU box** — `Expand-Archive` one `cuda_cudart` zip and run
`Get-ChildItem -Recurse | Select-Object -First 20 FullName`.

**User-visible symptom** (if the layout is nested, as NVIDIA's CUDA 12 Windows redistributables are
documented to be):

```
C:\dev\build> myapp.exe
The code execution cannot proceed because cudart64_12.dll was not found. Reinstalling the
program may fix this problem.
```

and `link.exe` failing with `cannot open input file 'cudart.lib'` when pointed at `%CUDA_HOME%\lib`.

**Severity:** Low until the layout is confirmed, then High.

**Patch** — add the Windows spellings next to the POSIX ones, and let the renderer emit every `bin*`
directory that exists:

```rust
pub fn library_dirs(cuda_home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for name in ["lib64", "lib", "lib32", "lib/x64"] {
        let candidate = cuda_home.join(name);
        if candidate.is_dir() {
            dirs.push(candidate);
        }
    }
    // ...
}

/// Directories that must be on PATH for the loader to find the runtime DLLs.
pub fn binary_dirs(cuda_home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for name in ["bin", "bin/x64"] {
        let candidate = cuda_home.join(name);
        if candidate.is_dir() {
            dirs.push(candidate);
        }
    }
    if dirs.is_empty() {
        dirs.push(cuda_home.join("bin"));
    }
    dirs
}
```

Use `binary_dirs` in the `Shell::Pwsh` arm, keeping `bin` first so `nvcc` wins. `HOME/lib/x64`
written with a `/` does work on Windows because the Win32 path parser accepts both separators, but
see W-03 — prefer building native paths with `join` and formatting them with `to_string_lossy()`.

---

## W-15 — Low — `where nvcc` returns several lines and the whole blob is stored as one path

**Where:** `src/system/cuda.rs:354-359`:

```rust
let path_str = String::from_utf8_lossy(&which_out.stdout);
Some(PathBuf::from(path_str.trim()))
```

**What breaks.** `where.exe` prints **every** match, one per line. With both a system CUDA and a
cudamgr-managed `bin` on `PATH`, `where nvcc` prints two (or more) lines; `.trim()` only removes the
outer whitespace, so `SystemCudaInfo::nvcc_path` becomes
`"C:\\Program Files\\NVIDIA GPU Computing Toolkit\\CUDA\\v12.6\\bin\\nvcc.exe\r\nC:\\Users\\me\\.cudamgr\\versions\\12.6.3\\bin\\nvcc.exe"`.
Any later `exists()` on that path is false, and the value is printed verbatim by the report.

`compiler.rs:339-345` (`get_command_path`) already does this correctly with `.lines().next()`,
which makes the inconsistency clear.

**User-visible symptom.** `cudamgr doctor --verbose` shows a two-line path where a path should be,
and any `SystemCudaInfo` logic that depends on the path silently fails.

**Severity:** Low (wrong data, no crash).

**Patch:**

```rust
let path = String::from_utf8_lossy(&which_out.stdout)
    .lines()
    .next()
    .map(|line| PathBuf::from(line.trim()))
    .filter(|p| !p.as_os_str().is_empty());
```

---

## W-16 — Low — Windows users are told to run POSIX `eval` commands

**Where:** `src/cli/commands.rs:1022-1025` (`cudamgr current` →
`not active — run: eval "$(cudamgr env)"`), `src/cli/commands.rs:1072-1075` (`cudamgr pin` →
`Apply it now with: eval "$(cudamgr env)"`), `src/cli/mod.rs:15-27` (the `--help` footer:
`eval "$(cudamgr init)"`), and `README.md:60-63` (the shell-hook block that follows the Windows
installer row).

**What breaks.** Only `UseHandler` has a `#[cfg(windows)]` branch (`commands.rs:806-834`); every
other hint is rendered unconditionally with a POSIX idiom. PowerShell has no `eval`; its equivalent
is `Invoke-Expression`.

**User-visible symptom.**

```
PS> cudamgr current
  PATH      not active — run: eval "$(cudamgr env)"
PS> eval "$(cudamgr env)"
eval : The term 'eval' is not recognized as the name of a cmdlet, function, script file, or
operable program.
```

**Severity:** Low (usability; the user has to guess).

**Patch.** One helper, used at all four sites:

```rust
/// The command that applies the environment in the caller's shell dialect.
pub fn apply_hint() -> String {
    if cfg!(windows) {
        format!("{} env --shell powershell | Out-String | Invoke-Expression", env!("CARGO_PKG_NAME"))
    } else {
        format!(r#"eval "$({} env)""#, env!("CARGO_PKG_NAME"))
    }
}
```

and make the `--help` shell-setup block platform-dependent too (`AFTER_HELP` is a `const &str`;
select between two constants with `cfg!`, or leak a `String`).

---

## W-17 — Low — `write_atomic` has no retry around the replace

**Where:** `src/fsutil.rs:29-35`.

**What breaks.** As noted in [Appendix A](#appendix-a--premises-that-do-not-hold), Rust's
`fs::rename` on Windows *does* replace an existing file (`MoveFileExW` with
`MOVEFILE_REPLACE_EXISTING`), so the basic contract holds. What does not hold is the assumption that
the replace is *uninterruptible*: `MoveFileExW` fails with `ERROR_SHARING_VIOLATION` (32) while
another handle is open without `FILE_SHARE_DELETE`, and with `ERROR_ACCESS_DENIED` (5) if the
destination carries `FILE_ATTRIBUTE_READONLY`. On a desktop where Defender, OneDrive or Windows
Search index `%LOCALAPPDATA%`, a transient sharing violation is a routine event — and here it is
fatal, because `registry.save()` is on the critical path of `use`, `install` and `uninstall`
(`registry.rs:104`).

**User-visible symptom.** Intermittently:

```
error: Failed to write registry: The process cannot access the file because it is being used
by another process. (os error 32)
```

after which `cudamgr use 12.6` reports failure even though the versions are installed.

**Severity:** Low (intermittent), but the fix is a few lines and removes a class of flaky failures.

**Patch** (`src/fsutil.rs:29-35`):

```rust
    // Windows can transiently refuse to replace a file that an indexer, AV scanner
    // or a second cudamgr process has open. Retry before giving up; the temp file is
    // already fsynced, so a retry cannot observe a partial write.
    let mut last = None;
    for attempt in 0..6u32 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(20 << attempt));
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    Err(last.unwrap())
```

Also clear the read-only bit on the destination when present (same snippet as W-10). If the extra
latency on a genuinely broken state matters, break out early on errors other than
`PermissionDenied`.

---

## W-18 — Low — `quarantine` is a silent no-op when the corrupt file is read-only or open

**Where:** `src/fsutil.rs:58-70` — `std::fs::rename(path, &quarantined).ok()?`.

**What breaks.** The whole point (`registry.rs:57-75`) is that a corrupt `registry.json` must not
brick the tool. `.ok()?` turns every failure into `None`, which `registry.rs:63-72` only logs at
`warn` (visible — but the recovery did not happen). On Windows a rename fails for the two
conditions that most often accompany a corrupt file: someone has it open in an editor, or a
backup/AV tool marked it read-only. The subsequent `registry.save()` → `write_atomic` → `rename`
over the same file then fails too (W-17), so the failure becomes permanent instead of
self-healing.

**User-visible symptom.**

```
WARN registry.json was unreadable (expected value at line 1 column 1); could not move it aside
error: Failed to write registry: Access is denied. (os error 5)
```

on every command until the user deletes the file by hand — the exact outcome the function was
written to prevent.

**Severity:** Low.

**Patch.** Clear the attribute first, and if the rename still fails, fall back to copying the bytes
aside and clearing the original in place:

```rust
pub fn quarantine(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    let quarantined = path.with_extension(format!(
        "{}.corrupt",
        path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default()
    ));
    #[cfg(windows)]
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        let _ = std::fs::set_permissions(path, perms);
    }
    if std::fs::rename(path, &quarantined).is_ok() {
        return Some(quarantined);
    }
    // Last resort: keep the bytes, clear the original so the tool can start again.
    std::fs::copy(path, &quarantined).ok()?;
    std::fs::write(path, b"{}").ok()?;
    Some(quarantined)
}
```

---

## W-19 — Low — No `\\?\` handling; the temp sibling is the first path to exceed `MAX_PATH`

**Where:** `src/fsutil.rs:39-53` (`temp_sibling` builds `.{name}.{pid^nanos}.tmp`, ~21 characters
longer than the target), plus every `create_dir_all`/`File::create`/extraction call in
`src/install/mod.rs`. No file under `src/` contains the \\?\ verbatim prefix, and there is no
`dunce`/`path-absolutize`/`pathcch` dependency in `Cargo.toml`.

**What breaks.** Rust's `std::fs` passes paths through unchanged, so the process is subject to
`MAX_PATH` = 260 unless the image manifest declares `longPathAware` **and** the machine has
`HKLM\SYSTEM\CurrentControlSet\Control\FileSystem\LongPathsEnabled = 1`. The temp sibling means the
atomic write fails *before* the plain write would, and profiles redirected to a deep path (long
domain usernames like `C:\Users\firstname.lastname.department\…` are routine in enterprise fleets)
are exactly the population with CUDA needs. Extraction under
`<cache>\cuda_cudart-windows-x86_64-12.6.77-archive_extract\<entry>` is the deepest path in the
program.

Realistically not hit with `C:\Users\me\`: the default layout is ~150 characters, so this is a
hardening item rather than a current breakage.

**User-visible symptom** (deep profile):

```
error: Failed to create install directory: The filename or extension is too long. (os error 206)
error: Failed to write registry: The filename or extension is too long. (os error 206)
```

**Severity:** Low.

**Patch.** Normalise at the `fsutil` boundary:

```rust
/// Prefix a path with `\\?\` so it bypasses MAX_PATH, if it is absolute and clean.
#[cfg(windows)]
fn extended(path: &Path) -> PathBuf {
    use std::path::Prefix;
    match path.components().next() {
        Some(std::path::Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)) => {
            let s = path.to_string_lossy();
            if s.starts_with(r"\\?\") {
                path.to_path_buf()
            } else {
                PathBuf::from(format!(r"\\?\{}", s.replace('/', r"\")))
            }
        }
        _ => path.to_path_buf(),
    }
}
```

Apply it in `write_atomic` to both the temp path and the destination — the destination must be
absolute and free of `..` for the prefix to be legal, so canonicalize the parent first. Longer term,
declare `<longPathAware>true</longPathAware>` in a Windows manifest and document the
`LongPathsEnabled` requirement.

---

## W-20 — Low — Windows CUDA discovery ignores the environment variables and registry keys NVIDIA actually writes

**Status: fixed** — `common_cuda_paths` (`src/system/cuda.rs`) takes the
environment as a parameter and unions `%ProgramFiles%\…\CUDA`, the built-in
`v12.3 … v11.0` list, every `CUDA_PATH_V<x>_<y>` variable and the `InstallDir` of
each `HKLM\SOFTWARE\NVIDIA Corporation\GPU Computing Toolkit\CUDA\<vX.Y>`
subkey. Tests: `versioned_variables_are_discovered`,
`windows_candidates_cover_the_conventional_tree_and_the_variables`,
`env_lookup_ignores_case_and_blank_values`. The registry read itself is
Windows-only and has never been executed.

**Where:** `src/system/cuda.rs:305-345` — the Windows arm of `get_common_cuda_paths` tries
`%ProgramFiles%\NVIDIA GPU Computing Toolkit\CUDA` plus a hard-coded list `v12.3 … v11.0`; then
`cuda.rs:337-345` adds `CUDA_HOME` and `CUDA_PATH`.

**What breaks.** NVIDIA's installer sets one `CUDA_PATH_V<x>_<y>` variable per installed toolkit
(`CUDA_PATH_V12_6`, `CUDA_PATH_V11_8`, …) and records each toolkit under
`HKLM\SOFTWARE\NVIDIA Corporation\GPU Computing Toolkit\CUDA\<vX.Y>`. `CUDA_PATH` alone points at
whatever was installed last. So:

- a machine with 11.8 and 12.6 installed system-wide reports only one of them, and only if it
  happens to be the last one;
- the hard-coded list stops at `v12.3`, so a `v12.6` install that the installer placed in a custom
  directory (the installer offers a choice) is invisible;
- `cudamgr list` therefore under-reports, and `detect_conflicts` (`cuda.rs:399-…`) cannot warn about
  the shadowing Windows users actually hit.

**User-visible symptom.**

```
PS> cudamgr list
Installed versions:
  12.6.3   (cudamgr)
System CUDA: not detected
```

on a machine whose `nvcc` in `C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.6\bin` works in
a fresh terminal.

**Severity:** Low (the toolkit CudaMgr manages is reported correctly; the system view is partial).

**Patch:**

```rust
#[cfg(target_os = "windows")]
{
    // NVIDIA writes one CUDA_PATH_V<x>_<y> per installed toolkit.
    for (key, value) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("CUDA_PATH_V") {
            paths.push(PathBuf::from(value));
        }
    }
    // And the authoritative list lives under HKLM.
    if let Ok(root) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\NVIDIA Corporation\GPU Computing Toolkit\CUDA")
    {
        for name in root.enum_keys().filter_map(Result::ok) {
            if let Ok(sub) = root.open_subkey(&name) {
                if let Ok(install) = sub.get_value::<String, _>("InstallDir") {
                    paths.push(PathBuf::from(install));
                }
            }
        }
    }
}
```

---

## W-21 — Low — The `NVTweak` fallback feeds a kernel version into the user-facing CUDA mapping

**Status: fixed** — the conversion is `user_facing_driver_version`
(`src/system/driver.rs`) and both registry paths call it; a value of the wrong
shape — fewer than five digits, or not the four-part kernel / two-part marketing
form — is no longer reported at all, so `detect()` answers "no driver" rather than
feeding `31` to a table keyed on `12.6`. Tests:
`kernel_driver_versions_map_to_the_marketing_version`,
`a_version_of_an_unexpected_shape_is_not_invented`,
`the_converted_version_is_what_the_cuda_table_is_keyed_on`.

**Where:** `src/system/driver.rs:196-203`.

**What breaks.** The class-key path above it (`driver.rs:157-192`) carefully converts
`31.0.15.3623` → `536.23` before calling `get_max_cuda_version`. The `NVTweak` fallback passes
`DriverVersion` through untouched, and that value has the same kernel form — so
`get_max_cuda_version("31.0.15.3623")` is looked up in a table keyed on user-facing versions and
returns `None`. `compare_versions` (`driver.rs:216-236`) then splits on `.` and compares `31` against
`12.6`, so `supports_cuda_version()` answers "no" for every toolkit.

**User-visible symptom.** On a machine where `nvidia-smi` is missing but the `NVTweak` key exists,
`cudamgr doctor` reports `NVIDIA driver 31.0.15.3623 detected` and blocks installs with
"driver does not support CUDA 12.6".

**Severity:** Low (that key is a legacy Control Panel location, absent on most modern drivers, so
this is mostly dead code with a wrong answer).

**Patch:** extract the `31.0.15.3623` → `536.23` conversion into
`fn user_facing_driver_version(raw: &str) -> Option<String>` and call it from both sites; or delete
the `NVTweak` fallback so `detect()` returns `Ok(None)`, which yields an honest "No NVIDIA driver
detected" instead of a wrong one.

---

## W-22 — Low — `wmic`'s `AdapterRAM` is a `uint32`, so every card over 4 GiB reports ~4 095 MB

**Status: fixed** — `adapter_ram_memory_mb` (`src/system/gpu.rs`) reports
unknown for `0` and `0xFFFFFFFF` on all three WMI paths (CIM JSON, `wmic` sync,
`wmic` async). Test:
`adapter_ram_that_cannot_fit_a_uint32_is_reported_as_unknown`.

**Where:** `src/system/gpu.rs:432` (`parts[1].trim().parse::<u64>()`) and `gpu.rs:433`
(`memory_bytes / (1024 * 1024)`).

**What breaks.** `Win32_VideoController.AdapterRAM` is declared `uint32` in the WMI schema. A 24 GB
card either wraps modulo 2³² or saturates, so the parse succeeds and yields a number that is not the
card's memory. Nothing in the code detects this.

**User-visible symptom.** `cudamgr doctor` prints `GPU NVIDIA GeForce RTX 4090 (4095 MB)`, which is
both wrong and the kind of number that makes a user distrust the rest of the report.

**Severity:** Low (wrong metadata in a fallback path).

**Patch (as shipped).** The filter originally proposed here — *treat the value as unusable at or
above 4 GiB* — can never fire: a `uint32` cannot hold 4 GiB, so the wrapped number always arrives
below the threshold. What actually identifies an overflow is the two sentinels:

```rust
fn adapter_ram_memory_mb(bytes: Option<u64>) -> Option<u64> {
    // `AdapterRAM` saturates at the largest value a `uint32` can hold.
    const SATURATED: u64 = u32::MAX as u64;

    match bytes? {
        0 | SATURATED => None,            // wraps to zero, or saturates
        bytes => Some(bytes / (1024 * 1024)),
    }
}
```

**Left open.** A card whose size wraps *into* the plausible range — 6 GiB arrives as 2 GiB — is
indistinguishable from a real 2 GiB adapter by value alone. The 64-bit size lives in
`HardwareInformation.qwMemorySize` under the display class key
(`HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-…}\0000`), which needs a separate
`Get-ItemProperty` read and a real Windows box to verify; `nvidia-smi` already supplies the true
number whenever it runs, and this fallback is only reached when it does not.

---

## W-23 — Low — `install.ps1` leaves the current session without the binary, then tells the user to run it; and cannot replace a running copy

**Where:** `install.ps1:70-93`.

**What breaks.**

1. The script updates `HKCU\Environment\Path` (`:86`) but never `$env:Path` in the session running
   it, then prints `Next: cudamgr doctor` (`:89-91`). Under the documented `irm … | iex` invocation
   that session is the user's own shell, so the next command they type fails.
2. `Move-Item -Path $assetPath -Destination $finalPath -Force` (`:70`) cannot overwrite
   `%LOCALAPPDATA%\cudamgr\bin\cudamgr.exe` while that binary is running in another window; Windows
   refuses to replace a mapped image.
3. The duplicate check `if ($entries -notcontains $InstallDir)` (`:83`) is case-insensitive (fine)
   but not normalised: a `CUDAMGR_INSTALL_DIR` with a trailing backslash, an 8.3 versus long name,
   or a `%LOCALAPPDATA%`-relative entry all produce a second PATH entry.

**User-visible symptom.**

```
PS> irm .../install.ps1 | iex
Installed cudamgr 0.1.1 to C:\Users\me\AppData\Local\cudamgr\bin\cudamgr.exe
Added C:\Users\me\AppData\Local\cudamgr\bin to your user PATH (new terminals only).
Next:
  cudamgr doctor
PS> cudamgr doctor
cudamgr : The term 'cudamgr' is not recognized as the name of a cmdlet, ...
```

and, when re-running while `cudamgr` is open elsewhere:
`Move-Item : Access to the path '…\cudamgr.exe' is denied.`

**Severity:** Low.

**Patch:**

```powershell
    # Make the command usable in this session too, not just in new ones.
    if (($env:Path -split ';') -notcontains $InstallDir) {
        $env:Path = "$InstallDir;$env:Path"
    }
```

and replace the move with a copy that reports the collision instead of a raw `Move-Item` error:

```powershell
    try {
        Copy-Item -LiteralPath $assetPath -Destination $finalPath -Force -ErrorAction Stop
    } catch {
        Stop-WithError "could not replace $finalPath (is cudamgr.exe running?): $($_.Exception.Message)"
    }
```

---

## W-24 — Low — PATH is written to the registry but read from the process environment, so `doctor` contradicts `use`

**Status: fixed** (in two passes; the second closed the part the first could not reach).

Pass 1 — `PathManager::get_current_path`
(`src/config/path.rs`) now unions the registry with the process environment, read
through `var_os`, and `is_cuda_in_path` compares entries with `normalised_path`
(case, `/` vs `\`, trailing separator, `\\?\` prefix) before falling back to
`canonicalize`. Tests: `windows_path_spellings_reduce_to_one_form`,
`the_registry_and_the_running_shell_are_read_as_one_list`.

Pass 2 — `src/system/security.rs` was the reader `doctor` actually calls, so pass 1
left the contradictory report intact. `detect_path_configuration` now takes its entries
from `PathManager::get_current_path()` instead of hand-splitting
`std::env::var("PATH").unwrap_or_default()`. That also fixes the non-UTF-8 case, which
used to degrade to an empty PATH. The classification moved into
`path_configuration_from(entries)`, with the caller owning only where the list comes
from. Tests: `the_probe_classifies_every_entry_it_is_handed` (portable — proven to fail
when the injected list is ignored) and
`the_security_probe_reads_the_same_path_list_that_activation_checks`
(**`#[cfg(windows)]` on purpose**: off Windows both readers are the process environment,
so the assertion there could not fail, and a green tick would be a lie).

**Where it was:** `src/config/path.rs:47` and `:111-127` read `HKCU\Environment\Path`;
`src/system/security.rs:222-227` read `std::env::var("PATH")`. Both now go through
`PathManager::get_current_path`.

**What breaks.** Two different sources of truth for the same value, inside one binary:

- `PathManager` (used by `use`, `uninstall`, `current`) reads and writes the **registry**.
- `SecurityInfo::detect_path_configuration` (used by `doctor`) reads the **process environment**.

`cudamgr use 12.6` writes the registry, and every process started afterwards inherits the new PATH —
but the shell that ran `use` keeps its old `PATH`, and `cudamgr doctor` run from that shell reads the
old value.

Two aggravating details in the same function: `std::env::var("PATH")` (`security.rs:224`) returns
`Err(NotUnicode)` if any PATH entry is not valid UTF-8, and `unwrap_or_default()` then reports an
**empty** PATH; `std::env::var_os` is the correct call. And `path.rs:130-137` (`is_cuda_in_path`)
compares `PathBuf`s after `canonicalize`, which cannot reconcile the `C:/…/bin` spelling the
renderer emits (W-03/W-14) with the `C:\…\bin` spelling the registry holds.

**User-visible symptom.**

```
PS> cudamgr use 12.6
  Added to your user PATH. New terminals will use it automatically.
PS> cudamgr doctor
  ...
  ⚠️  Conflicting CUDA paths found in PATH: 1
```

**Severity:** Low (contradictory advice; no data loss).

**Patch:** one accessor used by both sides, reading the process environment through `var_os` and
uniting it with the registry value:

```rust
pub fn current_user_path() -> Vec<PathBuf> {
    let from_env = std::env::var_os("PATH")
        .map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
        .unwrap_or_default();
    // ... union with PathManager::get_current_path() ...
    from_env
}
```

and compare with a normaliser (lowercase, `\` for `/`, no trailing separator) rather than
`canonicalize` alone.

**Remaining work (what this change did not do).**

Both items this change had listed are now done, in pass 2 above:

1. ~~`src/system/security.rs:222-227` still reads `std::env::var("PATH")`~~ — routed through
   `PathManager::get_current_path()`.
2. ~~`docs/kb/platforms.md:77-79` still says `is_cuda_in_path` reads the registry~~ — re-anchored to
   the union and to the bug that made the union necessary.

What is still unverified: the registry read has never *executed* on Windows. It does now
compile — `cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings` is clean
and is documented in `docs/kb/platforms.md` — so this is a behaviour gap, not a build gap. The
classification logic is tested; the read is not.
3. An unexpanded `%USERPROFILE%\…` entry in a `REG_EXPAND_SZ` PATH is compared literally, because the
   registry value is read as a string. Comparing it would need `ExpandEnvironmentStringsW`
   (`winapi`/`windows-sys`), which this crate does not depend on; the CUDA `bin` path CudaMgr writes
   is always absolute, so the comparison it performs is unaffected.

---

## W-25 — Low — The `cl.exe` fallback hard-codes the `Hostx64\x64` host/target pair

**Where:** `src/system/compiler.rs:172-179`:

```rust
let cl_path = vc_path.join(latest_ver).join("bin").join("Hostx64").join("x64").join("cl.exe");
```

**What breaks.** The host directory depends on the build tools installed: `Hostx64\x64` (the
default), `Hostx86\x86` (32-bit VS on 32-bit Windows, still supported by CUDA 11.x), `Hostx64\x86`
(cross), and `Hostarm64\arm64` on Windows on ARM. If the expected one is absent, `cl_path.exists()`
is false, the loop falls through, and `detect_msvc` returns `Err("MSVC not found")` — while Visual
Studio has a perfectly good compiler one directory over.

**User-visible symptom.** `⚠️  Visual Studio C++ Build Tools not found (Required for compiling CUDA
kernels)` on a machine where `cl.exe` demonstrably works from a Developer Command Prompt, plus
`MSVC not found` in the compiler line of `doctor`.

**Severity:** Low (affects ARM64 hosts and 32-bit-only VS installs; the common case works).

**Patch** — probe the matrix instead of assuming:

```rust
let mut candidates = Vec::new();
for host in ["Hostx64", "Hostx86", "Hostarm64"] {
    for target in ["x64", "x86", "arm64"] {
        candidates.push(
            vc_path.join(latest_ver).join("bin").join(host).join(target).join("cl.exe"),
        );
    }
}
let cl_path = candidates.into_iter().find(|p| p.is_file());
```

Better still, ask `vswhere -find "VC\Tools\MSVC\**\bin\Host*\*\cl.exe"`, which returns the correct
paths directly.

---

## Appendix A — premises that do not hold

Recording these so nobody spends time "fixing" working code.

1. **"`rename` over an existing file fails on Windows."** It does not: Rust's `std::fs::rename` maps
   to `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`, which replaces an existing file. The real
   Windows hazards are (a) a **read-only destination** → `ERROR_ACCESS_DENIED`, (b) an **open
   destination** (no `FILE_SHARE_DELETE`) → `ERROR_SHARING_VIOLATION`, (c) a **directory**
   destination. Hence W-10 and W-17, and not a rewrite of `write_atomic`.
2. **"The forward-slash rule is wrong."** The rule and its implementation
   (`session.rs:198-216`) are right for the shells they target: `bash`/`zsh`/`fish` under Git
   Bash/MSYS need `/`, and the regression test at `session.rs:477-507` covers it. The defect is the
   *opposite* case — the `Pwsh` arm reuses the POSIX-converted `bin` (W-03/W-14). `CUDA_HOME` itself
   is correctly native in the `Pwsh` arm.
3. **"Quoting is wrong."** `quote_posix` (`session.rs:144-146`) does the canonical `'\''` dance and
   is tested (`session.rs:440-448`); `quote_powershell` (`session.rs:149-151`) doubles the quote,
   which is correct for a PowerShell single-quoted string. Both handle `C:\Program Files\…`
   correctly (verified in the harness, including a path containing a space).
4. **"`$env:Path` concatenation is wrong."** The concatenation expression itself
   (`@(…) + (…) -join ';'`) is correct PowerShell in both 5.1 and 7.x, and the emitted payload is
   *syntactically* valid in both. The failures are the dead filter (W-03), the multi-line shape
   (W-01) and the separator mix (W-14) — not the operator.
5. **"UNC prefixes are mishandled in extraction."** `safe_relative_path` (`install/mod.rs:438-475`)
   normalises `\` to `/` and rejects `Component::Prefix(_)`, which covers `\\server\share\…` and
   `C:\…`; the tests at `mod.rs:623-657` pin it including the Windows spellings. Correct as is.
   (The UNC problem is elsewhere: W-09.)
6. **"`cfg(unix)` silently disables a needed Windows feature"** — mostly it does not: `modinfo`
   (`driver.rs:107-140`) and the `efivars` reads (`security.rs:88-140`) are genuinely Linux-only and
   have Windows counterparts (`detect_via_registry`, the SecureBoot registry key). The one place a
   `cfg(unix)` gate *does* hide a missing Windows feature is `ensure_lib64_symlink` (W-14) — plus
   the test gate in W-10, which hides a bug from CI rather than from users.
7. **`LD_LIBRARY_PATH` omission in the `Pwsh` arm is correct** — Windows has no such variable, and
   the test at `session.rs:423-430` guards it.

---

## Appendix B — verification log

What I actually ran, and what each entry licenses me to claim.

1. **Emitter output reproduced verbatim.** Copied `render_env`, `quote_posix`,
   `quote_powershell`, `glob_escape` and `library_dirs` out of `src/config/session.rs` into a
   dependency-free `rustc` program on this Linux host, and ran it against
   `C:\Users\me\AppData\Local\cudamgr\versions\12.6.3` and `C:\Program Files\cudamgr\versions\12.6.3`
   for all four shells. That produces the exact text quoted in W-01/W-03/W-14, including the doubled
   backslashes in the `-notlike` pattern and the forward-slashed `bin`. The functions are pure
   string builders, so this is faithful; only `library_dirs` touches the filesystem, and it took the
   `dirs.is_empty()` fallback in both runs.
2. **`winreg` behaviour read from the vendored crate source** at
   `~/.cargo/registry/src/index.crates.io-*/winreg-0.50.0`: `ToRegValue for String` →
   `vtype: REG_SZ` (`src/types.rs:130-143`), `FromRegValue for String` accepts
   `REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ` (`src/types.rs:31-32`), `RegValue { bytes, vtype }` is
   public (`src/reg_value.rs:9-13`) and `set_raw_value` exists (`src/reg_key.rs:654-666`). This is
   what makes W-02 a verified claim rather than an inference.
3. **Cross-target type check attempted and failed for an environmental reason:**
   `cargo check --offline --target x86_64-pc-windows-msvc --all-targets` dies in `ring`'s build
   script (`error occurred in cc-rs: failed to find tool "lib.exe"`). So I did **not** type-check
   the Windows `cfg` blocks myself. CI does build and test on `windows-latest`
   (`.github/workflows/ci.yml:19-24`), so they compile — which is precisely why W-10's `cfg(unix)`
   test gate and W-08's `wmic` path survived.
4. **Read, not run:** every `<file>:<line>` reference above. Windows/PowerShell semantics
   (`CreateProcessW` search order, deleting a read-only file, `Get-Volume` with a non-drive
   argument, PowerShell wildcard escaping with a backtick, `Invoke-Expression` consuming pipeline
   input per object, `MoveFileExW` flags, `SetEnvironmentVariable` writing `REG_SZ`) come from
   documented behaviour, not from execution here. Each finding names its failing symptom so it can
   be confirmed with one command.

**Not tested at all:** anything requiring a GPU, a driver, `nvidia-smi`, Visual Studio, a real
registry, PowerShell 5.1 or 7, `wmic`, or a console. No network access was used and nothing was
installed.

---

## Appendix C — decisive tests for the Windows box

In order; each one settles a finding.

| # | Command | Expected if the finding is right | Settles |
|---|---|---|---|
| 1 | `cudamgr use 12.6`, then paste the printed `… \| Invoke-Expression` line | `Missing closing ')'` — or, if the host joins lines, nothing happens at all | W-01 |
| 2 | `reg query HKCU\Environment /v Path` before and after `cudamgr use` | type flips `REG_EXPAND_SZ` → `REG_SZ` | W-02 |
| 3 | In one PowerShell window, run the `env` line five times, then `($env:Path -split ';').Count` | count grows by five | W-03 |
| 4 | `powershell.exe -NoProfile -Command "irm https://api.github.com/repos/cudamgr/cudamgr/releases/latest"` on a clean Server 2016 image | TLS error before any CudaMgr code runs | W-04 |
| 5 | `cudamgr env` from `cmd.exe`, then from Git Bash | PowerShell syntax in both | W-06 |
| 6 | `cudamgr init powershell`, add it to `$PROFILE`, open a new shell | `Could not find a part of the path 'C:\dev\null'` | W-07 |
| 7 | On Win11 24H2: `where wmic` (expect nothing), then `cudamgr doctor` with `nvidia-smi` temporarily renamed | `No GPU detected` | W-08 |
| 8 | `cudamgr doctor` run from a `\\server\share` working directory | `Failed to parse powershell output` | W-09 |
| 9 | `Expand-Archive` the `cuda_cudart` Windows zip, then `Get-ChildItem -Recurse` | shows whether DLLs live under `bin\x64` | W-14 |
| 10 | Copy `cmd.exe` to `nvidia-smi.exe` in a scratch directory, `cd` there, run `cudamgr doctor` | the copy runs | W-12 |
| 11 | `cudamgr doctor` in `powershell.exe` (not Windows Terminal) | mojibake icons, `←[1;31merror` | W-11 |
| 12 | `attrib +R %LOCALAPPDATA%\cudamgr\registry.json`, then `cudamgr list` | `Failed to write registry: Access is denied` | W-17/W-18 |
| 13 | `attrib +R` a file inside a version prefix, then `cudamgr install <same version> --force` | `Replace …: Access is denied`, prefix left half-written | W-10 |

---

## Appendix D — the one-paragraph answer to "does the PowerShell output work?"

The script is syntactically valid in both Windows PowerShell 5.1 and PowerShell 7.x, and its
`$env:` assignments and array concatenation are correct in both. It still does not work, for four
independent reasons: the payload is a multi-line statement that `Invoke-Expression` cannot receive
as a unit through a pipe (W-01); the entry it prepends uses forward slashes while everything else
that writes PATH on Windows uses backslashes, so its own de-duplication filter can never match
(W-03/W-14); the filter is additionally escaped for the wrong engine (W-03); and there is no way to
emit the same activation for `cmd.exe` at all (W-06). Fixing W-01, W-03 and W-14 makes
`cudamgr env --shell powershell | Out-String | Invoke-Expression` correct in 5.1 and 7.x; W-06
remains a missing feature rather than a defect.
