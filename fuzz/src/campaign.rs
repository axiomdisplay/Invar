//! Campaign orchestration over the fuzz targets.
//!
//! # Purpose
//!
//! The campaign distributes one fixed iteration budget over every
//! fuzz target, records the outcome buckets and findings of each
//! target, writes one artifact per finding, and renders the evidence
//! report of the complete run.
//!
//! # How It Works
//!
//! Every target owns one named share of the budget. The campaign
//! derives one independent random stream per target from the campaign
//! seed and the table position, so the iterations of one target never
//! change the inputs of another, and a filtered run of one target
//! reproduces its share of the full campaign. The parser target owns
//! one donor ring of recent mutations.
//!
//! The default budget is 100000 iterations over thirteen targets. The
//! share table in this module is the definition of the default
//! campaign; the report states the executed count of every target.
//!
//! # Error Handling
//!
//! A missing corpus directory fails the campaign before any iteration
//! runs. Findings fail the campaign at the end, after every target has
//! run, so one failure never hides another. A target that produces
//! more than the finding cap stops early and records the stop.

use core::fmt::Write as _;
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use crate::corpus::{self, Case};
use crate::rng::Rng;
use crate::targets;

/// The definition of one fuzz target.
struct TargetSpec {
    /// The target name used on the command line and in the report.
    name: &'static str,
    /// The property statement rendered into the report.
    property: &'static str,
    /// The default iteration share of the campaign.
    share: u64,
    /// The dispatch of the target.
    kind: TargetKind,
}

/// The dispatch kinds of the targets.
enum TargetKind {
    /// Arena and byte store operations.
    Arena,
    /// Raw text lexing.
    LexerBytes,
    /// Unicode text lexing.
    LexerUnicode,
    /// Mutated corpus parsing.
    ParserBytes,
    /// Token soup parsing.
    ParserTokens,
    /// Generated core program checking.
    GeneratorCheck,
    /// Generated core program execution.
    GeneratorRun,
    /// Generated core program emission.
    GeneratorLlvm,
    /// Full profile surface checking.
    GeneratorFullCheck,
    /// Ownership violation checking.
    BorrowConflicts,
    /// Mutated corpus checking.
    CorpusMutateCheck,
    /// Mutated corpus execution.
    CorpusMutateRun,
    /// Source map translation and rendering.
    SourceMap,
}

/// The maximum number of findings one target records before it stops.
const FINDING_CAP: usize = 32;

/// The default target table.
///
/// The shares sum to 100000, which is the default campaign budget.
const TARGETS: [TargetSpec; 13] = [
    TargetSpec {
        name: "arena_ops",
        property: "Arena and byte store operations keep index density, slice bounds, and capacity error reporting.",
        share: 10_000,
        kind: TargetKind::Arena,
    },
    TargetSpec {
        name: "lexer_bytes",
        property: "Lexing arbitrary valid UTF-8 text never panics, ends at an end of file token, and keeps spans inside the source.",
        share: 10_000,
        kind: TargetKind::LexerBytes,
    },
    TargetSpec {
        name: "lexer_unicode",
        property: "Lexing unicode text with nested comments and escapes holds the same property.",
        share: 4_000,
        kind: TargetKind::LexerUnicode,
    },
    TargetSpec {
        name: "parser_bytes",
        property: "Parsing mutated corpus sources never panics and returns a decided result.",
        share: 8_000,
        kind: TargetKind::ParserBytes,
    },
    TargetSpec {
        name: "parser_tokens",
        property: "Parsing generated token soup never panics and returns a decided result.",
        share: 6_000,
        kind: TargetKind::ParserTokens,
    },
    TargetSpec {
        name: "generator_check",
        property: "Generated core programs pass the complete static pipeline with no diagnostic.",
        share: 20_000,
        kind: TargetKind::GeneratorCheck,
    },
    TargetSpec {
        name: "generator_run",
        property: "Generated core programs complete, trap on a documented condition, or exhaust the machine budget.",
        share: 8_000,
        kind: TargetKind::GeneratorRun,
    },
    TargetSpec {
        name: "generator_llvm",
        property: "Generated core programs either emit LLVM IR text or are rejected.",
        share: 4_000,
        kind: TargetKind::GeneratorLlvm,
    },
    TargetSpec {
        name: "generator_full_check",
        property: "Generated full profile programs pass or are rejected, never an internal failure.",
        share: 4_000,
        kind: TargetKind::GeneratorFullCheck,
    },
    TargetSpec {
        name: "borrow_conflicts",
        property: "Ownership violation programs are rejected, or accepted only inside the documented set.",
        share: 8_000,
        kind: TargetKind::BorrowConflicts,
    },
    TargetSpec {
        name: "corpus_mutate_check",
        property: "Mutated corpus programs pass or are rejected, never an internal failure.",
        share: 8_000,
        kind: TargetKind::CorpusMutateCheck,
    },
    TargetSpec {
        name: "corpus_mutate_run",
        property: "Mutated corpus programs end in a legal runtime state.",
        share: 6_000,
        kind: TargetKind::CorpusMutateRun,
    },
    TargetSpec {
        name: "source_map",
        property: "Source map translation keeps line and column inside the registered file.",
        share: 4_000,
        kind: TargetKind::SourceMap,
    },
];

/// The default campaign seed.
pub const DEFAULT_SEED: u64 = 0x1D5E_A0F1;

/// The default campaign budget.
pub const DEFAULT_ITERATIONS: u64 = 100_000;

/// The configuration of one campaign run.
#[derive(Debug, Clone)]
pub struct CampaignConfig {
    /// The total iteration budget distributed over the targets.
    pub iterations: u64,
    /// The campaign seed.
    pub seed: u64,
    /// The directory that receives findings and the report.
    pub artifacts: PathBuf,
    /// The name filter; `None` runs every target.
    pub only: Option<String>,
}

impl Default for CampaignConfig {
    fn default() -> Self {
        CampaignConfig {
            iterations: DEFAULT_ITERATIONS,
            seed: DEFAULT_SEED,
            artifacts: PathBuf::from("fuzz/artifacts"),
            only: None,
        }
    }
}

/// The report of one target.
#[derive(Debug, Clone)]
pub struct TargetReport {
    /// The target name.
    pub name: &'static str,
    /// The property statement.
    pub property: &'static str,
    /// The executed iterations.
    pub iterations: u64,
    /// The outcome buckets, sorted by count.
    pub buckets: Vec<(String, u64)>,
    /// The findings of the target.
    pub findings: Vec<String>,
}

/// The report of one campaign.
#[derive(Debug, Clone)]
pub struct CampaignReport {
    /// The target reports in execution order.
    pub targets: Vec<TargetReport>,
    /// The campaign seed.
    pub seed: u64,
    /// The total executed iterations.
    pub total_iterations: u64,
    /// The total findings.
    pub total_findings: u64,
}

impl CampaignReport {
    /// Returns whether the campaign completed without a finding.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.total_findings == 0
    }

    /// Renders the evidence report of the campaign.
    ///
    /// The layout follows the report format of the verification
    /// standard: every target states its property, its bounds, and
    /// its result classification, and the campaign closes with the
    /// reproduction command.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = String::new();
        text.push_str("FUZZ CAMPAIGN REPORT\n\n");
        let _ = writeln!(text, "Campaign seed: {}", self.seed);
        let _ = writeln!(text, "Total iterations: {}", self.total_iterations);
        let _ = writeln!(text, "Total findings: {}", self.total_findings);
        for target in &self.targets {
            text.push_str("\n----------------------------------------\n");
            let _ = writeln!(text, "Target: {}", target.name);
            let _ = writeln!(text, "Property: {}", target.property);
            let _ = writeln!(text, "Iterations: {}", target.iterations);
            text.push_str("Result: ");
            if target.findings.is_empty() {
                text.push_str("CLEAN\n");
            } else {
                let _ = writeln!(text, "{} FINDINGS", target.findings.len());
            }
            let mut buckets = target.buckets.clone();
            buckets.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
            if buckets.is_empty() {
                text.push_str("Outcomes: none recorded\n");
            } else {
                text.push_str("Outcomes:\n");
                for (name, count) in buckets {
                    let _ = writeln!(text, "    {name}: {count}");
                }
            }
            for finding in &target.findings {
                let _ = writeln!(text, "Finding: {finding}");
            }
        }
        text.push_str("\n----------------------------------------\n");
        let _ = writeln!(
            text,
            "Reproduction Command: cargo run --locked --quiet -p invar-fuzz -- --seed {} --iterations {}",
            self.seed, self.total_iterations
        );
        text
    }
}

/// Returns the names and properties of every target.
#[must_use]
pub fn target_list() -> Vec<(&'static str, &'static str)> {
    TARGETS
        .iter()
        .map(|spec| (spec.name, spec.property))
        .collect()
}

/// Runs one campaign and returns its report.
///
/// # Errors
///
/// Returns a failure message when the corpus directory is missing,
/// the artifacts directory cannot be created, or the name filter
/// matches no target.
pub fn run(config: &CampaignConfig) -> Result<CampaignReport, String> {
    let cases = corpus::load()?;
    if !config.artifacts.as_os_str().is_empty() {
        prepare_artifacts(&config.artifacts)?;
    }
    let default_total: u64 = TARGETS.iter().map(|target| target.share).sum();
    let mut reports = Vec::new();
    let mut total_iterations = 0;
    let mut total_findings = 0;
    for (position, spec) in TARGETS.iter().enumerate() {
        if let Some(filter) = &config.only
            && filter != spec.name
        {
            continue;
        }
        let iterations = scale_share(config.iterations, spec.share, default_total);
        if iterations == 0 {
            continue;
        }
        let report = run_target(
            spec,
            position,
            iterations,
            config.seed,
            &cases,
            &config.artifacts,
        );
        total_iterations += report.iterations;
        total_findings += report.findings.len() as u64;
        reports.push(report);
    }
    if let Some(filter) = &config.only
        && reports.is_empty()
    {
        return Err(format!("no fuzz target is named {filter}"));
    }
    Ok(CampaignReport {
        targets: reports,
        seed: config.seed,
        total_iterations,
        total_findings,
    })
}

/// Scales one target share onto the requested budget.
fn scale_share(requested: u64, share: u64, default_total: u64) -> u64 {
    share * requested / default_total
}

/// Creates and empties the artifacts directory.
fn prepare_artifacts(directory: &Path) -> Result<(), String> {
    if directory.exists() {
        fs::remove_dir_all(directory)
            .map_err(|error| format!("clearing {} failed: {error}", directory.display()))?;
    }
    fs::create_dir_all(directory)
        .map_err(|error| format!("creating {} failed: {error}", directory.display()))
}

/// Runs one target for its iterations.
fn run_target(
    spec: &TargetSpec,
    position: usize,
    iterations: u64,
    seed: u64,
    cases: &[Case],
    artifacts: &Path,
) -> TargetReport {
    // Every target derives its own stream from the campaign seed and
    // the table position, so a filtered run reproduces the share of
    // the full campaign exactly.
    let mut rng = Rng::new(
        seed.wrapping_add(
            u64::try_from(position)
                .unwrap_or(0)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15),
        ),
    );
    let mut donors: Vec<String> = Vec::new();
    let artifact_count = Cell::new(0usize);
    let mut write_artifacts = |target: &str, input: &str, detail: &str| {
        let index = artifact_count.get();
        artifact_count.set(index + 1);
        let stem = format!("{target}-finding-{index}");
        let input_path = artifacts.join(format!("{stem}.iv"));
        let detail_path = artifacts.join(format!("{stem}.txt"));
        let _ = fs::write(&input_path, input);
        let _ = fs::write(&detail_path, detail);
    };
    let mut recorder = targets::Recorder {
        target: spec.name,
        artifacts: &mut write_artifacts,
        buckets: Vec::new(),
        findings: Vec::new(),
    };
    let mut executed = 0u64;
    for _ in 0..iterations {
        executed += 1;
        match spec.kind {
            TargetKind::Arena => targets::target_arena_ops(&mut rng, &mut recorder),
            TargetKind::LexerBytes => targets::target_lexer_bytes(&mut rng, &mut recorder),
            TargetKind::LexerUnicode => targets::target_lexer_unicode(&mut rng, &mut recorder),
            TargetKind::ParserBytes => {
                targets::target_parser_bytes(&mut rng, &mut recorder, cases, &mut donors);
            }
            TargetKind::ParserTokens => targets::target_parser_tokens(&mut rng, &mut recorder),
            TargetKind::GeneratorCheck => targets::target_generator_check(&mut rng, &mut recorder),
            TargetKind::GeneratorRun => targets::target_generator_run(&mut rng, &mut recorder),
            TargetKind::GeneratorLlvm => targets::target_generator_llvm(&mut rng, &mut recorder),
            TargetKind::GeneratorFullCheck => {
                targets::target_generator_full_check(&mut rng, &mut recorder);
            }
            TargetKind::BorrowConflicts => {
                targets::target_borrow_conflicts(&mut rng, &mut recorder);
            }
            TargetKind::CorpusMutateCheck => {
                targets::target_corpus_mutate_check(&mut rng, &mut recorder, cases);
            }
            TargetKind::CorpusMutateRun => {
                targets::target_corpus_mutate_run(&mut rng, &mut recorder, cases);
            }
            TargetKind::SourceMap => targets::target_source_map(&mut rng, &mut recorder),
        }
        if recorder.findings.len() > FINDING_CAP {
            // A broken target must not fill the disk with artifacts;
            // the run keeps the first records and stops early.
            recorder
                .findings
                .push(format!("{}: the run stopped at the finding cap", spec.name));
            break;
        }
    }
    TargetReport {
        name: spec.name,
        property: spec.property,
        iterations: executed,
        buckets: recorder.buckets,
        findings: recorder.findings,
    }
}

#[cfg(test)]
mod tests {
    use super::{CampaignConfig, DEFAULT_ITERATIONS, DEFAULT_SEED};

    /// The default campaign shares sum to the default budget.
    #[test]
    fn shares_sum_to_the_default_budget() {
        let total: u64 = super::TARGETS.iter().map(|target| target.share).sum();
        assert_eq!(total, DEFAULT_ITERATIONS);
    }

    /// The share scaling is proportional.
    #[test]
    fn share_scaling_is_proportional() {
        assert_eq!(super::scale_share(100, 20_000, 100_000), 20);
        assert_eq!(super::scale_share(200_000, 20_000, 100_000), 40_000);
        assert_eq!(super::scale_share(100_000, 20_000, 100_000), 20_000);
    }

    /// A smoke campaign over every target completes without a finding.
    #[test]
    fn smoke_campaign_is_clean() {
        let config = CampaignConfig {
            iterations: 390,
            seed: DEFAULT_SEED,
            artifacts: std::env::temp_dir().join("invar-fuzz-smoke"),
            only: None,
        };
        let report = super::run(&config).expect("the campaign must run");
        assert!(
            report.is_clean(),
            "the smoke campaign found findings:\n{}",
            report.render()
        );
    }
}
