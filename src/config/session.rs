//! Resolving which CUDA version is active, and rendering the environment that
//! activates it.
//!
//! This is the heart of "switch versions", and it is deliberately pure: given a
//! working directory and a registry it decides what is active, and given an
//! install path it prints shell code. No process-wide `setenv`, which would be
//! invisible to the parent shell anyway — a CLI cannot change its caller's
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
}

impl Shell {
    /// Parse a shell name as typed on the command line.
    pub fn parse(name: &str) -> CudaMgrResult<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "bash" | "sh" => Ok(Shell::Bash),
            "zsh" => Ok(Shell::Zsh),
            "fish" => Ok(Shell::Fish),
            "powershell" | "pwsh" | "ps" => Ok(Shell::Pwsh),
            other => Err(ConfigError::Shell(format!(
                "Unsupported shell '{}'. Supported: bash, zsh, fish, powershell",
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

/// POSIX single-quote escaping: the only safe way to embed a path in shell code.
fn quote_posix(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// PowerShell single-quote escaping (double the quote inside single quotes).
fn quote_powershell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Escape a literal path for use as a fish glob pattern.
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

/// Library directories that actually exist inside a CUDA install.
///
/// NVIDIA's redistributable archives place shared libraries in `lib/` — there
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
_cudamgr_path() {{ printf '%s' "${{1-}}" | tr ':' '\n' | grep -vF "$2" | paste -sd ':' -; }}
_cudamgr_rest="$({{ _cudamgr_path "${{PATH-}}" {root_q}; }})"
if [ -n "$_cudamgr_rest" ]; then export PATH={bin_q}:$_cudamgr_rest; else export PATH={bin_q}; fi
_cudamgr_libs="$({{ _cudamgr_path "${{LD_LIBRARY_PATH-}}" {root_q}; }})"
if [ -n "$_cudamgr_libs" ]; then export LD_LIBRARY_PATH={lib_q}:$_cudamgr_libs; else export LD_LIBRARY_PATH={lib_q}; fi
unset _cudamgr_rest _cudamgr_libs
unset -f _cudamgr_path 2>/dev/null || true
"#,
                home = home,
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
                home = home,
                home_q = quote_posix(&home),
                bin_q = quote_posix(&bin),
                lib_q = quote_posix(&lib),
                root_pat = quote_posix(&format!("{}/", glob_escape(&root))),
            )
        }
        Shell::Pwsh => {
            format!(
                r#"# cudamgr: activate CUDA at {home}
$env:CUDA_HOME = {home_q}
$env:CUDA_PATH = $env:CUDA_HOME
$env:Path = (
    @({bin_q}) + (
        $env:Path -split ';' | Where-Object {{ $_ -and ($_ -notlike {root_pat}) }}
    )
) -join ';'
"#,
                home = home,
                home_q = quote_powershell(&home),
                bin_q = quote_powershell(&bin),
                root_pat = quote_powershell(&format!("{}*", glob_escape(&root))),
            )
        }
    }
}

/// Render the shell hook that applies `.cuda-version` automatically on `cd`.
pub fn render_hook(shell: Shell, exe: &str) -> String {
    match shell {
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
            exe = exe,
            shell = shell.name(),
        ),
        Shell::Fish => format!(
            r#"# cudamgr shell hook - add this to ~/.config/fish/config.fish
function __cudamgr_hook --on-variable PWD
    {exe} env --shell fish 2>/dev/null | source
end
__cudamgr_hook
"#,
            exe = exe,
        ),
        Shell::Pwsh => format!(
            r#"# cudamgr shell hook - add this to $PROFILE
function global:__cudamgr_hook {{
    if ($global:__cudamgr_last_pwd -ne $PWD.Path) {{
        $global:__cudamgr_last_pwd = $PWD.Path
        {exe} env --shell powershell 2>/dev/null | Invoke-Expression
    }}
}}
function global:Set-Location {{
    Microsoft.PowerShell.Management\Set-Location @args
    __cudamgr_hook
}}
__cudamgr_hook
"#,
            exe = exe,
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
        assert!(rendered.contains("$env:Path"));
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
        assert!(rendered.contains("string match -v"));
    }

    #[test]
    fn hook_references_the_env_command() {
        let hook = render_hook(Shell::Bash, "cudamgr");
        assert!(hook.contains("cudamgr env --shell bash"));
        assert!(hook.contains("PROMPT_COMMAND"));

        let zsh = render_hook(Shell::Zsh, "cudamgr");
        assert!(zsh.contains("add-zsh-hook"));

        let fish = render_hook(Shell::Fish, "cudamgr");
        assert!(fish.contains("--on-variable PWD"));
    }
}
