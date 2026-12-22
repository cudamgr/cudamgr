//! One download progress line, rendered the same way everywhere.
//!
//! `install`, `cudnn install` and `tensorrt install` each grew their own copy of this
//! closure: the same 150 ms throttle, the same percentage arithmetic over
//! `Option<u64>`, the same `\r` and the same final newline. Three copies is three places
//! to fix a bug, and they had already started to differ in what they printed before the
//! numbers (an artifact index for a toolkit, `[1/1]` for an add-on).
//!
//! What they all lacked was a sense of time. A cuDNN archive is 1.1 GB and a TensorRT
//! wheel is over 4 GB; on the connection most people have, a percentage that inches up
//! tells you nothing about whether to wait or go to lunch. The line carries throughput and
//! an estimate, both derived from bytes and one clock reading.
//!
//! Redirected output stays silent. A progress line that writes `\r` into a log file is a
//! log file with one enormous line in it, and CI has no human waiting on a percentage.

use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

use crate::install::downloader::format_bytes;

/// How often the line is rewritten. Below this the terminal spends more time printing than
/// the download spends transferring, and the number is unreadable anyway.
const REDRAW_EVERY: Duration = Duration::from_millis(150);

/// Width the label may take before it is cut. The rest of the line is fixed-width, so this
/// keeps a redraw on one terminal row for the usual 80 to 120 column window.
const LABEL_WIDTH: usize = 42;

/// One live progress line for one artifact.
pub struct Progress {
    label: String,
    interactive: bool,
    started: Instant,
    last_draw: Instant,
    /// How many times the line was drawn, so `finish` only closes a line it opened and a
    /// test can count instead of comparing clock readings.
    draws: usize,
}

impl Progress {
    /// A line that draws only when a human is watching `stderr`.
    pub fn new(label: impl Into<String>) -> Self {
        Self::with_interactive(label, std::io::stderr().is_terminal())
    }

    /// The same line with the decision handed in, which is what a test can do.
    pub fn with_interactive(label: impl Into<String>, interactive: bool) -> Self {
        let now = Instant::now();
        Self {
            label: label.into(),
            interactive,
            started: now,
            // Backdated by one window so the first call always draws. That call is the
            // resume point, and a download that picks up at 80% has to say 80% before it
            // says anything else; leaving `last_draw` at `now` swallowed exactly that
            // report whenever it arrived inside the first 150 ms.
            last_draw: now.checked_sub(REDRAW_EVERY).unwrap_or(now),
            draws: 0,
        }
    }

    /// Draws so far. A test asserts on this rather than on an `Instant`, which is not
    /// guaranteed to move between two calls on a coarse clock.
    pub fn draws(&self) -> usize {
        self.draws
    }

    /// Redraw at most every [`REDRAW_EVERY`], and always on the final chunk.
    pub fn tick(&mut self, done: u64, total: Option<u64>) {
        if !self.interactive {
            return;
        }
        let finished = total.is_some_and(|total| done >= total);
        if !finished && self.last_draw.elapsed() < REDRAW_EVERY {
            return;
        }
        self.last_draw = Instant::now();
        self.draws += 1;
        eprint!(
            "\r{}",
            render(&self.label, done, total, self.started.elapsed())
        );
        let _ = std::io::stderr().flush();
    }

    /// Close the line so the next message starts at column zero.
    pub fn finish(&mut self) {
        if self.interactive && self.draws > 0 {
            eprintln!();
        }
    }
}

/// The line itself, without the carriage return.
///
/// Pure so the arithmetic can be tested without a terminal: percentage, transferred bytes,
/// throughput and the remaining estimate all come from three numbers and the truth of
/// whether `total` is known.
pub fn render(label: &str, done: u64, total: Option<u64>, elapsed: Duration) -> String {
    let label = truncate(label, LABEL_WIDTH);
    let seconds = elapsed.as_secs_f64();
    // One chunk arriving within the first instant would otherwise divide by zero and print
    // an infinite rate.
    let rate = if seconds > 0.001 {
        done as f64 / seconds
    } else {
        0.0
    };

    match total.filter(|total| *total > 0) {
        Some(total) => {
            let pct = (done as f64 / total as f64 * 100.0).min(100.0);
            let mut line = format!(
                "  {} {:>5.1}%  {} / {}",
                label,
                pct,
                format_bytes(done),
                format_bytes(total)
            );
            if rate > 0.0 {
                line.push_str(&format!("  {}/s", format_bytes(rate as u64)));
                let remaining = total.saturating_sub(done);
                if remaining > 0 && rate > 0.0 {
                    line.push_str(&format!("  ETA {}", clock(remaining as f64 / rate)));
                }
            }
            line
        }
        // No content length: a byte count and a rate are still honest, a percentage would
        // not be.
        None => {
            let mut line = format!("  {}  {}", label, format_bytes(done));
            if rate > 0.0 {
                line.push_str(&format!("  {}/s", format_bytes(rate as u64)));
            }
            line
        }
    }
}

/// `mm:ss` under an hour, `h:mm:ss` over it. No locale, no unit words.
fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (hours, minutes, seconds) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Cut a long filename in the middle so the start and the extension both survive.
fn truncate(label: &str, width: usize) -> String {
    let characters: Vec<char> = label.chars().collect();
    if characters.len() <= width {
        return label.to_string();
    }
    let keep = width.saturating_sub(1);
    let head = keep - keep / 2;
    let tail = keep / 2;
    format!(
        "{}…{}",
        characters[..head].iter().collect::<String>(),
        characters[characters.len() - tail..]
            .iter()
            .collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_total_reports_percentage_speed_and_estimate() {
        let line = render(
            "[1/6] cuda_cudart.tar.xz",
            120_000_000,
            Some(240_000_000),
            Duration::from_secs(10),
        );
        assert!(line.contains("50.0%"), "{line}");
        assert!(line.contains("/s"), "throughput: {line}");
        assert!(line.contains("ETA 00:10"), "estimate: {line}");
    }

    #[test]
    fn an_unknown_total_reports_bytes_without_inventing_a_percentage() {
        let line = render("[1/1] something", 5_000_000, None, Duration::from_secs(2));
        assert!(!line.contains('%'), "no percentage without a total: {line}");
        assert!(!line.contains("ETA"), "{line}");
        assert!(line.contains("/s"), "{line}");
    }

    #[test]
    fn the_first_instant_does_not_divide_by_zero() {
        // One chunk can arrive before the clock has moved at all.
        let line = render("[1/1] x", 10, Some(100), Duration::ZERO);
        assert!(!line.contains("inf"), "{line}");
        assert!(!line.contains("NaN"), "{line}");
        assert!(line.contains("10.0%"), "{line}");
    }

    #[test]
    fn a_long_name_is_cut_in_the_middle_and_keeps_its_extension() {
        let label = "cudnn-linux-x86_64-9.17.1.4_cuda12-archive.tar.xz";
        let line = render(label, 1, Some(2), Duration::from_secs(1));
        assert!(line.contains('…'), "{line}");
        assert!(line.contains(".tar.xz"), "{line}");
        assert!(!line.contains("cuda12-archive.tar.xz  "), "{line}");
    }

    #[test]
    fn a_redirected_stream_never_draws() {
        let mut progress = Progress::with_interactive("[1/1] x", false);
        progress.tick(50, Some(100));
        progress.finish();
        assert_eq!(progress.draws(), 0, "a redirected stream draws nothing");
    }

    #[test]
    fn the_first_call_draws_even_inside_the_window() {
        // The first callback carries the resume offset: a download picking up at 80% must
        // not spend its first 150 ms showing nothing.
        let mut progress = Progress::with_interactive("[1/1] x", true);
        progress.tick(10, Some(100));
        assert_eq!(progress.draws(), 1);
    }

    #[test]
    fn the_throttle_drops_repeats_but_never_the_last_chunk() {
        let mut progress = Progress::with_interactive("[1/1] x", true);
        progress.tick(10, Some(100));
        assert_eq!(progress.draws(), 1);
        // Inside the window: dropped.
        progress.tick(20, Some(100));
        assert_eq!(progress.draws(), 1);
        // Completion is never dropped, because the last number is the one people look at.
        progress.tick(100, Some(100));
        assert_eq!(progress.draws(), 2);
    }

    #[test]
    fn an_hour_long_download_gets_an_hour_shaped_estimate() {
        assert_eq!(clock(0.0), "00:00");
        assert_eq!(clock(59.6), "01:00");
        assert_eq!(clock(3_661.0), "1:01:01");
    }
}
