//! Can the selected toolkit build for the card in this machine?
//!
//! Two facts decide it, and both are read rather than tabulated. The card's compute
//! capability comes from the driver (`nvidia-smi`), and the toolkit's list of
//! architectures comes from its own `nvcc --list-gpu-arch`, which needs no host
//! compiler and no GPU. That matters: the answer arrives on a machine whose GCC is too
//! new to compile anything, which is exactly the machine where a user is stuck.
//!
//! A table in the source ("CUDA 12.8 is the first that knows `sm_120`") would be wrong
//! the week a card ships, so there is no table. What is here is the comparison and the
//! sentence, kept in one place because `doctor` and `verify` both ask it.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

/// One entry of an `nvcc` architecture list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchEntry {
    /// The name as nvcc printed it, `compute_120`.
    pub name: String,
    /// The parsed version, `(12, 0)`.
    pub key: (u32, u32),
}

/// `sm_120` is 12.0 and `sm_75` is 7.5: the last digit is the minor version.
///
/// `compute_90a` carries a suffix for a variant and targets the same card as `9.0`, so
/// the suffix is dropped. Sorting the strings instead would call `sm_90` newer than
/// `sm_100`, and nvcc prints its own list out of order anyway (`compute_107` comes after
/// `compute_121` in the 13.5.1 list).
pub fn arch_key(value: &str) -> Option<(u32, u32)> {
    let number = value.split_once('_').map(|(_, rest)| rest)?;
    let digits: String = number.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 2 {
        return None;
    }
    let major: u32 = digits[..digits.len() - 1].parse().ok()?;
    let minor: u32 = digits[digits.len() - 1..].parse().ok()?;
    Some((major, minor))
}

/// The architectures this `nvcc` says it knows, sorted by version.
///
/// `None` means nvcc did not answer, and then the caller must say nothing: an invented
/// verdict is worse than a missing line.
pub fn supported_archs(nvcc: &Path) -> Option<Vec<ArchEntry>> {
    let output = Command::new(nvcc).arg("--list-gpu-arch").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut entries: Vec<ArchEntry> = Vec::new();
    for line in text.lines() {
        let token = line.trim();
        if !token.starts_with("compute_") {
            continue;
        }
        if let Some(key) = arch_key(token) {
            if !entries.iter().any(|entry| entry.name == token) {
                entries.push(ArchEntry {
                    name: token.to_string(),
                    key,
                });
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    entries.sort_by_key(|entry| entry.key);
    Some(entries)
}

/// What `doctor` can say about the selected toolkit and the card in this machine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardSupport {
    /// The toolkit the list was read from.
    pub toolkit: String,
    /// The card's architecture, when the driver could name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// The newest architecture this toolkit knows.
    pub newest: String,
    /// How many it lists.
    pub count: usize,
    /// Whether the card is in the list. Absent when there is no card to compare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_supported: Option<bool>,
    /// Whether this is the version `cudamgr` would use. When nothing is selected, the
    /// line is about the best installed candidate instead, and it has to say so.
    #[serde(default = "default_true")]
    pub selected: bool,
    /// Whether cudamgr installed this toolkit. False means it was found on the machine,
    /// `/opt/cuda` after an `apt` install or an NVIDIA runfile, and then `cudamgr use`
    /// cannot select it: the toolkit is reported, not managed.
    ///
    /// Emitted always, like `selected`, because the two flags are what a caller branches
    /// on and a missing field would make "not ours" look like "old document".
    #[serde(default = "default_true")]
    pub managed: bool,
    /// Another installed toolkit that can build for the card, when this one cannot.
    ///
    /// The warning is only useful if the reader knows what to do next, and the answer is
    /// often "you already have one that works". Filled by `doctor`, which is the command
    /// that can see every installed version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

fn default_true() -> bool {
    true
}

impl CardSupport {
    /// Read the list from `nvcc` and compare it with the card, if there is one.
    ///
    /// `None` when the toolkit cannot be asked, which is reported as nothing rather than
    /// as a verdict.
    pub fn inspect(toolkit: &str, nvcc: &Path, card: Option<(u32, u32)>) -> Option<Self> {
        let entries = supported_archs(nvcc)?;
        let newest = entries.last()?.name.clone();
        let card = card.and_then(|capability| {
            crate::install::verify::arch_for(Some(capability)).map(|arch| (arch, capability))
        });
        let card_supported = card
            .as_ref()
            .map(|(_, capability)| entries.iter().any(|entry| entry.key == *capability));
        Some(Self {
            toolkit: toolkit.to_string(),
            card: card.map(|(arch, _)| arch),
            newest,
            count: entries.len(),
            card_supported,
            selected: true,
            managed: true,
            suggestion: None,
        })
    }

    /// The line a person reads, or nothing when there is no card to compare against.
    ///
    /// The wording starts at the verb because the caller prints the toolkit version
    /// first: `Toolkit: 13.5.1 ✅ can build for this sm_75 card`. A build host and a
    /// container with an unreadable card both have no `card`, and neither is worth a
    /// line in `doctor`: the sentence would have to hedge, and the machine's real
    /// questions (the driver, the compiler) are already answered above it.
    pub fn sentence(&self) -> Option<String> {
        match (self.card.as_deref(), self.card_supported) {
            (Some(card), Some(true)) => {
                let tail = if self.selected {
                    String::new()
                } else if !self.managed {
                    // A toolkit cudamgr did not install: `use` cannot point at it, so the
                    // finding is that it is there and already what a shell finds.
                    "; that one is not installed by cudamgr, so it is reported rather than \
                     selected"
                        .to_string()
                } else {
                    // The reader has a working toolkit and is not using it; that is the
                    // whole finding, and it needs the command that changes it.
                    format!(
                        "; nothing is selected, so `cudamgr use {}` makes it the one a \
                         shell finds",
                        self.toolkit
                    )
                };
                Some(format!(
                    "✅ can build for this {card} card (newest it knows: {}){tail}",
                    self.newest
                ))
            }
            (Some(card), Some(false)) => {
                let next = match (&self.suggestion, self.managed) {
                    // A fix that is already on disk beats advice to download something.
                    (Some(version), _) => {
                        format!(" {version} is installed and can: run `cudamgr use {version}`.")
                    }
                    // A toolkit we did not install, with nothing of ours to offer, is not a
                    // selection problem: the machine's own CUDA is what has to move.
                    (None, false) => " A newer CUDA from NVIDIA is the fix, and the host \
                         compiler is not involved."
                        .to_string(),
                    (None, true) => {
                        " A newer CUDA is the fix, and the host compiler is not involved."
                            .to_string()
                    }
                };
                Some(format!(
                    "⚠️  cannot build for this {card} card; the newest architecture it knows is \
                     {}.{next}",
                    self.newest
                ))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{arch_key, supported_archs, CardSupport};
    use std::path::Path;

    /// `sm_120` is 12.0 and `sm_121` is 12.1, not the numbers 120 and 121.
    #[test]
    fn the_key_reads_the_last_digit_as_the_minor() {
        assert_eq!(arch_key("sm_75"), Some((7, 5)));
        assert_eq!(arch_key("sm_120"), Some((12, 0)));
        assert_eq!(arch_key("sm_121"), Some((12, 1)));
        assert_eq!(arch_key("sm_100"), Some((10, 0)));
        assert_eq!(arch_key("compute_89"), Some((8, 9)));
        assert_eq!(arch_key("sm_90a"), Some((9, 0)));
        for bad in ["sm_", "sm_7", "75", "sm_x5"] {
            assert_eq!(arch_key(bad), None, "{bad}");
        }
    }

    /// The sentence a reader gets is different for the two answers, and absent when
    /// there is nothing to compare.
    #[test]
    fn the_sentence_follows_the_comparison() {
        let supported = CardSupport {
            toolkit: "13.5.1".to_string(),
            card: Some("sm_75".to_string()),
            newest: "compute_121".to_string(),
            count: 13,
            card_supported: Some(true),
            selected: true,
            managed: true,
            suggestion: None,
        };
        let line = supported.sentence().expect("a card is known");
        assert!(line.contains("can build for this sm_75 card"), "{line}");
        assert!(line.contains("compute_121"), "{line}");

        let refused = CardSupport {
            toolkit: "11.8.0".to_string(),
            card: Some("sm_120".to_string()),
            newest: "compute_90".to_string(),
            count: 16,
            card_supported: Some(false),
            selected: true,
            managed: true,
            suggestion: None,
        };
        let line = refused.sentence().expect("a card is known");
        assert!(line.contains("cannot build for this sm_120 card"), "{line}");
        assert!(line.contains("compute_90"), "{line}");
        assert!(line.contains("host compiler is not involved"), "{line}");
        assert!(
            !line.contains("cudamgr use"),
            "nothing else is installed: {line}"
        );

        // A machine where nothing is selected: the finding is that the toolkit is
        // installed and not in use, and the sentence has to carry the command.
        let unselected = CardSupport {
            selected: false,
            ..supported.clone()
        };
        let line = unselected.sentence().expect("a card is known");
        assert!(line.contains("nothing is selected"), "{line}");
        assert!(line.contains("cudamgr use 13.5.1"), "{line}");
        assert!(line.contains("can build for this sm_75 card"), "{line}");

        // The same warning, with a toolkit on disk that can do it.
        let fixable = CardSupport {
            suggestion: Some("13.5.1".to_string()),
            ..refused.clone()
        };
        let line = fixable.sentence().expect("a card is known");
        assert!(line.contains("run `cudamgr use 13.5.1`"), "{line}");
        assert!(
            !line.contains("host compiler is not involved"),
            "the compiler is not the story when the fix is one command: {line}"
        );

        let no_card = CardSupport {
            toolkit: "13.5.1".to_string(),
            card: None,
            newest: "compute_121".to_string(),
            count: 13,
            card_supported: None,
            selected: true,
            managed: true,
            suggestion: None,
        };
        assert_eq!(no_card.sentence(), None, "a build host is not a verdict");
    }

    /// A nvcc that will not answer produces no answer, not an empty one.
    #[test]
    fn an_nvcc_that_will_not_list_returns_none() {
        assert_eq!(supported_archs(Path::new("/nonexistent/nvcc")), None);
    }
}
