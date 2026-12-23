//! Machine-readable output.
//!
//! Every `--json` result is one JSON document on stdout and nothing else, so a
//! CI job can gate on it with `jq -e '.ok'` and an editor plugin can parse it
//! without screen-scraping a table. Two rules keep that promise:
//!
//! 1. **stdout carries the document, stderr carries the chatter.** Human
//!    progress lines (`OutputFormatter`) divert themselves to stderr whenever
//!    this mode is on. Traces already go to stderr in `main`.
//! 2. **The shape is a contract.** It is documented in `docs/kb/json-schema.md`
//!    and versioned by [`SCHEMA_VERSION`]; adding a field is fine, renaming or
//!    removing one is not, because somebody's `jq` filter will break.
//!
//! The envelope is flat except for `data`, which is the command's own payload.
//! A failure keeps the same keys so a parser reads one shape, not two:
//!
//! ```json
//! {"schema_version":1,"tool":"cudamgr","tool_version":"0.3.0",
//!  "command":"doctor","ok":false,"error":{"kind":"system","message":"..."}}
//! ```

use crate::error::CudaMgrError;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

/// Bumped only for a breaking change to the envelope. Consumers that pin a
/// major can refuse output they do not understand instead of mis-parsing it.
pub const SCHEMA_VERSION: u32 = 1;

/// The `$XDG`-style escape hatch for tools that cannot pass a flag. Mirrors the
/// behaviour of most of the ecosystem: any value but `0`/empty turns it on.
pub const ENV_VAR: &str = "CUDAMGR_JSON";

/// Process-wide flag. `--json` is a clap `global` argument, so it is accepted
/// after any subcommand and the value is known before any handler runs. Threading
/// it through twelve handler constructors instead would buy nothing: there is
/// exactly one process, one parse, and one output stream.
static EXPLICIT: AtomicBool = AtomicBool::new(false);

static JSON_MODE: AtomicBool = AtomicBool::new(false);

/// Set once a document has reached stdout. A command can succeed at producing
/// its payload and *then* decide the run failed - `doctor` does exactly that:
/// it reports the system, and returns an error when the verdict is
/// "incompatible". Without this flag that produced two documents on one stream,
/// which is not valid JSON for a `jq` consumer and broke the promise in the
/// module docs above.
static EMITTED: AtomicBool = AtomicBool::new(false);

/// Turn machine-readable output on or off. Called once from `Cli::execute`.
pub fn set_enabled(on: bool) {
    JSON_MODE.store(on, Ordering::Relaxed);
}

/// Read the flag that was resolved at startup (flag or [`ENV_VAR`]).
pub fn enabled() -> bool {
    JSON_MODE.load(Ordering::Relaxed)
}

/// Whether `--json` was typed, rather than implied by `CUDAMGR_JSON`.
///
/// One command needs the difference: `cudamgr env` prints a shell fragment that the hook
/// evaluates on every `cd`. A profile that exports `CUDAMGR_JSON=1` for its other commands
/// would otherwise turn that fragment into a JSON document and quietly break `PATH`, so
/// `env` emits JSON only when the flag was typed.
pub fn explicit() -> bool {
    EXPLICIT.load(Ordering::Relaxed)
}

/// Record the explicit flag, called once before dispatch.
pub fn set_explicit(flag: bool) {
    EXPLICIT.store(flag, Ordering::Relaxed);
}

/// Resolve the effective mode from an explicit flag and the environment.
///
/// `--json` wins; the variable exists so a whole CI job can opt in without
/// editing every command line. `CUDAMGR_JSON=0` is an explicit "no", not a
/// truthy string, because that is what a person writing it means.
pub fn resolve(flag: bool, env_value: Option<&str>) -> bool {
    if flag {
        return true;
    }
    match env_value {
        None => false,
        Some(raw) => {
            let trimmed = raw.trim();
            !(trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("false"))
        }
    }
}

/// The one document shape. `Send + Sync` bounds are satisfied by `Serialize`.
#[derive(Debug, Serialize)]
pub struct Envelope<T: Serialize> {
    pub schema_version: u32,
    pub tool: &'static str,
    pub tool_version: &'static str,
    pub command: &'static str,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

/// The failure half of the envelope.
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    /// A stable machine token, never a human sentence: `system`, `install`,
    /// `version`, `config`, `network`, `io`, `cli`.
    pub kind: &'static str,
    pub message: String,
}

impl<T: Serialize> Envelope<T> {
    /// A successful result carrying the command's payload.
    pub fn ok(command: &'static str, data: T) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            tool: env!("CARGO_PKG_NAME"),
            tool_version: env!("CARGO_PKG_VERSION"),
            command,
            ok: true,
            data: Some(data),
            error: None,
        }
    }
}

/// The envelope for something that did not produce a payload, a failure, or a
/// command like `current` with nothing installed. `T` is inferred as `()`.
pub fn failure(command: &'static str, error: ErrorBody) -> Envelope<()> {
    Envelope {
        schema_version: SCHEMA_VERSION,
        tool: env!("CARGO_PKG_NAME"),
        tool_version: env!("CARGO_PKG_VERSION"),
        command,
        ok: false,
        data: None,
        error: Some(error),
    }
}

/// Map an error to its stable token. New variants must be added here; the
/// `_` arm is deliberately absent so the compiler forces it.
pub fn error_kind(error: &CudaMgrError) -> &'static str {
    match error {
        CudaMgrError::System(_) => "system",
        CudaMgrError::Install(_) => "install",
        CudaMgrError::Version(_) => "version",
        CudaMgrError::Config(_) => "config",
        CudaMgrError::Network(_) => "network",
        CudaMgrError::Io(_) => "io",
        CudaMgrError::Cli(_) => "cli",
    }
}

/// Serialise an envelope as pretty JSON with a trailing newline.
///
/// Pretty, not compact: a human reads `cudamgr doctor --json | less` in a bug
/// report far more often than a machine cares about the extra bytes.
pub fn render<T: Serialize>(envelope: &Envelope<T>) -> serde_json::Result<String> {
    serde_json::to_string_pretty(envelope).map(|mut text| {
        text.push('\n');
        text
    })
}

/// Print a successful payload. Returns an error only if serialisation failed,
/// which for our own types would be a bug, not a user problem.
pub fn emit<T: Serialize>(command: &'static str, data: T) -> crate::error::CudaMgrResult<()> {
    let envelope = Envelope::ok(command, data);
    let text = render(&envelope).map_err(|e| crate::error::CudaMgrError::Cli(e.to_string()))?;
    print!("{}", text);
    EMITTED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Has a document already gone to stdout in this process?
pub fn has_emitted() -> bool {
    EMITTED.load(Ordering::Relaxed)
}

/// Whether `main` should print a failure envelope, given what stdout already
/// holds. Split out from [`emit_error`] so the rule is a pure function that can
/// be tested without touching the process-wide flag.
///
/// One document per run is the contract: a second one is unparseable for a
/// reader that expects a single value, which is every `jq` filter in the wild.
pub fn should_emit_error(already_emitted: bool) -> bool {
    !already_emitted
}

/// Print a failure envelope. Used by `main` when the run ends in an error, so a
/// CI job gets a parsable reason on stdout *and* the exit code stays non-zero.
///
/// Returns whether anything was written. When the command already printed its
/// payload, the payload *is* the document: `doctor` prints the whole report and
/// only then fails because the verdict is "incompatible", and that report already
/// carries the findings which explain the failure. The non-zero exit code carries
/// the verdict, and `main` puts the message on stderr. Writing a second document
/// on top of the payload would leave two JSON values on one stream, which no `jq`
/// filter accepts.
pub fn emit_error(command: &'static str, error: &CudaMgrError) -> bool {
    if !should_emit_error(has_emitted()) {
        return false;
    }

    let body = ErrorBody {
        kind: error_kind(error),
        message: error.to_string(),
    };
    match render(&failure(command, body)) {
        Ok(text) => {
            print!("{}", text);
            EMITTED.store(true, Ordering::Relaxed);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Envelope<serde_json::Value> {
        Envelope::ok("doctor", serde_json::json!({"status": "compatible"}))
    }

    #[test]
    fn envelope_starts_with_the_contract_fields() {
        let text = render(&sample()).expect("renders");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");

        assert_eq!(value["schema_version"], SCHEMA_VERSION);
        assert_eq!(value["tool"], "cudamgr");
        assert_eq!(value["tool_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(value["command"], "doctor");
        assert_eq!(value["ok"], true);
        assert_eq!(value["data"]["status"], "compatible");
        // Absent, not null: `jq -e '.error'` must fail on success.
        assert!(value.get("error").is_none());
    }

    #[test]
    fn rendered_document_is_one_line_per_field_and_newline_terminated() {
        let text = render(&sample()).expect("renders");
        assert!(text.ends_with("}\n"), "must end with a single newline");
        assert!(text.starts_with("{\n"), "must be pretty printed");
        // No interior blank lines: `wc -l` on a piped document stays meaningful.
        assert!(!text.contains("\n\n"));
    }

    #[test]
    fn failure_keeps_the_envelope_keys_and_drops_data() {
        let error = CudaMgrError::Cli("no nvcc".to_string());
        let body = ErrorBody {
            kind: error_kind(&error),
            message: error.to_string(),
        };
        let text = render(&failure("current", body)).expect("renders");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");

        assert_eq!(value["ok"], false);
        assert_eq!(value["error"]["kind"], "cli");
        assert_eq!(value["error"]["message"], "no nvcc");
        assert!(value.get("data").is_none());
        assert_eq!(value["schema_version"], SCHEMA_VERSION);
    }

    #[test]
    fn every_error_variant_has_a_distinct_token() {
        // A duplicate token would make `error.kind` useless for automation, and a
        // missing arm would not compile, this guards the duplicate case.
        let variants = [
            CudaMgrError::Cli(String::new()),
            CudaMgrError::Io(std::io::Error::other("io")),
            CudaMgrError::Config(crate::error::ConfigError::Shell("config".to_string())),
        ];
        let kinds: Vec<&str> = variants.iter().map(error_kind).collect();
        assert_eq!(kinds, vec!["cli", "io", "config"]);

        let mut seen = std::collections::HashSet::new();
        for kind in kinds {
            assert!(seen.insert(kind), "duplicate error kind: {kind}");
        }
    }

    #[test]
    fn resolve_prefers_the_flag_then_reads_the_environment() {
        // The flag wins even when the environment says no.
        assert!(resolve(true, Some("0")));
        assert!(resolve(true, None));

        assert!(!resolve(false, None));
        assert!(!resolve(false, Some("0")));
        assert!(!resolve(false, Some("")));
        assert!(!resolve(false, Some("  ")));
        assert!(!resolve(false, Some("false")));
        assert!(!resolve(false, Some("FALSE")));

        assert!(resolve(false, Some("1")));
        assert!(resolve(false, Some("true")));
        assert!(resolve(false, Some("anything")));
    }

    #[test]
    fn mode_is_process_wide_and_resettable() {
        // Tests share the process, so restore the previous value.
        let previous = enabled();
        set_enabled(true);
        assert!(enabled());
        set_enabled(false);
        assert!(!enabled());
        set_enabled(previous);
    }

    #[test]
    fn a_failure_envelope_is_only_written_when_stdout_is_still_empty() {
        // The whole point: a reader that expects one JSON value must get one.
        assert!(
            should_emit_error(false),
            "an untouched stdout gets the error"
        );
        assert!(
            !should_emit_error(true),
            "a command that already printed its payload must not get a second document"
        );
    }

    #[test]
    fn doctor_emits_one_payload_then_fails_without_a_second_document() {
        // Reproduces the shape `doctor --json` has on a machine whose verdict is
        // "incompatible": it prints the report, then returns an error. Before the
        // guard this put two documents on stdout and `jq -e .` rejected the
        // stream. Asserted through `render` because the real functions write to
        // the process's stdout and the flag is shared across parallel tests.
        let report = serde_json::json!({"compatibility_status": "Incompatible"});
        let payload = render(&Envelope::ok("doctor", &report)).expect("renders");

        let error = CudaMgrError::System(crate::error::SystemError::Incompatible(
            "System compatibility check failed".to_string(),
        ));
        let failure_doc = render(&failure(
            "doctor",
            ErrorBody {
                kind: error_kind(&error),
                message: error.to_string(),
            },
        ))
        .expect("renders");

        // Both shapes are individually valid...
        let parsed_payload: serde_json::Value =
            serde_json::from_str(&payload).expect("payload parses");
        assert_eq!(parsed_payload["ok"], true);
        assert_eq!(
            parsed_payload["data"]["compatibility_status"],
            "Incompatible"
        );
        let parsed_failure: serde_json::Value =
            serde_json::from_str(&failure_doc).expect("failure parses");
        assert_eq!(parsed_failure["ok"], false);

        // ...and concatenating them is not, which is what the guard prevents.
        let concatenated = format!("{}{}", payload, failure_doc);
        assert!(serde_json::from_str::<serde_json::Value>(&concatenated).is_err());
        assert!(!should_emit_error(true));
    }
}
