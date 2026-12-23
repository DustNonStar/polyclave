//! D16 role-scoped memory briefs.
//!
//! The builder is a pure function over a [`MemorySnapshot`]: it decides what one
//! role may see, keeps mandatory constraints ahead of anything recent, and
//! accounts for every item it matched. [`build_role_memory_brief_from_store`]
//! is the ledger entry point; it never lets a failed or incomplete read look
//! like "this project has no conventions".
//!
//! This file is compiled once, as `polyclave_adapters::mcp::memory_brief`,
//! because the MCP server needs it and the Hub crate depends on that crate.
//! `polyclave_hub::provider::memory_brief` re-exports it with the Hub's errors.
//!
//! [`AssembledMemoryBrief::text`] is what the model reads. Every other field is
//! host-side accounting and must not be forwarded to a blind reviewer: even the
//! reason an item was withheld says something about an earlier round.

use polyclave_proto::{MemoryItemDto, MemoryKind, MemoryScope, MemoryStatus};
use polyclave_store::{MemoryFilter, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Debug, thiserror::Error)]
pub enum BriefError {
    #[error("the brief request has no repository or task")]
    Policy,
    #[error("the byte budget cannot hold the frame and its notices")]
    Limit,
    #[error("{0}")]
    Refused(String),
}
type Result<T> = std::result::Result<T, BriefError>;

/// Smallest accepted budget. It always holds the frame, every gap notice and
/// the expansion list, so a tight budget can never hide that something is missing.
pub const MIN_BRIEF_BYTES: usize = 1024;
pub const DEFAULT_BRIEF_BYTES: usize = 1900;
pub const DEFAULT_MAX_SUPPLEMENTS: usize = 12;

const EXPAND_LINE_BYTES: usize = 240;
/// `Store::find_memory` never returns more rows than this.
const STORE_PAGE: usize = 100;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BriefRole {
    Hub,
    Manager,
    Worker,
    /// The initial blind round. The blind-review allowlist always applies.
    Reviewer,
    Council,
}

impl BriefRole {
    fn label(self) -> &'static str {
        match self {
            Self::Hub => "hub",
            Self::Manager => "manager",
            Self::Worker => "worker",
            Self::Reviewer => "reviewer",
            Self::Council => "council",
        }
    }
}

/// What the task touches. Only used to select and rank, never to widen scope.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct TaskTargets {
    pub paths: Vec<String>,
    pub modules: Vec<String>,
    pub symbols: Vec<String>,
    /// Goal words, error codes, versions.
    pub keywords: Vec<String>,
}

const MAX_TEXT_PATHS: usize = 6;
const MAX_TEXT_KEYWORDS: usize = 16;

impl TaskTargets {
    /// Paths and words of a request or work order, in the order they appear.
    /// Every term costs a ledger query, so their number is bounded.
    pub fn from_text(text: &str) -> Self {
        const COMMON: &[&str] = &[
            "about", "after", "also", "before", "could", "does", "each", "from", "have", "into",
            "must", "only", "please", "should", "that", "their", "then", "there", "these", "they",
            "this", "those", "what", "when", "where", "which", "will", "with", "would", "your",
        ];
        fn push(list: &mut Vec<String>, term: &str, max: usize) {
            if list.len() < max && !list.iter().any(|held| held == term) {
                list.push(term.to_owned());
            }
        }
        let mut targets = Self::default();
        let part = |c: char| c.is_ascii_alphanumeric() || "_-./\\:".contains(c);
        for raw in text.split(|c: char| c.is_ascii() && !part(c)) {
            for run in raw.split(|c: char| !c.is_ascii()) {
                let word = run
                    .trim_end_matches(['.', ':', '-', '/', '\\'])
                    .trim_start_matches([':', '-']);
                if word.contains("://") {
                    continue;
                }
                if word.contains(['/', '\\']) {
                    if word.len() <= 256 && word.bytes().any(|b| b.is_ascii_alphanumeric()) {
                        push(&mut targets.paths, word, MAX_TEXT_PATHS);
                    }
                    continue;
                }
                let word = word.to_ascii_lowercase();
                if (4..=64).contains(&word.len()) && !COMMON.contains(&word.as_str()) {
                    push(&mut targets.keywords, &word, MAX_TEXT_KEYWORDS);
                }
            }
            // Chinese has no word separators, so its runs become character pairs.
            let chars: Vec<char> = raw.chars().collect();
            for pair in chars.windows(2) {
                if pair.iter().all(|c| !c.is_ascii() && c.is_alphabetic()) {
                    let pair: String = pair.iter().collect();
                    push(&mut targets.keywords, &pair, MAX_TEXT_KEYWORDS);
                }
            }
        }
        targets
    }
}

/// One interface item of another repository that the host authorized by ID.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AuthorizedContract {
    pub repo_cwd: String,
    pub memory_id: String,
    /// When set, only this version (see [`memory_version`]) may be served.
    pub version: Option<String>,
}

/// Scope fields must come from the authenticated session, not from the model.
#[derive(Clone, Debug)]
pub struct BriefRequest {
    pub role: BriefRole,
    pub repo_cwd: String,
    pub task_id: String,
    /// Identity that may read its own private notes. Only honoured for Managers.
    pub requester_id: Option<String>,
    pub authorized_contracts: Vec<AuthorizedContract>,
    pub targets: TaskTargets,
    /// Runs that produced the candidate under review.
    pub subject_run_ids: Vec<String>,
    pub candidate_sha: Option<String>,
    pub baseline_sha: Option<String>,
    pub byte_budget: usize,
    pub max_supplements: usize,
}

impl BriefRequest {
    pub fn new(
        role: BriefRole,
        repo_cwd: impl Into<String>,
        task_id: impl Into<String>,
        targets: TaskTargets,
    ) -> Self {
        Self {
            role,
            repo_cwd: repo_cwd.into(),
            task_id: task_id.into(),
            requester_id: None,
            authorized_contracts: vec![],
            targets,
            subject_run_ids: vec![],
            candidate_sha: None,
            baseline_sha: None,
            byte_budget: DEFAULT_BRIEF_BYTES,
            max_supplements: DEFAULT_MAX_SUPPLEMENTS,
        }
    }
}

/// Items read for one request, plus every read that failed or was cut short.
#[derive(Clone, Debug, Default)]
pub struct MemorySnapshot {
    pub items: Vec<MemoryItemDto>,
    /// Host-side reasons. They are never rendered into the brief text.
    pub unavailable: Vec<String>,
}

impl MemorySnapshot {
    pub fn available(items: Vec<MemoryItemDto>) -> Self {
        Self {
            items,
            unavailable: vec![],
        }
    }
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            items: vec![],
            unavailable: vec![reason.into()],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BriefGapKind {
    /// The read succeeded and nothing in scope applies.
    NoMatches,
    /// A relevant item was retired and no verified replacement is in scope.
    StaleSource,
    /// A relevant item exists at another version than the one in use.
    VersionMismatch,
    /// A read failed or was incomplete. Says nothing about what exists.
    RetrievalUnavailable,
}

impl BriefGapKind {
    fn notice(self) -> &'static str {
        match self {
            Self::NoMatches => "- no_matches: no verified memory in scope matches this task.\n",
            Self::StaleSource => {
                "- stale_source: relevant memory was retired without a verified replacement here.\n"
            }
            Self::VersionMismatch => {
                "- version_mismatch: relevant memory applies to another version and was left out.\n"
            }
            Self::RetrievalUnavailable => {
                "- retrieval_unavailable: memory could not be fully read. Project conventions may exist; do not assume there are none.\n"
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BriefGap {
    pub kind: BriefGapKind,
    /// Always IDs the requester is authorized to know.
    pub memory_ids: Vec<String>,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlindExclusionReason {
    WorkerSelfClaim,
    PriorReviewOutcome,
    PrivateNote,
    SubsequentFix,
    EvaluationAnswer,
    /// Otherwise allowed, but its text also carries forbidden material that
    /// cannot be separated. The host must supply a clean original.
    MixedMaterial,
    /// Not evidence for the exact baseline or candidate under review.
    NotBoundToCandidate,
    NotAllowlisted,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BlindExclusion {
    pub memory_id: String,
    pub version: String,
    pub reason: BlindExclusionReason,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryForm {
    Full,
    /// Whole title plus every whole line that carries a negation, version,
    /// exception or limit. The rest needs expansion.
    ConstraintSummary,
    /// ID and whole title only.
    Reference,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BriefEntry {
    pub memory_id: String,
    pub version: String,
    pub mandatory: bool,
    pub form: EntryForm,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExposureStatus {
    /// Matched the task but was not selected for delivery.
    RetrievedHit,
    /// The full text is in the brief.
    Delivered,
    /// Full text left out for the byte budget; the ID is in `expand_required`.
    OmittedForBudget,
    ExcludedByBlindPolicy,
    /// Host-verified execution evidence shows the item was used.
    VerifiedAdopted,
    /// Delivered, with no evidence either way. Not "the model ignored it".
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MemoryExposureRecord {
    pub memory_id: String,
    pub version: String,
    pub role: BriefRole,
    pub task_id: String,
    pub status: ExposureStatus,
}

/// Written by the host from a verified result, never from a model's own claim.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdoptionEvidence {
    pub memory_id: String,
    pub version: String,
    pub task_id: String,
    /// Locator of the evidence, for example a run and check ID.
    pub evidence_ref: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AssembledMemoryBrief {
    pub role: BriefRole,
    pub task_id: String,
    pub text: String,
    /// Items present in `text`, in order.
    pub entries: Vec<BriefEntry>,
    /// Items whose full text must be read before acting on them.
    pub expand_required: Vec<String>,
    pub gaps: Vec<BriefGap>,
    pub exclusions: Vec<BlindExclusion>,
    pub exposures: Vec<MemoryExposureRecord>,
}

/// The ledger stores a replacement as a new row, so a row's revision is its
/// `updated_at` unless its evidence names an explicit version.
pub fn memory_version(item: &MemoryItemDto) -> String {
    ["version", "interface_version"]
        .iter()
        .find_map(|key| match item.evidence.as_ref()?.get(key)? {
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .unwrap_or_else(|| item.updated_at.clone())
}

struct Candidate<'a> {
    item: &'a MemoryItemDto,
    version: String,
    contract: bool,
    mandatory: bool,
    score: u32,
}

/// Assemble the brief one role may read for one task.
pub fn build_role_memory_brief(
    request: &BriefRequest,
    snapshot: &MemorySnapshot,
) -> Result<AssembledMemoryBrief> {
    if request.repo_cwd.trim().is_empty() || request.task_id.trim().is_empty() {
        return Err(BriefError::Policy);
    }
    if request.byte_budget < MIN_BRIEF_BYTES {
        return Err(BriefError::Limit);
    }

    let latest = latest_revisions(&snapshot.items);
    let lineage = Lineage::new(&latest);

    let mut mandatory = Vec::new();
    let mut supplements = Vec::new();
    let mut exclusions = Vec::new();
    let mut stale = BTreeSet::new();
    let mut mismatched = BTreeSet::new();
    let mut seen_contracts = HashSet::new();

    for item in latest.values().copied() {
        // Scope comes first: anything outside it must not influence a score, a
        // count, a gap or an exposure record.
        let contract = match scope_of(item, request) {
            Scope::Outside => continue,
            Scope::Own => None,
            Scope::Contract(contract) => {
                seen_contracts.insert((&contract.repo_cwd, &contract.memory_id));
                Some(contract)
            }
        };
        // Never verified, so it is neither knowledge nor a gap.
        if item.status == MemoryStatus::Candidate {
            continue;
        }
        if request.role != BriefRole::Reviewer
            && has_label(item, PRIVATE_LABELS)
            && !owns_private_note(item, request)
        {
            continue;
        }

        let version = memory_version(item);
        let is_mandatory = contract.is_some() || is_mandatory(item);
        let score = relevance(item, request);
        let applies = is_mandatory || score > 0;

        if request.role == BriefRole::Reviewer {
            if let Some(reason) = blind_exclusion(item, request) {
                let incidental = matches!(
                    reason,
                    BlindExclusionReason::NotBoundToCandidate
                        | BlindExclusionReason::NotAllowlisted
                );
                // Forbidden material is always recorded. Items that merely are
                // not evidence here are only worth a record when they matched.
                if applies || !incidental {
                    if reason == BlindExclusionReason::NotBoundToCandidate {
                        mismatched.insert(item.id.clone());
                    }
                    exclusions.push(BlindExclusion {
                        memory_id: item.id.clone(),
                        version,
                        reason,
                    });
                }
                continue;
            }
        }
        if !applies {
            continue;
        }
        if !lineage.is_current(item) {
            // A replaced interface is a gap even if its successor is known to
            // the host: that successor was not authorized for this requester.
            if contract.is_some() || !lineage.has_current_successor(item) {
                stale.insert(item.id.clone());
            }
            continue;
        }
        if contract
            .and_then(|c| c.version.as_ref())
            .is_some_and(|pinned| *pinned != version)
        {
            mismatched.insert(item.id.clone());
            continue;
        }
        let candidate = Candidate {
            item,
            version,
            contract: contract.is_some(),
            mandatory: is_mandatory,
            score,
        };
        if is_mandatory {
            mandatory.push(candidate);
        } else {
            supplements.push(candidate);
        }
    }

    // An authorized interface that is absent must not vanish quietly. After a
    // failed read its state is unknown, which the unavailable gap already says.
    if snapshot.unavailable.is_empty() {
        for contract in &request.authorized_contracts {
            if contract.repo_cwd != request.repo_cwd
                && !seen_contracts.contains(&(&contract.repo_cwd, &contract.memory_id))
            {
                stale.insert(contract.memory_id.clone());
            }
        }
    }

    mandatory.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.score),
            c.item.kind != MemoryKind::Constraint,
            c.item.id.as_str(),
        )
    });
    supplements.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                supplement_rank(request.role, a.item.kind)
                    .cmp(&supplement_rank(request.role, b.item.kind))
            })
            // Recency only breaks ties.
            .then_with(|| b.item.updated_at.cmp(&a.item.updated_at))
            .then_with(|| a.item.id.cmp(&b.item.id))
    });

    let mut gaps = Vec::new();
    if !snapshot.unavailable.is_empty() {
        gaps.push(BriefGap {
            kind: BriefGapKind::RetrievalUnavailable,
            memory_ids: vec![],
            detail: snapshot.unavailable.join("; "),
        });
    }
    for (kind, ids, detail) in [
        (
            BriefGapKind::StaleSource,
            stale,
            "retired, or no longer available, without a verified replacement in scope",
        ),
        (
            BriefGapKind::VersionMismatch,
            mismatched,
            "not at the version this task is bound to",
        ),
    ] {
        if !ids.is_empty() {
            gaps.push(BriefGap {
                kind,
                memory_ids: ids.into_iter().collect(),
                detail: detail.to_owned(),
            });
        }
    }
    if gaps.is_empty() && exclusions.is_empty() && mandatory.is_empty() && supplements.is_empty() {
        gaps.push(BriefGap {
            kind: BriefGapKind::NoMatches,
            memory_ids: vec![],
            detail: "retrieval succeeded and nothing in scope matches".to_owned(),
        });
    }

    Ok(render(request, mandatory, supplements, gaps, exclusions))
}

/// Repository and memory ID. IDs alone are not trusted across repositories.
type ItemKey<'a> = (Option<&'a str>, &'a str);

/// Newest snapshot of each row. On a tie the retired one wins, so a stale cache
/// cannot resurrect an item.
fn latest_revisions(items: &[MemoryItemDto]) -> BTreeMap<ItemKey<'_>, &MemoryItemDto> {
    fn age(item: &MemoryItemDto) -> (&str, bool) {
        (&item.updated_at, item.status != MemoryStatus::Verified)
    }
    let mut latest: BTreeMap<ItemKey<'_>, &MemoryItemDto> = BTreeMap::new();
    for item in items {
        latest
            .entry((item.repo_cwd.as_deref(), item.id.as_str()))
            .and_modify(|held| {
                if age(item) > age(held) {
                    *held = item;
                }
            })
            .or_insert(item);
    }
    latest
}

/// Replacement links. A row can only replace a row of its own repository.
struct Lineage<'a> {
    replaced: HashSet<ItemKey<'a>>,
    has_current_successor: HashSet<ItemKey<'a>>,
}

impl<'a> Lineage<'a> {
    fn new(latest: &BTreeMap<ItemKey<'a>, &'a MemoryItemDto>) -> Self {
        fn prior(item: &MemoryItemDto) -> Option<ItemKey<'_>> {
            Some((item.repo_cwd.as_deref(), item.supersedes_id.as_deref()?))
        }
        let replaced: HashSet<ItemKey<'a>> = latest
            .values()
            .copied()
            .filter(|i| i.status != MemoryStatus::Candidate)
            .filter_map(prior)
            .collect();
        let mut has_current_successor = HashSet::new();
        for (key, item) in latest {
            if item.status != MemoryStatus::Verified || replaced.contains(key) {
                continue;
            }
            let mut next = prior(item);
            while let Some(key) = next {
                if !has_current_successor.insert(key) {
                    break;
                }
                next = latest.get(&key).copied().and_then(prior);
            }
        }
        Self {
            replaced,
            has_current_successor,
        }
    }
    fn is_current(&self, item: &MemoryItemDto) -> bool {
        item.status == MemoryStatus::Verified
            && !self
                .replaced
                .contains(&(item.repo_cwd.as_deref(), item.id.as_str()))
    }
    fn has_current_successor(&self, item: &MemoryItemDto) -> bool {
        self.has_current_successor
            .contains(&(item.repo_cwd.as_deref(), item.id.as_str()))
    }
}

enum Scope<'r> {
    Own,
    Contract(&'r AuthorizedContract),
    Outside,
}

fn scope_of<'r>(item: &MemoryItemDto, request: &'r BriefRequest) -> Scope<'r> {
    match item.repo_cwd.as_deref() {
        Some(repo) if repo == request.repo_cwd => Scope::Own,
        None if item.scope == MemoryScope::Global => Scope::Own,
        // Another repository's run history is never an interface.
        Some(repo) if item.scope == MemoryScope::Project => request
            .authorized_contracts
            .iter()
            .find(|c| c.repo_cwd == repo && c.memory_id == item.id)
            .map_or(Scope::Outside, Scope::Contract),
        _ => Scope::Outside,
    }
}

const MANDATORY_LABELS: &[&str] = &[
    "acceptance",
    "acceptance_rule",
    "acceptance_criteria",
    "interface_version",
    "interface_contract",
];

fn is_mandatory(item: &MemoryItemDto) -> bool {
    matches!(item.kind, MemoryKind::Constraint | MemoryKind::Decision)
        || has_label(item, MANDATORY_LABELS)
}

const PRIVATE_LABELS: &[&str] = &["private_note", "private_notes", "private", "notepad"];
const SELF_CLAIM_LABELS: &[&str] = &[
    "self_claim",
    "self_endorsement",
    "self_review",
    "self_assessment",
    "worker_self_claim",
    "worker_claim",
];
const REVIEW_LABELS: &[&str] = &[
    "review_verdict",
    "reviewer_verdict",
    "verdict",
    "approval",
    "approved",
    "score",
    "rating",
    "manual_resolution",
];
const FIX_LABELS: &[&str] = &[
    "followup_fix",
    "follow_up_fix",
    "subsequent_fix",
    "later_fix",
];
const ANSWER_LABELS: &[&str] = &["evaluation_answer", "eval_answer", "answer_key"];

/// Structured markers: tags, evidence keys that are set, and what the evidence
/// says about its own source or material.
fn has_label(item: &MemoryItemDto, wanted: &[&str]) -> bool {
    let is_wanted = |raw: &str| {
        let label = raw.trim().to_lowercase().replace(['-', ' '], "_");
        wanted.contains(&label.as_str())
    };
    if item.tags.iter().any(|t| is_wanted(t)) {
        return true;
    }
    let Some(Value::Object(fields)) = &item.evidence else {
        return false;
    };
    fields.iter().any(|(key, value)| {
        let set = !matches!(value, Value::Null | Value::Bool(false));
        let described = matches!(key.as_str(), "source" | "material" | "materials" | "class");
        (set && is_wanted(key))
            || (described
                && match value {
                    Value::String(s) => is_wanted(s),
                    Value::Array(all) => all.iter().filter_map(Value::as_str).any(is_wanted),
                    _ => false,
                })
    })
}

fn evidence_str<'a>(item: &'a MemoryItemDto, key: &str) -> Option<&'a str> {
    item.evidence.as_ref()?.get(key)?.as_str()
}

fn owns_private_note(item: &MemoryItemDto, request: &BriefRequest) -> bool {
    request.role == BriefRole::Manager
        && request.requester_id.is_some()
        && evidence_str(item, "owner_id") == request.requester_id.as_deref()
}

/// Phrases that reveal forbidden material inside an otherwise allowed item.
/// Deliberately broad: a false hit is recorded for the host, a miss leaks.
const MIXED_PHRASES: &[&str] = &[
    "self-review passed",
    "self review passed",
    "self-assessment",
    "self-claim",
    "self-endorsement",
    "my implementation",
    "i verified",
    "i have verified",
    "worker claims",
    "worker claimed",
    "verdict:",
    "approve with nits",
    "lgtm",
    "reviewer approved",
    "approved by reviewer",
    "approved by the reviewer",
    "previous reviewer",
    "prior reviewer",
    "review score",
    "score:",
    "private note",
    "private notes",
    "follow-up fix",
    "subsequent fix",
    "answer key",
    "自评",
    "自我背书",
    "审查结论",
    "上一位审查",
    "打分",
    "私人笔记",
    "私有记事",
    "后续修复",
    "评估答案",
];

/// The D16 blind-review allowlist. `None` means the item may be read; anything
/// not positively recognised is refused.
fn blind_exclusion(item: &MemoryItemDto, request: &BriefRequest) -> Option<BlindExclusionReason> {
    use BlindExclusionReason as Reason;
    for (labels, reason) in [
        (PRIVATE_LABELS, Reason::PrivateNote),
        (SELF_CLAIM_LABELS, Reason::WorkerSelfClaim),
        (REVIEW_LABELS, Reason::PriorReviewOutcome),
        (FIX_LABELS, Reason::SubsequentFix),
        (ANSWER_LABELS, Reason::EvaluationAnswer),
    ] {
        if has_label(item, labels) {
            return Some(reason);
        }
    }
    let trusted_author = matches!(item.created_by.as_str(), "user" | "host");
    if !trusted_author {
        if let Some(run) = &item.source_run_id {
            // Without knowing which Runs are under review, any Run's own
            // statement might be the candidate's self-endorsement.
            if request.subject_run_ids.is_empty() || request.subject_run_ids.contains(run) {
                return Some(Reason::WorkerSelfClaim);
            }
        }
    }
    let text = normalize(&format!("{}\n{}", item.title, item.content));
    if MIXED_PHRASES.iter().any(|p| contains_term(&text, p)) {
        return Some(Reason::MixedMaterial);
    }
    if is_mandatory(item) {
        return None;
    }
    let sha = evidence_str(item, "sha").filter(|s| !s.is_empty());
    match item.kind {
        MemoryKind::Receipt => {
            if item.created_by != "host" || evidence_str(item, "source") != Some("host_fact") {
                Some(Reason::NotAllowlisted)
            } else if sha.is_some() && sha == request.candidate_sha.as_deref() {
                None
            } else {
                Some(Reason::NotBoundToCandidate)
            }
        }
        MemoryKind::CodebaseFact | MemoryKind::Pitfall => {
            let bound = sha.is_some()
                && (sha == request.candidate_sha.as_deref()
                    || sha == request.baseline_sha.as_deref());
            (!bound).then_some(Reason::NotBoundToCandidate)
        }
        _ => Some(Reason::NotAllowlisted),
    }
}

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whole-word match, so `settings` does not hit `presettings`. Boundaries only
/// apply to ASCII word characters; Chinese text has no word separators.
fn contains_term(text: &str, term: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (Some(first), Some(last)) = (term.chars().next(), term.chars().next_back()) else {
        return false;
    };
    text.match_indices(term).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + term.len()..].chars().next();
        !(word(first) && before.is_some_and(word)) && !(word(last) && after.is_some_and(word))
    })
}

fn relevance(item: &MemoryItemDto, request: &BriefRequest) -> u32 {
    let text = normalize(&format!(
        "{}\n{}\n{}",
        item.title,
        item.content,
        item.tags.join("\n")
    ))
    .replace('\\', "/");
    let targets = &request.targets;
    let mut score = 0;
    let mut add = |term: &str, weight: u32| {
        let hit = contains_term(&text, &normalize(term).replace('\\', "/"));
        if hit {
            score += weight;
        }
        hit
    };
    for path in &targets.paths {
        let path = path.replace('\\', "/");
        let path = path.trim_matches('/');
        if add(path, 5) {
            continue;
        }
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        // Names every crate has say nothing about relevance.
        if !matches!(file, "mod.rs" | "lib.rs" | "main.rs" | "index.ts") {
            add(file, 3);
        }
        if dir.contains('/') {
            add(dir, 2);
        }
    }
    for symbol in &targets.symbols {
        add(symbol, 4);
    }
    for module in &targets.modules {
        add(module, 3);
    }
    for keyword in &targets.keywords {
        add(keyword, 1);
    }
    // The host's evidence for the exact candidate is on topic by definition.
    if item.kind == MemoryKind::Receipt
        && request.candidate_sha.is_some()
        && evidence_str(item, "sha") == request.candidate_sha.as_deref()
    {
        score += 5;
    }
    score
}

/// What a role is given first among equally relevant items; `None` means the
/// role has to ask for it.
fn supplement_rank(role: BriefRole, kind: MemoryKind) -> Option<usize> {
    use MemoryKind as K;
    let order: &[MemoryKind] = match role {
        BriefRole::Hub => &[
            K::Progress,
            K::Preference,
            K::Pitfall,
            K::CodebaseFact,
            K::Receipt,
        ],
        BriefRole::Manager => &[
            K::Pitfall,
            K::CodebaseFact,
            K::Progress,
            K::Preference,
            K::Receipt,
        ],
        BriefRole::Worker => &[
            K::Pitfall,
            K::CodebaseFact,
            K::Preference,
            K::Progress,
            K::Receipt,
        ],
        BriefRole::Reviewer => &[K::Receipt, K::CodebaseFact, K::Pitfall],
        // Shared public facts only, no run history or progress.
        BriefRole::Council => &[K::CodebaseFact, K::Pitfall, K::Preference],
    };
    order.iter().position(|k| *k == kind)
}

fn escape(text: &str) -> String {
    text.trim()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        // Continuation lines stay visibly inside their own entry.
        .replace("\r\n", "\n")
        .replace('\n', "\n  ")
}

fn kind_label(candidate: &Candidate<'_>) -> &'static str {
    if candidate.contract {
        return "authorized interface";
    }
    match candidate.item.kind {
        MemoryKind::Decision => "decision",
        MemoryKind::Constraint => "constraint",
        MemoryKind::Progress => "progress",
        MemoryKind::CodebaseFact => "fact",
        MemoryKind::Pitfall => "pitfall",
        MemoryKind::Preference => "preference",
        MemoryKind::Receipt => "receipt",
    }
}

/// True when dropping the line could change what the rule means.
fn is_critical(line: &str) -> bool {
    const WORDS: &[&str] = &[
        "not",
        "no",
        "never",
        "none",
        "cannot",
        "without",
        "except",
        "exception",
        "unless",
        "only",
        "must",
        "until",
        "before",
        "after",
        "if",
        "when",
        "version",
        "than",
        "least",
        "most",
        "instead",
        "but",
        "however",
    ];
    const CHINESE: &[&str] = &[
        "不", "非", "禁", "勿", "未", "无", "除", "仅", "只", "必须", "版本", "例外", "但", "若",
    ];
    let line = line.to_lowercase();
    line.contains("n't")
        || line.contains("n’t")
        || line.chars().any(|c| c.is_ascii_digit())
        || WORDS.iter().any(|w| contains_term(&line, w))
        || CHINESE.iter().any(|w| line.contains(w))
}

fn render_entry(candidate: &Candidate<'_>, form: EntryForm) -> String {
    let item = candidate.item;
    let head = format!(
        "- [{}@{}] {}: {}",
        escape(&item.id),
        escape(&candidate.version),
        kind_label(candidate),
        escape(&item.title)
    );
    match form {
        EntryForm::Full => format!("{head}: {}\n", escape(&item.content)),
        EntryForm::ConstraintSummary => {
            // Whole lines only: cutting inside a sentence could drop its "not".
            let kept: Vec<_> = item.content.lines().filter(|l| is_critical(l)).collect();
            format!(
                "{head}: {} [summary; expand before acting]\n",
                escape(&kept.join("\n"))
            )
        }
        EntryForm::Reference => format!("{head} [conditions not shown; expand before acting]\n"),
    }
}

fn render(
    request: &BriefRequest,
    mandatory: Vec<Candidate<'_>>,
    supplements: Vec<Candidate<'_>>,
    gaps: Vec<BriefGap>,
    exclusions: Vec<BlindExclusion>,
) -> AssembledMemoryBrief {
    const MANDATORY_HEADER: &str = "Mandatory constraints:\n";
    const SUPPLEMENT_HEADER: &str = "Relevant to this task:\n";
    const CLOSE: &str = "</project_memory_brief>";
    let open = format!("<project_memory_brief role=\"{}\">\n", request.role.label());
    let mut notices = String::new();
    if !gaps.is_empty() || !exclusions.is_empty() {
        notices.push_str("Gaps:\n");
        for gap in &gaps {
            notices.push_str(gap.kind.notice());
        }
        if !exclusions.is_empty() {
            // Neutral on purpose: the reasons stay with the host.
            notices.push_str("- withheld: some material is outside the blind-review allowlist.\n");
        }
    }
    let mut left = request.byte_budget.saturating_sub(
        open.len()
            + MANDATORY_HEADER.len()
            + SUPPLEMENT_HEADER.len()
            + notices.len()
            + EXPAND_LINE_BYTES
            + CLOSE.len(),
    );

    // Every constraint gets a line before any gets its full text, and all of
    // them are settled before a supplement can use a byte.
    let mut forms: Vec<Option<(EntryForm, String)>> = mandatory.iter().map(|_| None).collect();
    for form in [
        EntryForm::Reference,
        EntryForm::ConstraintSummary,
        EntryForm::Full,
    ] {
        for (candidate, held) in mandatory.iter().zip(&mut forms) {
            let text = render_entry(candidate, form);
            let used = held.as_ref().map_or(0, |(_, t)| t.len());
            if text.len() <= left + used {
                left = left + used - text.len();
                *held = Some((form, text));
            }
        }
    }

    let mut brief = AssembledMemoryBrief {
        role: request.role,
        task_id: request.task_id.clone(),
        text: open,
        entries: vec![],
        expand_required: vec![],
        gaps,
        exclusions,
        exposures: vec![],
    };
    let expose = |id: &str, version: &str, status| MemoryExposureRecord {
        memory_id: id.to_owned(),
        version: version.to_owned(),
        role: request.role,
        task_id: request.task_id.clone(),
        status,
    };

    if !mandatory.is_empty() {
        brief.text.push_str(MANDATORY_HEADER);
    }
    for (candidate, held) in mandatory.iter().zip(forms) {
        let form = held.as_ref().map(|(form, _)| *form);
        if let Some((form, text)) = held {
            brief.text.push_str(&text);
            brief.entries.push(entry(candidate, form));
        }
        let status = if form == Some(EntryForm::Full) {
            ExposureStatus::Delivered
        } else {
            brief.expand_required.push(candidate.item.id.clone());
            ExposureStatus::OmittedForBudget
        };
        brief
            .exposures
            .push(expose(&candidate.item.id, &candidate.version, status));
    }

    let mut selected = 0;
    for candidate in &supplements {
        let status = if supplement_rank(request.role, candidate.item.kind).is_none()
            || selected >= request.max_supplements
        {
            ExposureStatus::RetrievedHit
        } else {
            selected += 1;
            let text = render_entry(candidate, EntryForm::Full);
            if text.len() <= left {
                left -= text.len();
                if brief.entries.iter().all(|e| e.mandatory) {
                    brief.text.push_str(SUPPLEMENT_HEADER);
                }
                brief.text.push_str(&text);
                brief.entries.push(entry(candidate, EntryForm::Full));
                ExposureStatus::Delivered
            } else {
                brief.expand_required.push(candidate.item.id.clone());
                ExposureStatus::OmittedForBudget
            }
        };
        brief
            .exposures
            .push(expose(&candidate.item.id, &candidate.version, status));
    }
    for excluded in &brief.exclusions {
        brief.exposures.push(expose(
            &excluded.memory_id,
            &excluded.version,
            ExposureStatus::ExcludedByBlindPolicy,
        ));
    }

    brief.text.push_str(&notices);
    if !brief.expand_required.is_empty() {
        brief.text.push_str(&expand_line(&brief.expand_required));
    }
    brief.text.push_str(CLOSE);
    brief
}

fn entry(candidate: &Candidate<'_>, form: EntryForm) -> BriefEntry {
    BriefEntry {
        memory_id: candidate.item.id.clone(),
        version: candidate.version.clone(),
        mandatory: candidate.mandatory,
        form,
    }
}

/// At most [`EXPAND_LINE_BYTES`]. IDs that do not fit are counted, not dropped.
fn expand_line(ids: &[String]) -> String {
    let mut line = format!("expand_required ({} items):", ids.len());
    // Room for the longest possible tail.
    let limit = EXPAND_LINE_BYTES - 40;
    let mut shown = 0;
    for id in ids {
        let id = escape(id);
        if line.len() + id.len() + 1 > limit {
            break;
        }
        line.push(' ');
        line.push_str(&id);
        shown += 1;
    }
    if shown < ids.len() {
        line.push_str(&format!(" +{} more", ids.len() - shown));
    }
    line.push('\n');
    line
}

/// Append outcomes for delivered items. The `Delivered` rows stay as they are:
/// what was sent and what is known about its use are separate facts. An item
/// without evidence becomes `Unknown`, and later evidence can still be added.
pub fn settle_adoption(
    records: &mut Vec<MemoryExposureRecord>,
    evidence: &[AdoptionEvidence],
) -> Result<()> {
    let proves = |e: &AdoptionEvidence, r: &MemoryExposureRecord| {
        e.memory_id == r.memory_id && e.version == r.version && e.task_id == r.task_id
    };
    let delivered: Vec<_> = records
        .iter()
        .filter(|r| r.status == ExposureStatus::Delivered)
        .cloned()
        .collect();
    for e in evidence {
        if e.evidence_ref.trim().is_empty() || !delivered.iter().any(|r| proves(e, r)) {
            return Err(BriefError::Refused(format!(
                "adoption of memory {} needs an evidence reference and a matching delivery",
                e.memory_id
            )));
        }
    }
    for record in delivered {
        let with = |status| MemoryExposureRecord {
            status,
            ..record.clone()
        };
        let adopted = with(ExposureStatus::VerifiedAdopted);
        let unknown = with(ExposureStatus::Unknown);
        if records.contains(&adopted) {
            continue;
        }
        if evidence.iter().any(|e| proves(e, &record)) {
            records.push(adopted);
        } else if !records.contains(&unknown) {
            records.push(unknown);
        }
    }
    Ok(())
}

/// Read the ledger for one request. Mandatory kinds are read on their own, so
/// no number of newer receipts can push them out of a page.
pub fn load_memory_snapshot(store: &Store, request: &BriefRequest) -> MemorySnapshot {
    let mut snapshot = MemorySnapshot::default();
    let own = Some(request.repo_cwd.as_str());
    let mut find = |what: &str, filter: MemoryFilter<'_>, must_be_complete: bool| match store
        .find_memory(MemoryFilter {
            limit: Some(STORE_PAGE),
            ..filter
        }) {
        Ok(items) => {
            if must_be_complete && items.len() >= STORE_PAGE {
                snapshot
                    .unavailable
                    .push(format!("{what}: more rows than one read returns"));
            }
            items
        }
        Err(error) => {
            snapshot.unavailable.push(format!("{what}: {error}"));
            vec![]
        }
    };

    let mut items = Vec::new();
    for kind in [MemoryKind::Constraint, MemoryKind::Decision] {
        for scope in [MemoryScope::Global, MemoryScope::Project, MemoryScope::Run] {
            items.extend(find(
                "mandatory memory",
                MemoryFilter {
                    repo: own,
                    scope: Some(scope),
                    kinds: &[kind],
                    ..Default::default()
                },
                true,
            ));
        }
    }
    for label in MANDATORY_LABELS {
        let found = find(
            "acceptance and interface memory",
            MemoryFilter {
                repo: own,
                query: Some(label),
                ..Default::default()
            },
            true,
        );
        items.extend(found.into_iter().filter(is_mandatory));
    }

    let targets = &request.targets;
    let mut terms = BTreeSet::new();
    for path in &targets.paths {
        terms.insert(path.as_str());
        terms.extend(path.rsplit(['/', '\\']).next());
    }
    for group in [&targets.modules, &targets.symbols, &targets.keywords] {
        terms.extend(group.iter().map(String::as_str));
    }
    // A blank query would return the newest rows instead of matches.
    for term in terms.into_iter().filter(|t| !t.trim().is_empty()) {
        items.extend(find(
            "task-relevant memory",
            MemoryFilter {
                repo: own,
                query: Some(term),
                ..Default::default()
            },
            false,
        ));
    }
    if let Some(sha) = request.candidate_sha.as_deref() {
        let receipts = find(
            "candidate evidence",
            MemoryFilter {
                repo: own,
                kinds: &[MemoryKind::Receipt],
                ..Default::default()
            },
            false,
        );
        let page_full = receipts.len() >= STORE_PAGE;
        let bound: Vec<_> = receipts
            .into_iter()
            .filter(|i| evidence_str(i, "sha") == Some(sha))
            .collect();
        if page_full && bound.is_empty() {
            snapshot
                .unavailable
                .push("candidate evidence: not among the newest receipts".to_owned());
        }
        items.extend(bound);
    }
    snapshot.items = items;
    load_contracts(store, request, &mut snapshot);
    snapshot
}

/// Keep only the authorized rows of another repository; nothing else about it,
/// including how much it holds, leaves this function.
fn load_contracts(store: &Store, request: &BriefRequest, snapshot: &mut MemorySnapshot) {
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for contract in &request.authorized_contracts {
        if contract.repo_cwd != request.repo_cwd {
            wanted
                .entry(&contract.repo_cwd)
                .or_default()
                .insert(&contract.memory_id);
        }
    }
    for (repo, mut ids) in wanted {
        let mut incomplete = false;
        for kind in [
            MemoryKind::Constraint,
            MemoryKind::Decision,
            MemoryKind::CodebaseFact,
            MemoryKind::Pitfall,
            MemoryKind::Preference,
            MemoryKind::Progress,
        ] {
            match store.find_memory(MemoryFilter {
                repo: Some(repo),
                scope: Some(MemoryScope::Project),
                kinds: &[kind],
                limit: Some(STORE_PAGE),
                ..Default::default()
            }) {
                Ok(found) => {
                    incomplete |= found.len() >= STORE_PAGE;
                    for item in found {
                        if ids.remove(item.id.as_str()) {
                            snapshot.items.push(item);
                        }
                    }
                }
                Err(_) => incomplete = true,
            }
        }
        if incomplete && !ids.is_empty() {
            snapshot
                .unavailable
                .push("authorized interface: could not be read".to_owned());
        }
    }
}

/// Read the ledger and assemble the brief.
pub fn build_role_memory_brief_from_store(
    store: &Store,
    request: &BriefRequest,
) -> Result<AssembledMemoryBrief> {
    build_role_memory_brief(request, &load_memory_snapshot(store, request))
}
