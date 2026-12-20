//! Validated static host tool grants for the Worker MCP endpoint.
//!
//! Only immutable catalog definitions are cached here. Live caller rights
//! (session, role, host instance, revocation, attempt scope, review_only, and
//! vendor staging capability) are rechecked against the store on every request.

use serde_json::{json, Value};
use std::{collections::BTreeSet, fmt, sync::OnceLock};

pub(super) const ORDINARY_TOOLS: &[&str] = &[
    "memory_brief",
    "memory_search",
    "submit_result",
    "report_blocked",
    "report_progress",
    "consult",
    "memory_propose",
];

pub(super) const STAGING_TOOLS: &[&str] = &[
    "memory_brief",
    "memory_search",
    "commit_and_stage",
    "submit_result",
    "report_blocked",
    "report_progress",
    "consult",
    "memory_propose",
];

pub(super) const REVIEW_ONLY_TOOLS: &[&str] =
    &["submit_result", "report_blocked", "report_progress"];

pub(super) const CONSULT_TOOLS: &[&str] = &["memory_brief", "memory_search"];

pub(super) const REVIEW_CONSULT_TOOLS: &[&str] = &[];

const SUBMIT_DESC_COMMIT: &str = "Submit a pushed commit for host verification";
const SUBMIT_DESC_REVIEW: &str = "Submit a review report without a commit for host verification";
const SUBMIT_REQUIRED_COMMIT: &[&str] = &["run_id", "branch", "sha"];
const SUBMIT_REQUIRED_REVIEW: &[&str] = &["run_id", "branch", "report"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum WorkerToolRole {
    Ordinary,
    StagingCapable,
    ReviewOnly,
    Consult,
    ReviewConsult,
}

impl WorkerToolRole {
    pub(super) fn from_flags(
        read_only: bool,
        can_stage: bool,
        review_only: bool,
    ) -> Result<Self, GrantError> {
        match (read_only, can_stage, review_only) {
            (false, false, false) => Ok(Self::Ordinary),
            (false, true, false) => Ok(Self::StagingCapable),
            (false, false, true) => Ok(Self::ReviewOnly),
            (true, false, false) => Ok(Self::Consult),
            (true, false, true) => Ok(Self::ReviewConsult),
            (true, true, _) => Err(GrantError::InconsistentRole("consult turn cannot stage")),
            (false, true, true) => Err(GrantError::InconsistentRole(
                "review-only turn cannot stage",
            )),
        }
    }

    pub(super) const fn expected_tools(self) -> &'static [&'static str] {
        match self {
            Self::Ordinary => ORDINARY_TOOLS,
            Self::StagingCapable => STAGING_TOOLS,
            Self::ReviewOnly => REVIEW_ONLY_TOOLS,
            Self::Consult => CONSULT_TOOLS,
            Self::ReviewConsult => REVIEW_CONSULT_TOOLS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum GrantError {
    InconsistentRole(&'static str),
    EmptyToolName,
    MalformedToolName(String),
    DuplicateToolName(String),
    UnexpectedTool(String),
    MissingTool(String),
    InvalidCatalogEntry(String),
}

impl fmt::Display for GrantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InconsistentRole(reason) => write!(f, "inconsistent worker role: {reason}"),
            Self::EmptyToolName => f.write_str("worker tool name must not be empty"),
            Self::MalformedToolName(name) => write!(f, "malformed worker tool name: {name:?}"),
            Self::DuplicateToolName(name) => write!(f, "duplicate worker tool name: {name}"),
            Self::UnexpectedTool(name) => write!(f, "unexpected worker tool: {name}"),
            Self::MissingTool(name) => write!(f, "missing worker tool: {name}"),
            Self::InvalidCatalogEntry(reason) => write!(f, "invalid worker tool entry: {reason}"),
        }
    }
}

impl std::error::Error for GrantError {}

#[derive(Debug)]
pub(super) struct WorkerGrant {
    role: WorkerToolRole,
    tools: Vec<Value>,
    allowed_names: BTreeSet<String>,
}

impl WorkerGrant {
    pub(super) const fn role(&self) -> WorkerToolRole {
        self.role
    }

    pub(super) fn allows_tool(&self, name: &str) -> bool {
        self.allowed_names.contains(name)
    }

    pub(super) fn tools(&self) -> &[Value] {
        &self.tools
    }

    pub(super) fn tools_cloned(&self) -> Vec<Value> {
        self.tools.clone()
    }
}

fn check_tool_name(name: &str) -> Result<(), GrantError> {
    if name.is_empty() {
        return Err(GrantError::EmptyToolName);
    }
    let bytes = name.as_bytes();
    let valid = bytes[0].is_ascii_lowercase()
        && *bytes.last().unwrap() != b'_'
        && !name.contains("__")
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_');
    if !valid {
        return Err(GrantError::MalformedToolName(name.to_owned()));
    }
    Ok(())
}

fn validate_schema(name: &str, schema: &Value) -> Result<Vec<String>, GrantError> {
    let obj = schema.as_object().ok_or_else(|| {
        GrantError::InvalidCatalogEntry(format!("{name}: inputSchema must be object"))
    })?;
    if let Some(extra) = obj.keys().find(|k| {
        !matches!(
            k.as_str(),
            "type" | "properties" | "required" | "additionalProperties"
        )
    }) {
        return Err(GrantError::InvalidCatalogEntry(format!(
            "{name}: unexpected inputSchema key {extra:?}"
        )));
    }
    if obj.get("type").and_then(Value::as_str) != Some("object") {
        return Err(GrantError::InvalidCatalogEntry(format!(
            "{name}: inputSchema.type must be 'object'"
        )));
    }
    if obj.get("additionalProperties").and_then(Value::as_bool) != Some(false) {
        return Err(GrantError::InvalidCatalogEntry(format!(
            "{name}: inputSchema.additionalProperties must be false"
        )));
    }
    let props = obj
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            GrantError::InvalidCatalogEntry(format!(
                "{name}: inputSchema.properties must be object"
            ))
        })?;
    for (prop_name, prop_val) in props {
        if prop_name.is_empty() {
            return Err(GrantError::InvalidCatalogEntry(format!(
                "{name}: property name must not be empty"
            )));
        }
        if prop_val
            .as_object()
            .and_then(|p| p.get("type"))
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(GrantError::InvalidCatalogEntry(format!(
                "{name}: property {prop_name:?} must declare a string type"
            )));
        }
    }
    let req_arr = obj
        .get("required")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            GrantError::InvalidCatalogEntry(format!("{name}: inputSchema.required must be array"))
        })?;
    let mut required = Vec::with_capacity(req_arr.len());
    let mut seen_req = BTreeSet::new();
    for item in req_arr {
        let key = item.as_str().ok_or_else(|| {
            GrantError::InvalidCatalogEntry(format!("{name}: required entries must be strings"))
        })?;
        if !props.contains_key(key) {
            return Err(GrantError::InvalidCatalogEntry(format!(
                "{name}: required property {key:?} missing from properties"
            )));
        }
        if !seen_req.insert(key) {
            return Err(GrantError::InvalidCatalogEntry(format!(
                "{name}: duplicate required property {key:?}"
            )));
        }
        required.push(key.to_owned());
    }
    Ok(required)
}

pub(super) fn validate_worker_catalog(
    role: WorkerToolRole,
    declared: &[Value],
) -> Result<WorkerGrant, GrantError> {
    let expected = role.expected_tools();
    let mut expected_set = BTreeSet::new();
    for &name in expected {
        check_tool_name(name)?;
        if !expected_set.insert(name) {
            return Err(GrantError::DuplicateToolName(name.to_owned()));
        }
    }

    let mut allowed_names = BTreeSet::new();
    for entry in declared {
        let obj = entry
            .as_object()
            .ok_or_else(|| GrantError::InvalidCatalogEntry("tool entry must be object".into()))?;
        if let Some(extra) = obj
            .keys()
            .find(|k| !matches!(k.as_str(), "name" | "description" | "inputSchema"))
        {
            return Err(GrantError::InvalidCatalogEntry(format!(
                "unexpected tool entry key {extra:?}"
            )));
        }
        let name = match obj.get("name") {
            None => return Err(GrantError::EmptyToolName),
            Some(Value::String(s)) => s.as_str(),
            Some(_) => {
                return Err(GrantError::InvalidCatalogEntry(
                    "tool name must be a string".into(),
                ))
            }
        };
        check_tool_name(name)?;
        if !allowed_names.insert(name.to_owned()) {
            return Err(GrantError::DuplicateToolName(name.to_owned()));
        }
        if !expected_set.contains(name) {
            return Err(GrantError::UnexpectedTool(name.to_owned()));
        }
        let description = obj
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                GrantError::InvalidCatalogEntry(format!("{name}: description must be non-empty"))
            })?;
        let schema = obj.get("inputSchema").ok_or_else(|| {
            GrantError::InvalidCatalogEntry(format!("{name}: missing inputSchema"))
        })?;
        let required = validate_schema(name, schema)?;

        if name == "submit_result" {
            let (want_desc, want_req) = match role {
                WorkerToolRole::ReviewOnly => (SUBMIT_DESC_REVIEW, SUBMIT_REQUIRED_REVIEW),
                WorkerToolRole::Ordinary | WorkerToolRole::StagingCapable => {
                    (SUBMIT_DESC_COMMIT, SUBMIT_REQUIRED_COMMIT)
                }
                WorkerToolRole::Consult | WorkerToolRole::ReviewConsult => {
                    return Err(GrantError::UnexpectedTool(name.to_owned()));
                }
            };
            if description != want_desc {
                return Err(GrantError::InvalidCatalogEntry(format!(
                    "{name}: description does not match role contract"
                )));
            }
            if required.iter().map(String::as_str).collect::<Vec<_>>() != want_req {
                return Err(GrantError::InvalidCatalogEntry(format!(
                    "{name}: required fields do not match role contract"
                )));
            }
        }
    }

    for &name in expected {
        if !allowed_names.contains(name) {
            return Err(GrantError::MissingTool(name.to_owned()));
        }
    }

    Ok(WorkerGrant {
        role,
        tools: declared.to_vec(),
        allowed_names,
    })
}

fn raw_definitions(role: WorkerToolRole) -> Vec<Value> {
    let (read_only, can_stage, review_only) = match role {
        WorkerToolRole::Ordinary => (false, false, false),
        WorkerToolRole::StagingCapable => (false, true, false),
        WorkerToolRole::ReviewOnly => (false, false, true),
        WorkerToolRole::Consult => (true, false, false),
        WorkerToolRole::ReviewConsult => (true, false, true),
    };
    let str_type = json!({"type":"string"});
    let mut result = vec![];
    let mut tool = |name, description, p: Value, required: Value| {
        result.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":p,"required":required,"additionalProperties":false}}));
    };
    // Both tools/list and tools/call use this grant. Project memory is not
    // scoped to the candidate and may include previous reviews.
    if !review_only {
        tool(
            "memory_brief",
            "Read verified project memory",
            json!({}),
            json!([]),
        );
        tool(
            "memory_search",
            "Search verified project memory",
            json!({"query":str_type}),
            json!(["query"]),
        );
    }
    if !read_only {
        if can_stage && !review_only {
            tool(
                "commit_and_stage",
                "Commit changes within this Attempt's Ticket scope and publish to its staging branch. Returns the SHA for submit_result.",
                json!({"message":str_type,"paths":{"type":"array","items":str_type}}),
                json!(["message"]),
            );
        }
        let (submit_desc, submit_required) = if review_only {
            (SUBMIT_DESC_REVIEW, json!(SUBMIT_REQUIRED_REVIEW))
        } else {
            (SUBMIT_DESC_COMMIT, json!(SUBMIT_REQUIRED_COMMIT))
        };
        tool(
            "submit_result",
            submit_desc,
            json!({"run_id":str_type,"branch":str_type,"sha":str_type,"report":str_type,
                "tests":str_type,"tests_status":str_type,"not_done":str_type,
                "complete":{"type":"boolean","description":"false if the requested work is not finished; omit or true when it is"}}),
            submit_required,
        );
        tool(
            "report_blocked",
            "Call this instead of submit_result when you cannot finish because the request conflicts with the code, a test or a rule, or you need a decision. Explain the conflict and what you need.",
            json!({"reason":str_type}),
            json!(["reason"]),
        );
        tool(
            "report_progress",
            "Report progress without marking a Run complete",
            json!({"text":str_type}),
            json!(["text"]),
        );
        if review_only {
            return result;
        }
        tool(
            "consult",
            "Ask a depth-one read-only advisor",
            json!({"question":str_type}),
            json!(["question"]),
        );
        tool(
            "memory_propose",
            "Propose candidate memory for later review",
            json!({"kind":{"type":"string","enum":["decision","constraint","progress","codebase_fact","pitfall","preference","receipt"]},"title":str_type,"content":str_type,"tags":{"type":"array","items":str_type}}),
            json!(["kind", "title", "content"]),
        );
    }
    result
}

fn cached_slot(role: WorkerToolRole) -> &'static OnceLock<Result<WorkerGrant, GrantError>> {
    static ORDINARY: OnceLock<Result<WorkerGrant, GrantError>> = OnceLock::new();
    static STAGING: OnceLock<Result<WorkerGrant, GrantError>> = OnceLock::new();
    static REVIEW_ONLY: OnceLock<Result<WorkerGrant, GrantError>> = OnceLock::new();
    static CONSULT: OnceLock<Result<WorkerGrant, GrantError>> = OnceLock::new();
    static REVIEW_CONSULT: OnceLock<Result<WorkerGrant, GrantError>> = OnceLock::new();
    match role {
        WorkerToolRole::Ordinary => &ORDINARY,
        WorkerToolRole::StagingCapable => &STAGING,
        WorkerToolRole::ReviewOnly => &REVIEW_ONLY,
        WorkerToolRole::Consult => &CONSULT,
        WorkerToolRole::ReviewConsult => &REVIEW_CONSULT,
    }
}

pub(super) fn checked_worker_grant(
    read_only: bool,
    can_stage: bool,
    review_only: bool,
) -> Result<&'static WorkerGrant, GrantError> {
    let role = WorkerToolRole::from_flags(read_only, can_stage, review_only)?;
    cached_slot(role)
        .get_or_init(|| validate_worker_catalog(role, &raw_definitions(role)))
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(grant: &WorkerGrant) -> Vec<&str> {
        grant
            .tools()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn validates_and_caches_all_supported_roles_and_rejects_inconsistent_flags() {
        for (read_only, can_stage, review_only, expected_role, expected_names) in [
            (
                false,
                false,
                false,
                WorkerToolRole::Ordinary,
                ORDINARY_TOOLS,
            ),
            (
                false,
                true,
                false,
                WorkerToolRole::StagingCapable,
                STAGING_TOOLS,
            ),
            (
                false,
                false,
                true,
                WorkerToolRole::ReviewOnly,
                REVIEW_ONLY_TOOLS,
            ),
            (true, false, false, WorkerToolRole::Consult, CONSULT_TOOLS),
            (
                true,
                false,
                true,
                WorkerToolRole::ReviewConsult,
                REVIEW_CONSULT_TOOLS,
            ),
        ] {
            let first = checked_worker_grant(read_only, can_stage, review_only).unwrap();
            let second = checked_worker_grant(read_only, can_stage, review_only).unwrap();
            assert!(std::ptr::eq(first, second), "static grant must be cached");
            assert_eq!(first.role(), expected_role);
            assert_eq!(names(first), expected_names);
            for name in expected_names {
                assert!(first.allows_tool(name));
            }
        }
        assert!(matches!(
            checked_worker_grant(true, true, false),
            Err(GrantError::InconsistentRole(_))
        ));
        assert!(matches!(
            checked_worker_grant(true, true, true),
            Err(GrantError::InconsistentRole(_))
        ));
        assert!(matches!(
            checked_worker_grant(false, true, true),
            Err(GrantError::InconsistentRole(_))
        ));
    }

    #[test]
    fn rejects_catalog_drift_missing_extra_duplicate_malformed_and_schema_errors() {
        let base_review = raw_definitions(WorkerToolRole::ReviewOnly);

        // Missing tool
        let mut missing = base_review.clone();
        missing.pop();
        assert_eq!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &missing).unwrap_err(),
            GrantError::MissingTool("report_progress".into())
        );

        // Extra tool (including reviewer-blindness leak)
        let mut extra = base_review.clone();
        extra.push(raw_definitions(WorkerToolRole::Consult)[0].clone());
        assert_eq!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &extra).unwrap_err(),
            GrantError::UnexpectedTool("memory_brief".into())
        );

        // Duplicate tool
        let mut dup = base_review.clone();
        dup.push(base_review[0].clone());
        assert_eq!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &dup).unwrap_err(),
            GrantError::DuplicateToolName("submit_result".into())
        );

        // Empty and malformed names
        for bad in [
            "",
            " submit_result",
            "Submit_Result",
            "host__submit",
            "a-b",
            "a_",
        ] {
            let mut malformed = base_review.clone();
            malformed[0]["name"] = json!(bad);
            let err = validate_worker_catalog(WorkerToolRole::ReviewOnly, &malformed).unwrap_err();
            if bad.is_empty() {
                assert_eq!(err, GrantError::EmptyToolName);
            } else {
                assert_eq!(err, GrantError::MalformedToolName(bad.into()));
            }
        }

        // Foreign / extra top-level metadata key
        let mut with_service = base_review.clone();
        with_service[0]["service"] = json!("runpod");
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &with_service),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Non-string tool name
        let mut non_string_name = base_review.clone();
        non_string_name[0]["name"] = json!(42);
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &non_string_name),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Loose schema (additionalProperties != false) and extra schema key
        let mut loose = base_review.clone();
        loose[0]["inputSchema"]["additionalProperties"] = json!(true);
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &loose),
            Err(GrantError::InvalidCatalogEntry(_))
        ));
        let mut extra_schema_key = base_review.clone();
        extra_schema_key[0]["inputSchema"]["patternProperties"] = json!({});
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &extra_schema_key),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Required field absent from properties
        let mut dangling_req = base_review.clone();
        dangling_req[0]["inputSchema"]["required"] = json!(["run_id", "branch", "nonexistent"]);
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &dangling_req),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Review-only submit_result requiring sha instead of report
        let mut wrong_req = base_review.clone();
        wrong_req[0]["inputSchema"]["required"] = json!(["run_id", "branch", "sha"]);
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &wrong_req),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Review-only submit_result with commit description
        let mut wrong_desc = base_review;
        wrong_desc[0]["description"] = json!(SUBMIT_DESC_COMMIT);
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::ReviewOnly, &wrong_desc),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Ordinary submit_result requiring report instead of sha
        let mut ordinary_wrong = raw_definitions(WorkerToolRole::Ordinary);
        let submit = ordinary_wrong
            .iter_mut()
            .find(|t| t["name"] == "submit_result")
            .unwrap();
        submit["inputSchema"]["required"] = json!(["run_id", "branch", "report"]);
        assert!(matches!(
            validate_worker_catalog(WorkerToolRole::Ordinary, &ordinary_wrong),
            Err(GrantError::InvalidCatalogEntry(_))
        ));

        // Staging tool injected into non-staging roles fails closed
        let stage_tool = raw_definitions(WorkerToolRole::StagingCapable)
            .into_iter()
            .find(|t| t["name"] == "commit_and_stage")
            .unwrap();
        for role in [
            WorkerToolRole::Ordinary,
            WorkerToolRole::Consult,
            WorkerToolRole::ReviewConsult,
        ] {
            let mut leaked = raw_definitions(role);
            leaked.push(stage_tool.clone());
            assert_eq!(
                validate_worker_catalog(role, &leaked).unwrap_err(),
                GrantError::UnexpectedTool("commit_and_stage".into())
            );
        }
    }
}
