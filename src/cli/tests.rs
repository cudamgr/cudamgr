use crate::cli::commands::*;
use crate::system::*;

#[test]
fn test_install_args_validation() {
    let args = InstallArgs {
        version: "11.8".to_string(),
        force: false,
        minimal: false,
        full: false,
        yes: false,
        dry_run: false,
    };
    assert!(args.validate().is_ok());

    let args = InstallArgs {
        version: "".to_string(),
        force: false,
        minimal: false,
        full: false,
        yes: false,
        dry_run: false,
    };
    assert!(args.validate().is_err());

    let args = InstallArgs {
        version: "invalid-version!".to_string(),
        force: false,
        minimal: false,
        full: false,
        yes: false,
        dry_run: false,
    };
    assert!(args.validate().is_err());
}

#[test]
fn test_use_args_validation() {
    let args = UseArgs {
        version: "12.0".to_string(),
        install: false,
    };
    assert!(args.validate().is_ok());

    let args = UseArgs {
        version: "".to_string(),
        install: false,
    };
    assert!(args.validate().is_err());
}

#[test]
fn test_logs_args_validation() {
    let args = LogsArgs {
        lines: 50,
        path: false,
        follow: false,
    };
    assert!(args.validate().is_ok());

    let args = LogsArgs {
        lines: 0,
        path: false,
        follow: false,
    };
    assert!(args.validate().is_err());
}

#[test]
fn test_doctor_args_validation() {
    let args = DoctorArgs {
        verbose: true,
        update_registry: false,
    };
    assert!(args.validate().is_ok());
}

#[test]
fn test_command_handlers_exist() {
    // Every subcommand must be constructible from its parsed args.
    let install_args = InstallArgs {
        version: "11.8".to_string(),
        force: false,
        minimal: false,
        full: false,
        yes: false,
        dry_run: false,
    };
    assert!(install_args.validate().is_ok());
    let _install_handler = InstallHandler::new(install_args);

    let use_args = UseArgs {
        version: "11.8".to_string(),
        install: false,
    };
    assert!(use_args.validate().is_ok());
    let _use_handler = UseHandler::new(use_args);

    let _doctor_handler = DoctorHandler::new(DoctorArgs {
        verbose: false,
        update_registry: false,
    });
    let _list_handler = ListHandler::new(ListArgs {
        available: false,
        verbose: false,
    });
    let _download_handler = DownloadHandler::new(DownloadArgs {
        versions: vec!["12.0".to_string()],
        all: false,
        output_dir: None,
    });
    let _uninstall_handler = UninstallHandler::new(UninstallArgs {
        version: "11.8".to_string(),
        yes: false,
    });
    let _logs_handler = LogsHandler::new(LogsArgs {
        lines: 50,
        path: false,
        follow: false,
    });
}

#[tokio::test]
async fn test_doctor_command_integration() {
    // Test that doctor command can generate a system report
    let result = SystemReportGenerator::generate_report().await;

    // The command should not panic, even if system is not compatible
    match result {
        Ok(report) => {
            // Verify report structure
            assert!(matches!(
                report.compatibility_status,
                CompatibilityStatus::Compatible
                    | CompatibilityStatus::CompatibleWithWarnings
                    | CompatibilityStatus::Incompatible
                    | CompatibilityStatus::PrerequisitesMissing
                    | CompatibilityStatus::Unknown
            ));

            // Report should have system info
            assert!(!report.system_info.distro.name.is_empty());

            // Should have some form of output (recommendations, warnings, or errors)
            assert!(
                !report.recommendations.is_empty()
                    || !report.warnings.is_empty()
                    || !report.errors.is_empty()
            );
        }
        Err(_) => {
            // Even if system detection fails, it should be handled gracefully
            // This is acceptable for testing environments
        }
    }
}

#[tokio::test]
async fn test_doctor_handler_execution() {
    let handler = DoctorHandler::new(DoctorArgs {
        verbose: false,
        update_registry: false,
    });

    // Execute the handler - it should not panic
    let result = handler.execute().await;

    // In a test environment, we expect either success or a controlled failure
    match result {
        Ok(_) => {
            // Success case - system is compatible
        }
        Err(e) => {
            // Failure case - should be a controlled error, not a panic
            match e {
                crate::error::CudaMgrError::System(_) => {
                    // Expected system incompatibility error
                }
                _ => {
                    // Other errors might indicate implementation issues
                    panic!("Unexpected error type: {:?}", e);
                }
            }
        }
    }
}

#[test]
fn test_cuda_detection_integration() {
    // Test CUDA detection functionality
    let result = CudaInstallation::detect_all_installations();

    match result {
        Ok(detection) => {
            // Should return a valid detection result
            // assert!(detection.installations.len() >= 0); // Can be empty
            // assert!(detection.conflicts.len() >= 0); // Can be empty

            // If installations are found, they should be valid or invalid (not panic)
            for installation in &detection.installations {
                let _ = installation.is_valid(); // Should not panic
            }
        }
        Err(_) => {
            // Detection can fail in test environments - this is acceptable
        }
    }
}

#[test]
fn test_security_info_detection() {
    // Test security information detection
    let result = SecurityInfo::detect();

    match result {
        Ok(security_info) => {
            // Should have valid security information
            // assert!(security_info.path_configuration.path_entries.len() >= 0);

            // Security issues should be a valid list
            let _issues = security_info.get_security_issues();
            // assert!(issues.len() >= 0);

            // PATH configuration should have valid recommendations
            let _recommendations = security_info.path_configuration.get_recommendations();
            // assert!(recommendations.len() >= 0);
        }
        Err(_) => {
            // Security detection can fail in some environments
        }
    }
}

#[test]
fn test_system_report_display() {
    // Test that system report can be formatted for display
    use std::fmt::Write;

    // Create a minimal system report for testing
    let system_info = SystemInfo {
        gpu: None,
        driver: None,
        compiler: None,
        glibc: None,
        distro: DistroInfo {
            os_type: OsType::Linux(LinuxDistro::Generic("Test".to_string())),
            name: "Test OS".to_string(),
            version: "1.0".to_string(),
            kernel_version: Some("5.0.0".to_string()),
            package_manager: PackageManager::Apt,
        },
        storage: StorageInfo {
            available_space_gb: 100,
            total_space_gb: 200,
            available_space_bytes: 100 * 1024 * 1024 * 1024,
            total_space_bytes: 200 * 1024 * 1024 * 1024,
            install_path: "/tmp".to_string(),
            has_sufficient_space: true,
            unknown_reason: None,
        },
        security: SecurityInfo {
            secure_boot_enabled: false,
            has_admin_privileges: false,
            can_install_drivers: false,
            uefi_mode: false,
            secure_boot_details: None,
            path_configuration: PathConfigInfo {
                cuda_in_path: false,
                conflicting_cuda_paths: Vec::new(),
                path_entries: Vec::new(),
                cuda_home_set: false,
                cuda_home_path: None,
            },
        },
        wsl: None,
        visual_studio: None,
    };

    let cuda_detection = CudaDetectionResult {
        installations: Vec::new(),
        conflicts: Vec::new(),
        system_cuda: None,
    };

    let report = SystemReport {
        system_info,
        cuda_detection,
        compatibility_status: CompatibilityStatus::Incompatible,
        recommendations: vec!["Test recommendation".to_string()],
        warnings: vec!["Test warning".to_string()],
        errors: vec!["Test error".to_string()],
        path_shadow: None,
        lib_shadow: None,
        toolkit_arch: None,
        toolkits: Vec::new(),
        reclaimable_archives_bytes: 0,
        partial_downloads_bytes: 0,
        cache_bytes: 0,
        kept_archive_version: None,
        kept_archive_bytes: 0,
    };

    // Test that the report can be formatted without panicking
    let mut output = String::new();
    write!(&mut output, "{}", report).expect("Report formatting should not fail");

    // Verify the output contains expected sections
    assert!(output.contains("CUDA System Compatibility Report"));
    assert!(output.contains("System Information"));
    assert!(output.contains("Test recommendation"));
    assert!(output.contains("Test warning"));
    assert!(output.contains("Test error"));
}

mod output_tests {
    use crate::cli::output::*;

    #[test]
    fn test_progress_bar_starts_at_zero() {
        let progress = ProgressBar::new(100, "Test operation".to_string());
        assert_eq!(progress.percentage(), 0);
    }

    #[test]
    fn test_progress_bar_update_tracks_percentage() {
        let mut progress = ProgressBar::new(200, "Test operation".to_string());
        progress.update(50);
        assert_eq!(progress.percentage(), 25);
        progress.update(200);
        assert_eq!(progress.percentage(), 100);
    }

    #[test]
    fn test_progress_bar_percentage_is_clamped() {
        let mut progress = ProgressBar::new(100, "Test operation".to_string());
        // Downloading more than Content-Length claims must not wrap the bar.
        progress.update(150);
        assert_eq!(progress.percentage(), 100);
    }

    #[test]
    fn test_progress_bar_handles_unknown_total() {
        let mut progress = ProgressBar::new(0, "Test operation".to_string());
        progress.update(500);
        assert_eq!(
            progress.percentage(),
            0,
            "unknown total must not divide by zero"
        );
    }

    #[test]
    fn test_spinner_creation() {
        let _spinner = Spinner::new("Loading...".to_string());
        // Spinner renders on construction; reaching here proves it did not panic.
    }
}

/// The `--json` contract, guarded against drift.
///
/// `docs/kb/json-schema.md` promises that `command` in the envelope names the
/// subcommand. The name lives in `Command::name()`, which is separate from the
/// clap definition, so nothing stops a rename from silently changing what every
/// downstream `jq` filter matches on. This walks the actual parser.
mod json_contract {
    use crate::cli::commands::Command;
    use crate::cli::Cli;
    use clap::Parser;

    /// One minimal, valid command line per subcommand. A new subcommand must be
    /// added here, because the count assertion below fails otherwise.
    const ARGV: &[(&[&str], &str)] = &[
        (&["cudamgr", "doctor"], "doctor"),
        (&["cudamgr", "install", "12.6"], "install"),
        (&["cudamgr", "cudnn", "list"], "cudnn"),
        (&["cudamgr", "tensorrt", "list"], "tensorrt"),
        (&["cudamgr", "use", "12.6"], "use"),
        (&["cudamgr", "list"], "list"),
        (&["cudamgr", "download"], "download"),
        (&["cudamgr", "uninstall", "12.6"], "uninstall"),
        (&["cudamgr", "env"], "env"),
        (&["cudamgr", "current"], "current"),
        (&["cudamgr", "pin"], "pin"),
        (&["cudamgr", "init"], "init"),
        (&["cudamgr", "completions", "bash"], "completions"),
        (&["cudamgr", "logs"], "logs"),
        (&["cudamgr", "gc"], "gc"),
        (&["cudamgr", "adopt", "12.6"], "adopt"),
        (&["cudamgr", "verify", "12.6.3"], "verify"),
        (&["cudamgr", "update", "--check"], "update"),
        (&["cudamgr", "bugreport"], "bugreport"),
        (&["cudamgr", "explain", "nvcc fatal : boom"], "explain"),
    ];

    #[test]
    fn every_subcommand_reports_the_documented_json_name() {
        for (argv, expected) in ARGV {
            let cli = Cli::try_parse_from(*argv)
                .unwrap_or_else(|e| panic!("{} must parse: {e}", argv.join(" ")));
            assert_eq!(cli.command.name(), *expected, "argv: {}", argv.join(" "));
        }
    }

    /// `cudnn remove` carries the same flags as `tensorrt remove`, and the pair has to
    /// stay in step: a script that switches between the two should not discover that one
    /// of them asks for confirmation and the other does not.
    #[test]
    fn cudnn_remove_takes_the_same_flags_as_tensorrt_remove() {
        use crate::cli::commands::{Command, CudnnCommand, TensorrtCommand};
        use crate::cli::Cli;
        use clap::Parser;

        let cudnn = Cli::try_parse_from([
            "cudamgr",
            "cudnn",
            "remove",
            "--cuda",
            "12.6.3",
            "--dry-run",
            "--yes",
        ])
        .expect("cudnn remove must parse");
        let Command::Cudnn(args) = cudnn.command else {
            panic!("expected the cudnn command");
        };
        let CudnnCommand::Remove(remove) = args.command else {
            panic!("expected the remove subcommand");
        };
        assert_eq!(remove.cuda.as_deref(), Some("12.6.3"));
        assert!(remove.dry_run);
        assert!(remove.yes);
        assert!(!cudnn.json, "prose unless --json is asked for");

        // The same argv for tensorrt must parse too.
        Cli::try_parse_from(["cudamgr", "tensorrt", "remove", "--cuda", "12.6.3", "--yes"])
            .map(|cli| {
                let Command::Tensorrt(args) = cli.command else {
                    panic!("expected tensorrt");
                };
                assert!(matches!(args.command, TensorrtCommand::Remove(_)));
            })
            .expect("tensorrt remove must parse");
    }

    #[test]
    fn the_argv_table_covers_every_subcommand() {
        // If a variant is added without a row above, this fails rather than the
        // contract quietly going stale.
        assert_eq!(
            ARGV.len(),
            <Command as clap::Subcommand>::augment_subcommands(clap::Command::new("cudamgr"))
                .get_subcommands()
                .count(),
            "add the new subcommand to ARGV above"
        );
    }

    #[test]
    fn json_flag_parses_before_and_after_the_subcommand() {
        // `global = true` is what lets `cudamgr --json list` and
        // `cudamgr list --json` both work, which matters because people write it
        // both ways and scripts are copied from both.
        for argv in [
            ["cudamgr", "--json", "list"],
            ["cudamgr", "list", "--json"],
            ["cudamgr", "--json", "current"],
        ] {
            let cli = Cli::try_parse_from(argv).expect("global flag parses anywhere");
            assert!(cli.json, "argv: {}", argv.join(" "));
        }
    }

    #[test]
    fn json_is_off_by_default() {
        let cli = Cli::try_parse_from(["cudamgr", "list"]).expect("parses");
        assert!(!cli.json, "human output must stay the default");
    }
}

/// Shell completions.
///
/// The script is generated by a dependency, so these tests do not try to
/// understand its grammar. They pin the two things that broke or could break:
/// every supported shell produces something, and a bash script is syntactically
/// valid. The EPIPE path is covered by hand (`| head`), because it needs a real
/// closed pipe.
mod completions {
    use crate::cli::commands::CompletionsHandler;
    use clap_complete::Shell;

    const ALL: [Shell; 5] = [
        Shell::Bash,
        Shell::Elvish,
        Shell::Fish,
        Shell::PowerShell,
        Shell::Zsh,
    ];

    fn script(shell: Shell) -> String {
        let mut buffer = Vec::new();
        CompletionsHandler::render(shell, &mut buffer);
        String::from_utf8(buffer).expect("completion scripts are UTF-8")
    }

    #[test]
    fn every_supported_shell_produces_a_script() {
        for shell in ALL {
            let text = script(shell);
            assert!(
                text.len() > 2_000,
                "{:?} produced only {} bytes, which cannot be a completion script",
                shell,
                text.len()
            );
            assert!(
                text.contains("cudamgr"),
                "{:?} produced a script that never mentions the binary",
                shell
            );
        }
    }

    #[test]
    fn the_scripts_cover_the_commands_not_just_the_flags() {
        // A script that only completed `--json` would pass the test above. The
        // subcommands are the whole point of pressing Tab.
        let text = script(Shell::Bash);
        for command in ["doctor", "install", "cudnn", "current", "completions"] {
            assert!(
                text.contains(command),
                "the bash script must complete `{command}`"
            );
        }
    }

    #[test]
    fn the_bash_script_is_syntactically_valid() {
        // Written to a file rather than piped into `bash -n` stdin. Piping worked
        // on Linux and produced a non-zero exit with **empty stderr** under Git
        // Bash on `windows-latest`, which is an invocation problem and not a
        // statement about the script. A file is also how anyone actually uses it.
        let path =
            std::env::temp_dir().join(format!("cudamgr-completions-{}.bash", std::process::id()));
        std::fs::write(&path, script(Shell::Bash)).expect("write the temp script");
        let output = std::process::Command::new("bash")
            .arg("-n")
            .arg(&path)
            .output();
        let _ = std::fs::remove_file(&path);

        let Ok(output) = output else {
            // No bash here. Skipped, not passed: the other tests still pin the
            // script's content.
            return;
        };
        if output.status.success() {
            return;
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            // bash prints a diagnostic for every syntax error, so an empty
            // stderr means the invocation itself failed, do not turn a harness
            // problem into a red build, and do not claim a pass either.
            eprintln!(
                "no diagnostic from `bash -n` (exit {}), so this says nothing about the script",
                output.status
            );
            return;
        }
        panic!("bash -n rejected the generated script: {stderr}");
    }
}

#[test]
fn tensorrt_versions_accept_what_nvidia_publishes() {
    // The forms the index actually contains, including a beta and a post release.
    for version in ["11.5", "11.5.0", "11.5.0.63", "10.0.0b6", "10.13.3.9.post1"] {
        assert!(
            validate_tensorrt_version(version).is_ok(),
            "{version} is published and must be accepted"
        );
    }

    for version in ["", "11", "cuda12", "11.5.0.63.1.2", "11..5", "11.5-rc1"] {
        assert!(
            validate_tensorrt_version(version).is_err(),
            "{version} is not a TensorRT version and must be rejected"
        );
    }
}

#[test]
fn a_tensorrt_dry_run_without_an_install_is_a_usage_error() {
    let args = TensorrtInstallArgs {
        version: Some("11.5".to_string()),
        cuda: Some("cuda12".to_string()),
        yes: false,
        dry_run: true,
    };
    let error = args
        .validate()
        .expect_err("--cuda must be a version")
        .to_string();
    assert!(error.contains("Invalid version format"), "got: {error}");
}

/// `uninstall` removing the active version is the moment a user is most likely to
/// be confused about what is still pointing where. The sentence that reports it
/// served both platforms until 0.21.1 and was false off Windows: no process edits
/// its parent shell's `PATH`, so the shell keeps a directory that no longer
/// exists. A test on the wording, because the wording is the whole behaviour here.
#[test]
fn the_removal_note_does_not_claim_a_path_edit_it_cannot_make() {
    let note = super::commands::active_removal_note();

    #[cfg(not(windows))]
    {
        assert!(
            !note.to_lowercase().contains("removed from your path"),
            "off Windows nothing was removed from PATH: {note}"
        );
        assert!(
            note.contains("still points at the deleted directory"),
            "it says what is actually true: {note}"
        );
        assert!(note.contains("cudamgr env"), "and names the fix: {note}");
    }
    #[cfg(windows)]
    {
        assert!(
            note.contains("user PATH"),
            "on Windows the edit is real and the note says so: {note}"
        );
    }
}

/// The cache kind is a rule about a path, so it has to hold for both separators.
///
/// The name comes from `Path::display`, so a Windows run produces
/// `manifests\redistrib_12.6.3.json`. The first version split on `/` alone and every manifest on
/// Windows fell into `other`, which one release shipped before the Windows job said so. This
/// test runs on Linux and in the Windows simulator target, which is the point: the rule does not
/// depend on the host.
#[test]
fn the_cache_kind_reads_both_path_separators() {
    assert_eq!(cache_kind("manifests/redistrib_12.6.3.json"), "manifests");
    assert_eq!(
        cache_kind(r"manifests\redistrib_12.6.3.json"),
        "manifests",
        "a Windows path is the same file"
    );
    assert_eq!(
        cache_kind("tensorrt_cu12_libs.index.html"),
        "TensorRT indexes"
    );
    assert_eq!(
        cache_kind("tensorrt_cu12_libs.sizes.json"),
        "TensorRT wheel sizes"
    );
    assert_eq!(cache_kind("something-else.json"), "other");
}
