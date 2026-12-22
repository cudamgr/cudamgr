//! Resolving which CUDA version is active, and rendering the environment that
//! activates it.
//!
//! This is the heart of "switch versions", and it is deliberately pure: given a
//! working directory and a registry it decides what is active, and given an
//! install path it prints shell code. No process-wide `setenv`, which would be
//! invisible to the parent shell anyway, a CLI cannot change its caller's
//! environment, so it must *print* the change and let the shell apply it.

use crate::error::{ConfigError, CudaMgrResult, VersionError};
use std::path::{Path, PathBuf};

/// File that pins a CUDA version for a directory tree, like `.nvmrc`.
pub const VERSION_FILE: &str = ".cuda-version";

/// Shell dialects we know how to emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    Pwsh,
    /// Not a shell: the `KEY=value` format a CI runner reads from an env file.
    ///
    /// `cudamgr env --shell github >> "$GITHUB_ENV"` is the whole integration.
    /// It exists because parsing `export X='...'` out of the bash dialect is the
    /// kind of thing that works until a path contains a quote, and because the
    /// quoting in that dialect is *wrong* for this format: a file GitHub reads
    /// wants the literal value, so `export CUDA_HOME='/opt/cuda'` would install
    /// a path with quotes in it.
    Github,
}

impl Shell {
    /// Parse a shell name as typed on the command line.
    pub fn parse(name: &str) -> CudaMgrResult<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "bash" | "sh" => Ok(Shell::Bash),
            "zsh" => Ok(Shell::Zsh),
            "fish" => Ok(Shell::Fish),
            "powershell" | "pwsh" | "ps" => Ok(Shell::Pwsh),
            "github" | "gha" => Ok(Shell::Github),
            other => Err(ConfigError::Shell(format!(
                "Unsupported shell '{}'. Supported: bash, zsh, fish, powershell, github",
                other
            ))
            .into()),
        }
    }

    /// Best-effort detection from `$SHELL`, falling back to the platform default.
    pub fn detect() -> Self {
        if cfg!(windows) {
            return Shell::Pwsh;
        }
        match std::env::var("SHELL") {
            Ok(shell) => {
                let shell = shell.rsplit('/').next().unwrap_or_default();
                match shell {
                    "zsh" => Shell::Zsh,
                    "fish" => Shell::Fish,
                    _ => Shell::Bash,
                }
            }
            Err(_) => Shell::Bash,
        }
    }

    /// Canonical name, as accepted by `--shell`.
    pub fn name(&self) -> &'static str {
        match self {
            Shell::Bash => "bash",
            Shell::Zsh => "zsh",
            Shell::Fish => "fish",
            Shell::Pwsh => "powershell",
            Shell::Github => "github",
        }
    }
}

/// Where the active version came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionSource {
    /// An explicit `--version` argument.
    Explicit,
    /// A `.cuda-version` file found while walking up from the working directory.
    Pinned(PathBuf),
    /// The version recorded by `cudamgr use`.
    Global,
}

impl VersionSource {
    /// Short human description for `cudamgr current`.
    pub fn describe(&self) -> String {
        match self {
            VersionSource::Explicit => "specified on the command line".to_string(),
            VersionSource::Pinned(path) => format!("pinned by {}", path.display()),
            VersionSource::Global => "set by `cudamgr use`".to_string(),
        }
    }
}

/// Locate the nearest `.cuda-version` at or above `start`.
pub fn find_version_file(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(dir) = current {
        let candidate = dir.join(VERSION_FILE);
        if candidate.is_file() {
            return Some(candidate);
        }
        current = dir.parent();
    }
    None
}

/// Read the version pinned at or above `start`.
///
/// Blank lines and `#` comments are ignored, so a `.cuda-version` file can be
/// self-documenting.
pub fn read_pinned_version(start: &Path) -> CudaMgrResult<Option<(String, PathBuf)>> {
    let Some(file) = find_version_file(start) else {
        return Ok(None);
    };

    let contents = std::fs::read_to_string(&file)?;
    // A byte-order mark is invisible and breaks the only thing this file is for.
    // Notepad writes UTF-8 with a BOM, and so does PowerShell 5.1's
    // `Out-File -Encoding utf8`, which is what "create a .cuda-version" looks like on
    // Windows. Before this, the file named `\u{feff}13.5.1`, that matched nothing, and the
    // tool answered "CUDA 13.5.1, which is not installed. Installed: 12.6.3, 13.5.1":
    // the same version in both halves of one sentence.
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(&contents);
    let version = contents
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.to_string());

    match version {
        Some(version) => Ok(Some((version, file))),
        None => Err(VersionError::Resolution(format!(
            "{} exists but does not name a CUDA version",
            file.display()
        ))
        .into()),
    }
}

/// Write a `.cuda-version` file into `dir`.
pub fn write_pinned_version(dir: &Path, version: &str) -> CudaMgrResult<PathBuf> {
    if version.trim().is_empty() {
        return Err(
            VersionError::Resolution("Refusing to pin an empty version".to_string()).into(),
        );
    }
    let path = dir.join(VERSION_FILE);
    std::fs::write(&path, format!("{}\n", version.trim()))?;
    Ok(path)
}

/// Make a path safe to embed in a shell comment.
///
/// A comment ends at the newline, so a path containing one turns the rest of the
/// rendered script into commands. Proven on 21 December 2026: a HOME of
/// `/tmp/evil\nid > /tmp/PWNED\n#` made `eval "$(cudamgr env)"` run `id` and write
/// the output to a file. Control characters are replaced rather than escaped,
/// because a shell comment has no escape mechanism.
fn comment_safe(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// POSIX single-quote escaping: the only safe way to embed a path in shell code.
fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// PowerShell single-quote escaping (double the quote inside single quotes).
fn quote_powershell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Escape a literal path for use as a fish glob pattern.
/// The `string match` glob that removes every PATH entry under the install root.
///
/// `string match` treats its pattern as a **glob**, and a glob without wildcards
/// matches only the whole string. The pattern used to be `<root>/`, which matched
/// nothing, so nothing was ever removed: bash filtered with `grep -vF` and stayed
/// idempotent, while fish accumulated one `PATH` and one `LD_LIBRARY_PATH` entry
/// per directory change, because the hook runs on every `cd`. Verified by sourcing
/// the rendered `env` twice in real fish 4.8.1 (alpine) and counting the entries.
fn fish_filter_pattern(root: &str) -> String {
    format!("*{}*", glob_escape(&format!("{root}/")))
}

fn glob_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '*' | '?' | '\\' | '[' | ']') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Escape a literal path for PowerShell's `-like`/`-notlike` wildcard engine.
///
/// The escape character there is the backtick, and a backslash is an ordinary
/// character. Reusing [`glob_escape`] here doubled every separator in a Windows
/// path, so `'C:\\Users\\me\\...'` never matched `C:\Users\me\...` and the stale
/// entries it was meant to strip stayed on `PATH` forever.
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

/// `value` without trailing separators, so a pattern can append its own `\*`.
fn trim_trailing_separators(value: &str) -> &str {
    value.trim_end_matches(['\\', '/'])
}

/// Library directories that actually exist inside a CUDA install.
///
/// NVIDIA's redistributable archives place shared libraries in `lib/`, there
/// is no `lib64/`, unlike the `.run` installers. Hardcoding `lib64` here would
/// produce an environment where `libcudart.so` cannot be found at runtime, so
/// the directories are discovered rather than assumed.
pub fn library_dirs(cuda_home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for name in ["lib64", "lib", "lib32"] {
        let candidate = cuda_home.join(name);
        if candidate.is_dir() {
            dirs.push(candidate);
        }
    }
    if dirs.is_empty() {
        // An install that is not on disk yet: emit the conventional path so the
        // rendered script is still sensible.
        dirs.push(cuda_home.join("lib"));
    }
    dirs
}

/// Render shell code that activates `cuda_home`.
///
/// Any previously activated cudamgr install (anything under `versions_root`) is
/// removed from `PATH`/`LD_LIBRARY_PATH` first, so switching repeatedly cannot
/// stack stale entries.
pub fn render_env(cuda_home: &Path, versions_root: &Path, shell: Shell) -> String {
    // POSIX shells need forward slashes even when the host is Windows: inside a
    // single-quoted shell string a backslash is literal, so
    // `export PATH='C:\Users\me\.cudamgr\versions\12.6.3\bin'` silently
    // produces a PATH entry that does not resolve. Git Bash and MSYS users hit
    // exactly this, so paths are converted per shell rather than per host.
    let posix = |path: &Path| path.to_string_lossy().replace('\\', "/");

    let puts_posix = !matches!(shell, Shell::Pwsh);
    let home = if puts_posix {
        posix(cuda_home)
    } else {
        cuda_home.to_string_lossy().to_string()
    };
    let root = if puts_posix {
        posix(versions_root)
    } else {
        versions_root.to_string_lossy().to_string()
    };
    let bin = posix(&cuda_home.join("bin"));
    let lib_dirs = library_dirs(cuda_home);
    let lib = lib_dirs
        .first()
        .map(|p| posix(p))
        .unwrap_or_else(|| posix(&cuda_home.join("lib")));

    match shell {
        Shell::Bash | Shell::Zsh => {
            let root_q = quote_posix(&root);
            format!(
                r#"# cudamgr: activate CUDA at {home}
export CUDA_HOME={home_q}
export CUDA_PATH="$CUDA_HOME"
_cudamgr_path() {{ printf '%s' "${{1-}}" | tr ':' '\n' | grep -vF "$2" | paste -sd ':' - || true; }}
_cudamgr_rest="$({{ _cudamgr_path "${{PATH-}}" {root_q}; }})"
if [ -n "$_cudamgr_rest" ]; then export PATH={bin_q}:$_cudamgr_rest; else export PATH={bin_q}; fi
_cudamgr_libs="$({{ _cudamgr_path "${{LD_LIBRARY_PATH-}}" {root_q}; }})"
if [ -n "$_cudamgr_libs" ]; then export LD_LIBRARY_PATH={lib_q}:$_cudamgr_libs; else export LD_LIBRARY_PATH={lib_q}; fi
unset _cudamgr_rest _cudamgr_libs
unset -f _cudamgr_path 2>/dev/null || true
# Ending on a command that always succeeds keeps `eval "$(cudamgr env)"` at status
# 0 even under `set -e`; see the comment in the test for why that matters.
:
"#,
                home = comment_safe(&home),
                home_q = quote_posix(&home),
                bin_q = quote_posix(&bin),
                lib_q = quote_posix(&lib),
                root_q = root_q,
            )
        }
        Shell::Fish => {
            format!(
                r#"# cudamgr: activate CUDA at {home}
set -gx CUDA_HOME {home_q}
set -gx CUDA_PATH $CUDA_HOME
set -gx PATH {bin_q} (string match -v -- {root_pat} $PATH)
set -gx LD_LIBRARY_PATH {lib_q} (string match -v -- {root_pat} $LD_LIBRARY_PATH)
"#,
                home = comment_safe(&home),
                home_q = quote_posix(&home),
                bin_q = quote_posix(&bin),
                lib_q = quote_posix(&lib),
                root_pat = quote_posix(&fish_filter_pattern(&root)),
            )
        }
        Shell::Pwsh => {
            // Windows PATH entries are backslash-separated, and so is every entry
            // this tool writes; the emitted entry must use that spelling or the
            // filter below can never strip the copy a previous activation added.
            let bin_native = cuda_home.join("bin");
            // Strip stale cudamgr entries in both spellings: the native one, and
            // the forward-slash form earlier builds emitted on Windows.
            let root_native = trim_trailing_separators(&root);
            let native_pat = format!("{}\\*", powershell_wildcard_escape(root_native));
            let posix_pat = format!(
                "{}/*",
                powershell_wildcard_escape(&root_native.replace('\\', "/"))
            );
            // One complete statement per line: `cudamgr env --shell powershell |
            // Invoke-Expression` hands the pipeline one string per line, so a
            // parenthesised expression split across lines is never reassembled
            // into anything PowerShell can parse.
            // PowerShell splits PATH on `;` on Windows and on `:` everywhere else,
            // because it follows the platform. Hardcoding `;` meant a pwsh user on
            // Linux or macOS got every existing entry merged into one, which breaks
            // their session rather than just this tool. The separator is decided here,
            // where the platform is known, not by the shell that reads it.
            let sep = if cfg!(windows) { ";" } else { ":" };
            format!(
                r#"# cudamgr: activate CUDA at {home}
$env:CUDA_HOME = {home_q}
$env:CUDA_PATH = $env:CUDA_HOME
$env:PATH = (@({bin_q}) + ($env:PATH -split '{sep}' | Where-Object {{ $_ -and ($_ -notlike {native_pat_q}) -and ($_ -notlike {posix_pat_q}) }})) -join '{sep}'
"#,
                home = comment_safe(&home),
                home_q = quote_powershell(&home),
                bin_q = quote_powershell(&bin_native.to_string_lossy()),
                native_pat_q = quote_powershell(&native_pat),
                posix_pat_q = quote_powershell(&posix_pat),
                sep = sep,
            )
        }
        Shell::Github => {
            // A runner reads this file literally: `KEY=value`, everything after
            // the first `=` taken verbatim, no quotes, no expansion. So this arm
            // emits raw paths and nothing else, every quoting rule the other
            // dialects follow is wrong here.
            //
            // `PATH` is deliberately absent. GitHub ignores a PATH set through
            // `$GITHUB_ENV`; it has a separate `$GITHUB_PATH` file for
            // directories. Emitting a PATH line would look like it worked and
            // silently do nothing, so the caller appends `CUDA_HOME/bin` to that
            // other file. The action does this from `cudamgr current --json`
            // rather than parsing this output a second time.
            // No comment header, no blank lines. GitHub's file-command parser
            // rejects the whole file with `Invalid format '# ...'` when it meets a
            // line it cannot read as `KEY=value`, so one helpful comment makes the
            // integration fail entirely. Learned from a red runner.
            let mut out = String::new();
            out.push_str(&format!("CUDA_HOME={}\n", cuda_home.to_string_lossy()));
            out.push_str("CUDA_PATH=");
            out.push_str(&cuda_home.to_string_lossy());
            out.push('\n');
            if !cfg!(windows) {
                // Meaningless on Windows, where the loader finds DLLs on PATH.
                // Emitting it there only invites someone to think it does
                // something.
                out.push_str(&format!("LD_LIBRARY_PATH={}\n", lib));
            }
            out
        }
    }
}

/// Render the shell hook that applies `.cuda-version` automatically on `cd`.
pub fn render_hook(shell: Shell, exe: &str) -> String {
    match shell {
        // Guarded by `render_hook_checked`, which is what the CLI calls. This arm
        // only exists to keep the match total.
        Shell::Github => String::new(),
        Shell::Bash | Shell::Zsh => format!(
            r#"# cudamgr shell hook - add this to ~/.{rc}
_cudamgr_last_pwd=""
_cudamgr_hook() {{
    [ "$PWD" = "$_cudamgr_last_pwd" ] && return 0
    _cudamgr_last_pwd="$PWD"
    eval "$({exe} env --shell {shell} 2>/dev/null)"
}}
if [ -n "${{ZSH_VERSION:-}}" ]; then
    autoload -U add-zsh-hook 2>/dev/null && add-zsh-hook chpwd _cudamgr_hook
else
    PROMPT_COMMAND="_cudamgr_hook${{PROMPT_COMMAND:+;$PROMPT_COMMAND}}"
fi
_cudamgr_hook
"#,
            rc = if shell == Shell::Zsh {
                "zshrc"
            } else {
                "bashrc"
            },
            exe = quote_posix(exe),
            shell = shell.name(),
        ),
        Shell::Fish => format!(
            r#"# cudamgr shell hook - add this to ~/.config/fish/config.fish
function __cudamgr_hook --on-variable PWD
    {exe} env --shell fish 2>/dev/null | source
end
__cudamgr_hook
"#,
            exe = quote_posix(exe),
        ),
        // `& {exe}` is the call operator. Without it a quoted path is a string value, and
        // `'cudamgr' env` is a parse error, which is what shipped: a profile that sourced
        // the hook printed an error on every new PowerShell session and the hook never
        // ran. Found by parsing this output with pwsh 7.7.1, now a test.
        Shell::Pwsh => format!(
            r#"# cudamgr shell hook - add this to $PROFILE
function global:__cudamgr_hook {{
    if ($global:__cudamgr_last_pwd -ne $PWD.Path) {{
        $global:__cudamgr_last_pwd = $PWD.Path
        & {exe} env --shell powershell 2>$null | Invoke-Expression
    }}
}}
function global:Set-Location {{
    Microsoft.PowerShell.Management\Set-Location @args
    __cudamgr_hook
}}
__cudamgr_hook
"#,
            exe = quote_powershell(exe),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cudamgr_session_{}_{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// Write `.cuda-version` with exactly these bytes and read it back the way `env` does.
    fn pinned_from_bytes(tag: &str, bytes: &[u8]) -> CudaMgrResult<Option<String>> {
        let dir = temp_dir(tag);
        std::fs::write(dir.join(VERSION_FILE), bytes).expect("write");
        read_pinned_version(&dir).map(|pinned| pinned.map(|(version, _)| version))
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_version() {
        // Notepad and PowerShell 5.1 `Out-File -Encoding utf8` both write this, and before
        // 0.16.1 the file named a version that existed and the tool said it did not.
        let pinned = pinned_from_bytes("bom", "\u{feff}13.5.1\n".as_bytes()).expect("read");
        assert_eq!(pinned.as_deref(), Some("13.5.1"));
    }

    #[test]
    fn every_line_ending_a_windows_editor_writes_is_accepted() {
        for (tag, bytes) in [
            ("crlf", "12.6.3\r\n".as_bytes()),
            ("cr", "12.6.3\r".as_bytes()),
            ("lf", "12.6.3\n".as_bytes()),
            ("none", "12.6.3".as_bytes()),
        ] {
            let pinned = pinned_from_bytes(tag, bytes).expect("read");
            assert_eq!(pinned.as_deref(), Some("12.6.3"), "{tag}");
        }
    }

    #[test]
    fn a_bom_before_a_comment_does_not_stop_the_version_being_found() {
        let pinned = pinned_from_bytes(
            "bom-comment",
            "\u{feff}# pinned for this repo\n12.6.3\n".as_bytes(),
        )
        .expect("read");
        assert_eq!(pinned.as_deref(), Some("12.6.3"));
    }

    #[test]
    fn shell_parse_accepts_common_names() {
        assert_eq!(Shell::parse("bash").unwrap(), Shell::Bash);
        assert_eq!(Shell::parse("ZSH").unwrap(), Shell::Zsh);
        assert_eq!(Shell::parse("pwsh").unwrap(), Shell::Pwsh);
        assert!(Shell::parse("tcsh").is_err());
    }

    #[test]
    fn reads_pinned_version_from_parent_directory() {
        let root = temp_dir("walk");
        let nested = root.join("nested/deeper");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join(VERSION_FILE), "12.6\n").unwrap();

        let found = read_pinned_version(&nested).unwrap();

        assert_eq!(found.map(|(v, _)| v).as_deref(), Some("12.6"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ignores_blank_lines_and_comments() {
        let root = temp_dir("comments");
        std::fs::write(
            root.join(VERSION_FILE),
            "# pinned for this repo\n\n  11.8  \n12.6\n",
        )
        .unwrap();

        let (version, _) = read_pinned_version(&root).unwrap().expect("pinned");

        assert_eq!(version, "11.8");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn empty_version_file_is_an_error_not_a_silent_default() {
        let root = temp_dir("empty");
        std::fs::write(root.join(VERSION_FILE), "# only a comment\n").unwrap();

        assert!(read_pinned_version(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pin_round_trips() {
        let root = temp_dir("pin");
        let path = write_pinned_version(&root, " 12.6.3 ").unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "12.6.3\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pin_rejects_empty_version() {
        let root = temp_dir("pin_empty");
        assert!(write_pinned_version(&root, "   ").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn posix_env_exports_cuda_home_and_sets_path_first() {
        let home = Path::new("/home/u/.cudamgr/versions/12.6.3");
        let root = Path::new("/home/u/.cudamgr/versions");

        let rendered = render_env(home, root, Shell::Bash);

        assert!(rendered.contains("export CUDA_HOME='/home/u/.cudamgr/versions/12.6.3'"));
        assert!(rendered.contains("export CUDA_PATH=\"$CUDA_HOME\""));
        assert!(rendered.contains("'/home/u/.cudamgr/versions/12.6.3/bin'"));
        assert!(rendered.contains("LD_LIBRARY_PATH"));
        // Redist archives use lib/, never lib64/.
        assert!(rendered.contains("12.6.3/lib'"));
        assert!(!rendered.contains("12.6.3/lib64"));
        // Stale cudamgr entries must be stripped before prepending.
        assert!(rendered.contains("grep -vF \"$2\""));
        assert!(rendered.contains("'/home/u/.cudamgr/versions'"));
    }

    #[test]
    fn posix_env_quotes_paths_containing_quotes() {
        let home = Path::new("/tmp/it's here/12.6");
        let rendered = render_env(home, Path::new("/tmp/it's here"), Shell::Bash);

        // A raw single quote would break out of the quoting; it must be escaped.
        assert!(rendered.contains(r"'/tmp/it'\''s here/12.6'"));
        assert!(!rendered.contains("CUDA_HOME='/tmp/it's here/12.6'"));
    }

    /// Regression test for Windows: `cudamgr env --shell bash` must not emit
    /// backslashes, because inside a single-quoted shell string they are
    /// literal and the resulting PATH entry never resolves. Git Bash users are
    /// the common case and the original bug only showed up on a Windows runner.
    #[test]
    fn posix_shell_output_never_contains_backslashes() {
        let home = Path::new(r"C:\Users\me\.cudamgr\versions\12.6.3");
        let root = Path::new(r"C:\Users\me\.cudamgr\versions");

        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish] {
            let rendered = render_env(home, root, shell);

            // The only legitimate backslash is the newline escape inside the
            // `tr ':' '\n'` helper that filters PATH.
            let offenders: Vec<&str> = rendered
                .lines()
                .filter(|line| line.contains('\\') && !line.contains("tr ':' '\\n'"))
                .collect();
            assert!(
                offenders.is_empty(),
                "{shell:?} output has backslashes in a path: {offenders:?}"
            );

            assert!(
                rendered.contains("C:/Users/me/.cudamgr/versions/12.6.3"),
                "{shell:?} output should contain a forward-slash path:\n{rendered}"
            );
        }
    }

    #[test]
    fn powershell_keeps_native_separators() {
        let home = Path::new(r"C:\Users\me\.cudamgr\versions\12.6.3");
        let root = Path::new(r"C:\Users\me\.cudamgr\versions");

        let rendered = render_env(home, root, Shell::Pwsh);

        assert!(rendered.contains(r"C:\Users\me\.cudamgr\versions\12.6.3"));
    }

    #[test]
    fn powershell_env_uses_env_drive_syntax() {
        let home = Path::new(r"C:\Users\me\.cudamgr\versions\12.6.3");
        let root = Path::new(r"C:\Users\me\.cudamgr\versions");

        let rendered = render_env(home, root, Shell::Pwsh);

        assert!(rendered.contains("$env:CUDA_HOME = 'C:\\Users\\me\\"));
        assert!(rendered.contains("$env:PATH"));
        // Windows has no LD_LIBRARY_PATH; emitting it would be noise.
        assert!(!rendered.contains("LD_LIBRARY_PATH"));
    }

    #[test]
    fn fish_env_uses_set_gx() {
        let rendered = render_env(
            Path::new("/home/u/.cudamgr/versions/11.8"),
            Path::new("/home/u/.cudamgr/versions"),
            Shell::Fish,
        );

        assert!(rendered.contains("set -gx CUDA_HOME"));
        assert!(rendered.contains("set -gx PATH"));
        // The wildcards are the point: without them `string match` matches only an
        // exact string and the filter silently does nothing.
        assert!(
            rendered.contains("string match -v -- '*/home/u/.cudamgr/versions/*'"),
            "the filter pattern needs wildcards: {rendered}"
        );
    }

    #[test]
    fn hook_references_the_env_command() {
        let hook = render_hook(Shell::Bash, "cudamgr");
        // Quoted, because the executable path is a path: a space in it broke the hook
        // and a `$(` in it nested a substitution.
        assert!(hook.contains("'cudamgr' env --shell bash"), "got: {hook}");
        assert!(hook.contains("PROMPT_COMMAND"));

        let zsh = render_hook(Shell::Zsh, "cudamgr");
        assert!(zsh.contains("add-zsh-hook"));

        let fish = render_hook(Shell::Fish, "cudamgr");
        assert!(fish.contains("--on-variable PWD"));
    }

    // ── Windows / PowerShell regressions ────────────────────────────────

    const WINDOWS_HOME: &str = r"C:\Users\me\AppData\Local\cudamgr\versions\12.6.3";
    const WINDOWS_ROOT: &str = r"C:\Users\me\AppData\Local\cudamgr\versions";

    /// The literal patterns the payload hands to `-notlike`.
    fn notlike_patterns(rendered: &str) -> Vec<String> {
        rendered
            .split("-notlike '")
            .skip(1)
            .filter_map(|rest| rest.split('\'').next())
            .map(str::to_string)
            .collect()
    }

    /// Model of the subset of PowerShell's `-like` matcher the emitter relies
    /// on: literals, `*`, `?`, and a backtick escape. A backslash is a plain
    /// character, exactly as it is in `WildcardPattern`.
    fn wildcard_matches(pattern: &str, text: &str) -> bool {
        let pattern: Vec<char> = pattern.chars().collect();
        let text: Vec<char> = text.chars().collect();
        wildcard_matches_at(&pattern, &text, 0, 0)
    }

    fn wildcard_matches_at(pattern: &[char], text: &[char], p: usize, t: usize) -> bool {
        if p == pattern.len() {
            return t == text.len();
        }
        match pattern[p] {
            '`' if p + 1 < pattern.len() => {
                t < text.len()
                    && text[t] == pattern[p + 1]
                    && wildcard_matches_at(pattern, text, p + 2, t + 1)
            }
            '*' => (t..=text.len()).any(|next| wildcard_matches_at(pattern, text, p + 1, next)),
            '?' => t < text.len() && wildcard_matches_at(pattern, text, p + 1, t + 1),
            ch => {
                t < text.len() && text[t] == ch && wildcard_matches_at(pattern, text, p + 1, t + 1)
            }
        }
    }

    /// Apply the filter the payload performs, so idempotency can be checked
    /// without a PowerShell host:
    /// `(@($bin) + ($env:PATH -split ';' | ? { $_ -and ($_ -notlike …) })) -join ';'`.
    fn apply_activation(existing_path: &str, bin: &str, patterns: &[String]) -> String {
        let mut entries = vec![bin.to_string()];
        entries.extend(
            existing_path
                .split(';')
                .filter(|entry| !entry.is_empty())
                .filter(|entry| {
                    !patterns
                        .iter()
                        .any(|pattern| wildcard_matches(pattern, entry))
                })
                .map(str::to_string),
        );
        entries.join(";")
    }

    fn entry_count(path: &str) -> usize {
        path.split(';').filter(|entry| !entry.is_empty()).count()
    }

    /// `cudamgr env --shell powershell | Invoke-Expression` feeds the pipeline one
    /// string per line, so every line must be a complete statement. The old
    /// payload spread `$env:PATH = (…)` over five lines and IEX could never use it.
    #[test]
    fn powershell_payload_is_one_complete_statement_per_line() {
        let rendered = render_env(
            Path::new(WINDOWS_HOME),
            Path::new(WINDOWS_ROOT),
            Shell::Pwsh,
        );

        for line in rendered.lines() {
            assert_eq!(
                line.matches('(').count(),
                line.matches(')').count(),
                "unbalanced parentheses, so this line cannot stand alone: {line:?}"
            );
            assert!(
                !line.trim_end().ends_with('(') && !line.trim_end().ends_with('+'),
                "line is a continuation of the next one: {line:?}"
            );
        }

        // A comment plus exactly three assignments, one per line.
        assert_eq!(
            rendered.trim_end().lines().count(),
            4,
            "payload must not wrap:\n{rendered}"
        );

        let path_line = rendered
            .lines()
            .find(|line| line.starts_with("$env:PATH = "))
            .expect("PATH assignment");
        assert!(path_line.contains("@("), "{path_line}");
        // The separator follows the platform, so this assertion must too: PowerShell on
        // Linux splits on `:`, and asserting `;` there is what made the hardcoded
        // separator look correct for so long.
        let sep = if cfg!(windows) { ";" } else { ":" };
        assert!(path_line.contains(&format!("-join '{sep}'")), "{path_line}");
        assert!(
            path_line.contains(&format!("$env:PATH -split '{sep}'")),
            "{path_line}"
        );
    }

    /// The pattern has to match the entries this tool writes. Escaping for the
    /// wrong engine doubled every backslash, so the pattern matched nothing.
    #[test]
    fn powershell_stale_pattern_matches_windows_paths() {
        let rendered = render_env(
            Path::new(WINDOWS_HOME),
            Path::new(WINDOWS_ROOT),
            Shell::Pwsh,
        );
        let patterns = notlike_patterns(&rendered);

        assert_eq!(patterns.len(), 2, "native + legacy spellings: {rendered}");
        for pattern in &patterns {
            assert!(
                !pattern.contains(r"\\"),
                "doubled backslash: {pattern:?} can never match a Windows path"
            );
        }

        let current = r"C:\Users\me\AppData\Local\cudamgr\versions\12.6.3\bin";
        let stale = r"C:\Users\me\AppData\Local\cudamgr\versions\11.8.0\bin";
        let legacy = "C:/Users/me/AppData/Local/cudamgr/versions/12.6.3/bin";
        let unrelated = r"C:\Windows\System32";
        let sibling = r"C:\Users\me\AppData\Local\cudamgr\versionsX\bin";

        for path in [current, stale] {
            assert!(
                patterns.iter().any(|p| wildcard_matches(p, path)),
                "no pattern matches {path}: {patterns:?}"
            );
        }
        // Forward-slash entries written by earlier builds are cleaned up too.
        assert!(patterns.iter().any(|p| wildcard_matches(p, legacy)));
        // Everything else has to survive.
        assert!(!patterns.iter().any(|p| wildcard_matches(p, unrelated)));
        assert!(!patterns.iter().any(|p| wildcard_matches(p, sibling)));
    }

    /// Activating twice must leave one entry, not two, the filter has to strip
    /// the copy the first activation prepended.
    #[test]
    fn powershell_double_activation_keeps_one_entry() {
        let rendered = render_env(
            Path::new(WINDOWS_HOME),
            Path::new(WINDOWS_ROOT),
            Shell::Pwsh,
        );
        let patterns = notlike_patterns(&rendered);
        let bin = r"C:\Users\me\AppData\Local\cudamgr\versions\12.6.3\bin";
        let system_path = r"C:\Windows\system32;C:\Windows";

        let once = apply_activation(system_path, bin, &patterns);
        let twice = apply_activation(&once, bin, &patterns);

        assert_eq!(once, twice, "activation is not idempotent:\n{twice}");
        assert_eq!(twice.matches(bin).count(), 1, "{twice}");
        assert_eq!(entry_count(&twice), 3, "{twice}");
        assert!(twice.ends_with(system_path), "{twice}");

        // An empty or unset PATH must yield just the one entry.
        assert_eq!(apply_activation("", bin, &patterns), bin);
        assert_eq!(apply_activation(";;", bin, &patterns), bin);

        // Switching versions replaces the old entry instead of stacking.
        let other = r"C:\Users\me\AppData\Local\cudamgr\versions\11.8.0\bin";
        let switched = apply_activation(&twice, other, &patterns);
        assert_eq!(entry_count(&switched), 3, "{switched}");
        assert_eq!(switched.matches(other).count(), 1, "{switched}");
        assert!(!switched.contains(bin), "{switched}");
    }

    /// The hook runs on every `cd`; a POSIX redirection is a file path here.
    #[test]
    fn powershell_hook_has_no_posix_redirection() {
        let hook = render_hook(Shell::Pwsh, "cudamgr");

        assert!(!hook.contains("/dev/null"), "{hook}");
        assert!(!hook.contains("2>/"), "POSIX redirection in {hook}");
        assert!(hook.contains("2>$null"), "{hook}");
        assert!(hook.contains("env --shell powershell"), "{hook}");
    }

    /// PowerShell is the one dialect nobody here runs day to day, so the rendered hook
    /// is handed to a real parser when one is installed.
    ///
    /// This is not belt and braces. The hook shipped `'cudamgr' env ...` for two minor
    /// releases: a quoted string followed by a bare word, which is a parse error, so a
    /// profile that sourced it printed an error on every new PowerShell session and the
    /// hook never ran. `powershell_hook_has_no_posix_redirection` asserted on substrings
    /// and passed the whole time. Only a parser can tell you a script is a script.
    #[test]
    fn the_powershell_hook_and_activation_parse_in_a_real_powershell() {
        let dir = std::env::temp_dir().join(format!(
            "cudamgr-pwsh-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).ok();
        let hook = dir.join("hook.ps1");
        let env = dir.join("env.ps1");
        std::fs::write(&hook, render_hook(Shell::Pwsh, "cudamgr")).expect("write hook");
        std::fs::write(
            &env,
            render_env(
                Path::new("/tmp/cuda/12.6.3"),
                Path::new("/tmp/cuda"),
                Shell::Pwsh,
            ),
        )
        .expect("write env");

        let check = |path: &std::path::Path| {
            let script = format!(
                "$null = [scriptblock]::Create((Get-Content -Raw -LiteralPath '{}'))",
                path.display()
            );
            std::process::Command::new("pwsh")
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .output()
        };

        let hook_result = check(&hook);
        let env_result = check(&env);
        let _ = std::fs::remove_dir_all(&dir);

        let (Ok(hook_output), Ok(env_output)) = (hook_result, env_result) else {
            // No pwsh on this host. Skipped rather than passed: the `shells` CI job runs
            // both parses on every push, and PowerShell is installed there.
            return;
        };
        assert!(
            hook_output.status.success(),
            "the hook does not parse: {}",
            String::from_utf8_lossy(&hook_output.stderr)
        );
        assert!(
            env_output.status.success(),
            "the activation code does not parse: {}",
            String::from_utf8_lossy(&env_output.stderr)
        );
    }

    /// A shell that is not the platform's own still splits PATH the way the platform
    /// does. PowerShell on Linux and macOS is a real thing, and the emitted code used to
    /// hardcode `;`, which merged every PATH entry into one there.
    #[test]
    fn powershell_uses_the_platform_path_separator() {
        let code = render_env(
            Path::new("/tmp/cuda/12.6.3"),
            Path::new("/tmp/cuda"),
            Shell::Pwsh,
        );
        let expected = if cfg!(windows) { "';'" } else { "':'" };
        let wrong = if cfg!(windows) { "':'" } else { "';'" };
        assert!(
            code.contains(&format!("-split {expected}"))
                && code.contains(&format!("-join {expected}")),
            "expected the {expected} separator: {code}"
        );
        assert!(
            !code.contains(&format!("-split {wrong}")),
            "the other platform's separator is present: {code}"
        );
    }

    /// The `github` dialect is read by a runner as a literal env file, so the one
    /// thing that must never appear is shell quoting. `export CUDA_HOME='/opt/x'`
    /// would install a value with quotes in it, and `$CUDA_HOME` would arrive
    /// unexpanded.
    #[test]
    fn github_dialect_emits_bare_key_value_lines() {
        let home = Path::new("/home/me/.cudamgr/versions/12.6.3");
        let root = Path::new("/home/me/.cudamgr/versions");
        let rendered = render_env(home, root, Shell::Github);

        // Every single line must be `KEY=value`. A runner rejects the entire file
        // with `Invalid format '<the line>'` when it meets anything else, so a
        // comment or a blank line is not cosmetic - it breaks the integration.
        // Verified against a real runner, which is where the original header
        // comment was found to be fatal.
        assert!(!rendered.is_empty());
        for line in rendered.lines() {
            assert!(
                !line.trim().is_empty(),
                "a blank line is rejected: {line:?}"
            );
            assert!(
                !line.starts_with('#'),
                "a runner rejects a comment line: {line}"
            );
            let (key, value) = line
                .split_once('=')
                .unwrap_or_else(|| panic!("not KEY=value: {line}"));
            assert!(
                !key.contains(|c: char| !c.is_ascii_alphanumeric() && c != '_'),
                "not an env name: {key}"
            );
            assert!(
                !value.starts_with('\'') && !value.starts_with('"'),
                "a runner takes the value literally, so quoting corrupts it: {line}"
            );
            assert!(!value.contains('$'), "nothing expands here: {line}");
        }
    }

    /// `PATH` set through `$GITHUB_ENV` is ignored by GitHub, which has a separate
    /// `$GITHUB_PATH` file for directories. Emitting one would look like it worked
    /// and do nothing, which is worse than not offering it.
    #[test]
    fn github_dialect_leaves_path_to_the_runner() {
        let rendered = render_env(
            Path::new("/home/me/.cudamgr/versions/12.6.3"),
            Path::new("/home/me/.cudamgr/versions"),
            Shell::Github,
        );

        // `LD_LIBRARY_PATH=...` legitimately ends in `PATH`, so match at the start
        // of a line rather than anywhere in the text.
        assert!(
            !rendered.lines().any(|line| line.starts_with("PATH=")),
            "PATH cannot be set from $GITHUB_ENV: {rendered}"
        );
        assert!(rendered.contains("CUDA_HOME=/home/me/.cudamgr/versions/12.6.3"));
    }

    /// Round-trip the way a runner does it: split on the first `=`, take the rest
    /// verbatim. If a value ever gains quoting or escaping, this reports the
    /// mangled path rather than the intent.
    #[test]
    fn github_dialect_values_survive_a_runner_parse_round_trip() {
        let home = Path::new("/home/me/it's a path/versions/12.6.3");
        let root = Path::new("/home/me/it's a path/versions");
        let rendered = render_env(home, root, Shell::Github);

        let parsed: Vec<(&str, &str)> = rendered
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| line.split_once('=').expect("KEY=value"))
            .collect();

        let get = |name: &str| {
            parsed
                .iter()
                .find(|(key, _)| *key == name)
                .unwrap_or_else(|| panic!("{name} missing"))
                .1
        };
        assert_eq!(get("CUDA_HOME"), home.to_string_lossy());
        assert_eq!(get("CUDA_PATH"), home.to_string_lossy());
    }

    /// On Windows the loader finds DLLs through `PATH`, so an `LD_LIBRARY_PATH`
    /// line is noise that suggests it does something.
    #[test]
    fn github_dialect_omits_ld_library_path_on_windows_only() {
        let rendered = render_env(
            Path::new("/home/me/.cudamgr/versions/12.6.3"),
            Path::new("/home/me/.cudamgr/versions"),
            Shell::Github,
        );
        if cfg!(windows) {
            assert!(!rendered.contains("LD_LIBRARY_PATH"), "{rendered}");
        } else {
            assert!(rendered.contains("LD_LIBRARY_PATH="), "{rendered}");
        }
    }

    /// Every dialect must be reachable from its own name, or `--shell <name>` from
    /// `name()` in an error message would be a lie.
    #[test]
    fn every_dialect_round_trips_through_its_name() {
        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::Pwsh,
            Shell::Github,
        ] {
            assert_eq!(Shell::parse(shell.name()).expect("parses"), shell);
        }
        assert_eq!(Shell::parse("gha").expect("alias"), Shell::Github);
    }

    /// `eval "$(cudamgr env)"` must not fail a shell that has `set -e` and
    /// `pipefail` on, which is every CI job and most well-written scripts.
    ///
    /// It did. `_cudamgr_path` filters entries through `grep -vF`, and `grep`
    /// exits 1 when it filters *everything out*. Under `pipefail` that fails the
    /// pipeline, the `_cudamgr_rest="$(...)"` assignment inherits the failure, and
    /// `set -e` then kills the caller's script. The symptom is a job that dies
    /// silently right after "Active CUDA version is now 12.6.3", which reads like
    /// anything but a shell-quoting bug. Found by the Setup CudaMgr action's
    /// switch test on a real runner.
    ///
    /// The test sources the generated script with `PATH` set to nothing but
    /// cudamgr's own entries, which is exactly the case that empties grep's output.
    #[cfg(unix)]
    #[test]
    fn the_rendered_script_succeeds_under_set_e_and_pipefail() {
        use std::io::Write;

        let base = std::env::temp_dir().join(format!("cudamgr-env-{}", std::process::id()));
        std::fs::create_dir_all(&base).ok();

        let root = base.clone();
        let home = base.join("12.6.3");
        let script = render_env(&home, &root, Shell::Bash);
        let path = base.join("env.sh");
        std::fs::File::create(&path)
            .and_then(|mut f| f.write_all(script.as_bytes()))
            .expect("write the rendered script");

        // The trigger is `LD_LIBRARY_PATH` holding exactly one entry, and that
        // entry being cudamgr's own: `grep -vF` then filters *everything* out,
        // exits 1, `pipefail` fails the pipeline, the assignment inherits the
        // failure and `set -e` aborts. That state is not artificial - it is what
        // the first activation leaves behind, which is why the bug appeared on the
        // *second* `cudamgr use` in a CI job and nowhere else.
        //
        // PATH keeps real directories so coreutils are reachable; without them the
        // script fails for an unrelated reason and the test would prove nothing.
        let run = std::process::Command::new("bash")
            .arg("-c")
            .arg(format!(
                "set -euo pipefail; \
                 PATH='/usr/bin:/bin:{}'; export PATH; \
                 LD_LIBRARY_PATH='{}'; export LD_LIBRARY_PATH; \
                 . '{}'; echo reached-the-end",
                base.join("12.6.3/bin").display(),
                base.join("12.6.3/lib64").display(),
                path.display()
            ))
            .output();
        let _ = std::fs::remove_dir_all(&base);

        let Ok(run) = run else {
            return; // no bash here
        };
        assert!(
            run.status.success(),
            "sourcing the env script failed (status {:?}):\n{}\n--- script ---\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr),
            script
        );
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("reached-the-end"),
            "the script exited before finishing: {}",
            String::from_utf8_lossy(&run.stdout)
        );
    }
    /// A path is not code. The executable path is embedded in the hook, so it has to be
    /// quoted, or a directory named `x$(...)` runs a command every time the shell
    /// redraws a prompt.
    #[test]
    fn a_hostile_executable_path_cannot_inject_into_the_hook() {
        let hostile = "/tmp/x$(touch PWNED)";
        for shell in [Shell::Bash, Shell::Zsh] {
            let hook = render_hook(shell, hostile);
            assert!(
                hook.contains(&format!("'{}' env --shell", hostile)),
                "the path must sit inside single quotes: {hook}"
            );
            // The only occurrence of the substitution must be the quoted one.
            assert_eq!(
                hook.matches("$(touch PWNED)").count(),
                hook.matches(&format!("'{}'", hostile)).count(),
                "an unquoted copy of the path is present: {hook}"
            );
        }

        let fish = render_hook(Shell::Fish, hostile);
        assert!(
            fish.contains(&format!("'{}' env --shell fish", hostile)),
            "got: {fish}"
        );

        let pwsh = render_hook(Shell::Pwsh, hostile);
        assert!(
            pwsh.contains("& '/tmp/x$(touch PWNED)' env --shell powershell"),
            "the path must be quoted and invoked with the call operator: {pwsh}"
        );
    }

    /// A comment ends at the newline, so a path in a comment must not be able to carry
    /// one. Proven end to end on 21 December 2026: a HOME of
    /// `/tmp/evil\nid > /tmp/PWNED\n#` ran `id` when the output was eval'd.
    ///
    /// Only the comment is asserted here. Whether the whole script is safe is a question
    /// for a shell, and `tests/env-safety/run.sh` asks one.
    #[test]
    fn a_path_cannot_escape_the_comment_line() {
        let hostile = "/tmp/evil\nid > /tmp/PWNED\n#";
        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish, Shell::Pwsh] {
            let rendered = render_env(Path::new(hostile), Path::new("/tmp/versions"), shell);
            let first = rendered.lines().next().expect("a first line");
            assert!(
                first.starts_with("# cudamgr: activate CUDA at"),
                "got: {first}"
            );
            // The newline in the comment is replaced, so the payload cannot begin a
            // line there. A quoted assignment may still span lines, which is inert
            // inside quotes; only a shell can say whether the whole script is safe, and
            // `tests/env-safety/run.sh` asks one.
            assert!(
                first.contains("?id > /tmp/PWNED"),
                "the comment should carry the sanitised path: {first}"
            );
        }
    }
}
