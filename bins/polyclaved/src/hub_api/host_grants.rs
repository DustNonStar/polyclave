//! Checked Hub and Manager role and static host tool-catalog validation.
//!
//! Only the Polyclave host service (`HOST_SERVICE_NAME`) is covered here.
//! Immutable static declarations may be cached; caller authorization, session
//! state, repositories, and revocations are never cached.

use super::tools::raw_tool_declarations;
use polyclave_hub::{
    cli_provider::{CENTRAL_TOOLS, HUB_TOOLS},
    Error, Result as HubResult,
};
use serde_json::{json, Value};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::Arc;
use std::{collections::BTreeSet, fmt, sync::OnceLock};

pub(super) const HOST_SERVICE_NAME: &str = "polyclave-hub";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum HostRole {
    Hub,
    Manager,
}

impl HostRole {
    /// Accepts only exact `"hub"` or `"manager"`. Never trims or folds case.
    pub(super) fn parse_exact(raw: &str) -> Option<Self> {
        match raw {
            "hub" => Some(Self::Hub),
            "manager" => Some(Self::Manager),
            _ => None,
        }
    }

    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Hub => "hub",
            Self::Manager => "manager",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HostGrantError {
    EmptyToolName,
    MalformedToolName(String),
    DuplicateToolName(String),
    ForeignService { tool: String, service: String },
    UnexpectedTool(String),
    MissingTool(String),
    InvalidCatalogEntry(String),
}

impl fmt::Display for HostGrantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyToolName => f.write_str("host tool name must not be empty"),
            Self::MalformedToolName(name) => {
                write!(f, "host tool name is malformed: {name:?}")
            }
            Self::DuplicateToolName(name) => {
                write!(f, "duplicate host tool name: {name}")
            }
            Self::ForeignService { tool, service } => {
                write!(f, "tool {tool} declares foreign service {service:?}")
            }
            Self::UnexpectedTool(name) => {
                write!(f, "unexpected host tool not in role grant: {name}")
            }
            Self::MissingTool(name) => {
                write!(f, "missing required host tool for role grant: {name}")
            }
            Self::InvalidCatalogEntry(reason) => {
                write!(f, "invalid host tool catalog entry: {reason}")
            }
        }
    }
}

impl std::error::Error for HostGrantError {}

#[derive(Debug)]
pub(super) struct HostGrant {
    role: HostRole,
    tools: Vec<Value>,
    api_tools: Vec<Value>,
    allowed_names: BTreeSet<String>,
}

impl HostGrant {
    pub(super) const fn role(&self) -> HostRole {
        self.role
    }

    pub(super) fn allows_tool(&self, name: &str) -> bool {
        self.allowed_names.contains(name)
    }

    #[cfg(test)]
    pub(super) fn allows_service_tool(&self, service: &str, name: &str) -> bool {
        service == HOST_SERVICE_NAME && self.allows_tool(name)
    }

    pub(super) fn tools_cloned(&self) -> Vec<Value> {
        self.tools.clone()
    }

    pub(super) fn api_tools_cloned(&self) -> Vec<Value> {
        self.api_tools.clone()
    }

    #[cfg(test)]
    pub(super) fn tools(&self) -> &[Value] {
        &self.tools
    }

    #[cfg(test)]
    pub(super) fn api_tools(&self) -> &[Value] {
        &self.api_tools
    }
}

#[derive(Clone, Debug)]
pub(super) enum ResolvedHostGrant {
    Static(&'static HostGrant),
    #[cfg(test)]
    Dynamic(Arc<HostGrant>),
}

impl std::ops::Deref for ResolvedHostGrant {
    type Target = HostGrant;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Static(grant) => grant,
            #[cfg(test)]
            Self::Dynamic(grant) => grant.as_ref(),
        }
    }
}

pub(super) fn is_valid_host_tool_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes[0].is_ascii_lowercase()
        && *bytes.last().unwrap() != b'_'
        && !name.contains("__")
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

fn check_tool_name(name: &str) -> Result<(), HostGrantError> {
    if name.is_empty() {
        return Err(HostGrantError::EmptyToolName);
    }
    if !is_valid_host_tool_name(name) {
        return Err(HostGrantError::MalformedToolName(name.to_owned()));
    }
    Ok(())
}

pub(super) fn validate_host_catalog(
    role: HostRole,
    expected_hub: &[&str],
    expected_central: &[&str],
    declared: &[Value],
) -> Result<HostGrant, HostGrantError> {
    let mut hub_set = BTreeSet::new();
    for &name in expected_hub {
        check_tool_name(name)?;
        if !hub_set.insert(name) {
            return Err(HostGrantError::DuplicateToolName(name.to_owned()));
        }
    }
    let mut central_set = BTreeSet::new();
    for &name in expected_central {
        check_tool_name(name)?;
        if !central_set.insert(name) || hub_set.contains(name) {
            return Err(HostGrantError::DuplicateToolName(name.to_owned()));
        }
    }
    let mut expected = hub_set;
    if matches!(role, HostRole::Hub) {
        expected.extend(central_set);
    }

    let mut seen = BTreeSet::new();
    for entry in declared {
        let Some(obj) = entry.as_object() else {
            return Err(HostGrantError::InvalidCatalogEntry(
                "entry must be a JSON object".into(),
            ));
        };
        let Some(name_value) = obj.get("name") else {
            return Err(HostGrantError::InvalidCatalogEntry(
                "entry missing name field".into(),
            ));
        };
        let Some(name) = name_value.as_str() else {
            return Err(HostGrantError::InvalidCatalogEntry(
                "entry name must be a string".into(),
            ));
        };
        check_tool_name(name)?;
        if let Some(service_value) = obj.get("service") {
            let Some(service) = service_value.as_str() else {
                return Err(HostGrantError::InvalidCatalogEntry(format!(
                    "tool {name} service field must be a string"
                )));
            };
            if service != HOST_SERVICE_NAME {
                return Err(HostGrantError::ForeignService {
                    tool: name.to_owned(),
                    service: service.to_owned(),
                });
            }
        }
        if !obj
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|desc| !desc.trim().is_empty())
        {
            return Err(HostGrantError::InvalidCatalogEntry(format!(
                "tool {name} must have a non-empty string description"
            )));
        }
        let Some(schema) = obj.get("inputSchema").and_then(Value::as_object) else {
            return Err(HostGrantError::InvalidCatalogEntry(format!(
                "tool {name} must have an object inputSchema"
            )));
        };
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err(HostGrantError::InvalidCatalogEntry(format!(
                "tool {name} inputSchema must have type \"object\""
            )));
        }
        if !seen.insert(name.to_owned()) {
            return Err(HostGrantError::DuplicateToolName(name.to_owned()));
        }
        if !expected.contains(name) {
            return Err(HostGrantError::UnexpectedTool(name.to_owned()));
        }
    }

    for &name in &expected {
        if !seen.contains(name) {
            return Err(HostGrantError::MissingTool(name.to_owned()));
        }
    }

    let api_tools = declared
        .iter()
        .map(|v| {
            json!({"type":"function","function":{
                "name":v["name"],"description":v["description"],"parameters":v["inputSchema"]}})
        })
        .collect();

    Ok(HostGrant {
        role,
        tools: declared.to_vec(),
        api_tools,
        allowed_names: seen,
    })
}

static HUB_GRANT: OnceLock<Result<HostGrant, HostGrantError>> = OnceLock::new();
static MANAGER_GRANT: OnceLock<Result<HostGrant, HostGrantError>> = OnceLock::new();

#[cfg(test)]
static STATIC_DECLARATION_BUILDS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(super) fn static_declaration_build_count() -> usize {
    STATIC_DECLARATION_BUILDS.load(Ordering::Acquire)
}

fn build_static_grant(role: HostRole) -> Result<HostGrant, HostGrantError> {
    #[cfg(test)]
    STATIC_DECLARATION_BUILDS.fetch_add(1, Ordering::AcqRel);
    let declared = raw_tool_declarations(role);
    validate_host_catalog(role, HUB_TOOLS, CENTRAL_TOOLS, &declared)
}

fn static_grant(role: HostRole) -> Result<&'static HostGrant, &'static HostGrantError> {
    let cell = match role {
        HostRole::Hub => &HUB_GRANT,
        HostRole::Manager => &MANAGER_GRANT,
    };
    cell.get_or_init(|| build_static_grant(role)).as_ref()
}

/// Validates the caller's exact role (`"hub"` or `"manager"`) and returns the
/// cached validated static host grant. Never caches caller authorization.
pub(super) fn checked_host_grant(raw_role: &str) -> HubResult<&'static HostGrant> {
    let role = HostRole::parse_exact(raw_role).ok_or(Error::Policy)?;
    static_grant(role).map_err(|_| Error::Policy)
}

#[cfg(test)]
pub(super) fn checked_host_grant_with_catalog(
    raw_role: &str,
    declared: &[Value],
) -> HubResult<ResolvedHostGrant> {
    let role = HostRole::parse_exact(raw_role).ok_or(Error::Policy)?;
    let grant = validate_host_catalog(role, HUB_TOOLS, CENTRAL_TOOLS, declared)
        .map_err(|_| Error::Policy)?;
    Ok(ResolvedHostGrant::Dynamic(Arc::new(grant)))
}

/// Infallible compatibility wrapper for `tools::tool_list(bool)`.
/// Exposes zero tools if static catalog validation ever fails.
#[cfg(test)]
pub(super) fn checked_tool_list(hub: bool) -> Vec<Value> {
    let role = if hub {
        HostRole::Hub
    } else {
        HostRole::Manager
    };
    static_grant(role)
        .map(HostGrant::tools_cloned)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub_api::{
        broadcast, http, params, post, ChatMessage, Hub, HubModelProvider, HubReply, HubRequest,
        HubTurn, Mutex, ProviderEvent, ProviderFuture, Role, Router, StatusCode, Stop, ToolScope,
    };
    use serde_json::json;

    #[test]
    fn host_role_accepts_only_exact_hub_and_manager() {
        assert_eq!(HostRole::parse_exact("hub"), Some(HostRole::Hub));
        assert_eq!(HostRole::parse_exact("manager"), Some(HostRole::Manager));
        assert_eq!(HostRole::Hub.as_str(), "hub");
        assert_eq!(HostRole::Manager.as_str(), "manager");

        for bad in [
            "",
            " ",
            "hub ",
            " hub",
            "manager ",
            " manager",
            "hub\n",
            "manager\n",
            "HUB",
            "Hub",
            "MANAGER",
            "Manager",
            "worker",
            "reviewer",
            "admin",
            "lead",
            "central",
            "other",
            "hub\0",
        ] {
            assert_eq!(
                HostRole::parse_exact(bad),
                None,
                "role {bad:?} must be rejected"
            );
            assert!(
                matches!(checked_host_grant(bad), Err(Error::Policy)),
                "checked_host_grant({bad:?}) must return Error::Policy"
            );
        }
    }

    #[test]
    fn static_host_catalog_matches_exact_hub_and_manager_parity() {
        let hub_grant = checked_host_grant("hub").expect("valid hub grant");
        let hub_grant_again = checked_host_grant("hub").expect("valid cached hub grant");
        assert!(std::ptr::eq(hub_grant, hub_grant_again));

        let mgr_grant = checked_host_grant("manager").expect("valid manager grant");
        let mgr_grant_again = checked_host_grant("manager").expect("valid cached manager grant");
        assert!(std::ptr::eq(mgr_grant, mgr_grant_again));

        assert_eq!(hub_grant.role(), HostRole::Hub);
        assert_eq!(mgr_grant.role(), HostRole::Manager);

        let expected_hub: BTreeSet<&str> = HUB_TOOLS
            .iter()
            .chain(CENTRAL_TOOLS.iter())
            .copied()
            .collect();
        let expected_mgr: BTreeSet<&str> = HUB_TOOLS.iter().copied().collect();
        assert_eq!(expected_hub.len(), HUB_TOOLS.len() + CENTRAL_TOOLS.len());
        assert_eq!(expected_mgr.len(), HUB_TOOLS.len());

        let actual_hub: BTreeSet<&str> = hub_grant
            .tools()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        let actual_mgr: BTreeSet<&str> = mgr_grant
            .tools()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(actual_hub, expected_hub);
        assert_eq!(actual_mgr, expected_mgr);

        // Exact schema preservation compared to raw declarations.
        assert_eq!(
            hub_grant.tools(),
            raw_tool_declarations(HostRole::Hub).as_slice()
        );
        assert_eq!(
            mgr_grant.tools(),
            raw_tool_declarations(HostRole::Manager).as_slice()
        );
        assert_eq!(checked_tool_list(true), hub_grant.tools());
        assert_eq!(checked_tool_list(false), mgr_grant.tools());

        for name in CENTRAL_TOOLS {
            assert!(hub_grant.allows_tool(name), "hub missing central {name}");
            assert!(
                !mgr_grant.allows_tool(name),
                "manager must not be granted central {name}"
            );
        }
    }

    #[test]
    fn prepare_job_branch_is_granted_to_the_hub_only() {
        const TOOL: &str = "prepare_job_branch";
        let hub = checked_host_grant("hub").unwrap();
        assert!(hub.allows_tool(TOOL));
        let schema = &hub.tools().iter().find(|t| t["name"] == TOOL).unwrap()["inputSchema"];
        assert_eq!(
            schema["required"],
            json!(["ticket_id", "run_id", "job_branch"])
        );
        assert_eq!(schema["additionalProperties"], false);
        // The caller names a Run; it can never name a commit.
        let fields: Vec<_> = schema["properties"].as_object().unwrap().keys().collect();
        assert_eq!(fields, ["job_branch", "repo_cwd", "run_id", "ticket_id"]);

        let manager = checked_host_grant("manager").unwrap();
        assert!(!manager.allows_tool(TOOL));
        assert!(manager.tools().iter().all(|t| t["name"] != TOOL));
        for role in ["worker", "reviewer"] {
            assert!(matches!(checked_host_grant(role), Err(Error::Policy)));
        }
        for (review, scoped, other) in [
            (false, true, false),
            (false, false, true),
            (true, false, false),
        ] {
            let tools = polyclave_adapters::mcp::worker_tool_definitions(review, scoped, other);
            assert!(!serde_json::to_string(&tools).unwrap().contains(TOOL));
        }
    }

    #[test]
    fn rejects_corrupt_host_catalogs_before_exposing_tools() {
        let base_hub = raw_tool_declarations(HostRole::Hub);
        let base_mgr = raw_tool_declarations(HostRole::Manager);

        // Duplicate entry in declared list.
        let mut dup = base_mgr.clone();
        dup.push(base_mgr[0].clone());
        assert_eq!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &dup).unwrap_err(),
            HostGrantError::DuplicateToolName(base_mgr[0]["name"].as_str().unwrap().to_owned())
        );

        // Missing entry in Hub and Manager declared lists.
        let mut missing_hub = base_hub.clone();
        let removed_hub = missing_hub.pop().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            validate_host_catalog(HostRole::Hub, HUB_TOOLS, CENTRAL_TOOLS, &missing_hub)
                .unwrap_err(),
            HostGrantError::MissingTool(removed_hub)
        );
        let mut missing_mgr = base_mgr.clone();
        let removed_mgr = missing_mgr.pop().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &missing_mgr)
                .unwrap_err(),
            HostGrantError::MissingTool(removed_mgr)
        );

        // Extra entry (unknown for Hub; central tool leaked into Manager).
        let mut extra_hub = base_hub.clone();
        extra_hub.push(json!({
            "name": "shell_exec",
            "description": "extra tool",
            "inputSchema": {"type": "object", "properties": {}}
        }));
        assert_eq!(
            validate_host_catalog(HostRole::Hub, HUB_TOOLS, CENTRAL_TOOLS, &extra_hub).unwrap_err(),
            HostGrantError::UnexpectedTool("shell_exec".into())
        );
        assert_eq!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &base_hub)
                .unwrap_err(),
            HostGrantError::UnexpectedTool(CENTRAL_TOOLS[0].into())
        );

        // Empty name.
        let mut empty = base_mgr.clone();
        empty[0]["name"] = json!("");
        assert_eq!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &empty).unwrap_err(),
            HostGrantError::EmptyToolName
        );

        // Malformed names.
        for bad in [
            "read repo_file",
            "Read_Repo_File",
            "mcp__other__read_repo_file",
            "mcp__host__read_repo_file",
            "other::read_repo_file",
            "other.read_repo_file",
            "other/read_repo_file",
            "1bad",
            "_bad",
            "bad_",
            "bad\n",
            "bad-tool",
        ] {
            let mut malformed = base_mgr.clone();
            malformed[0]["name"] = json!(bad);
            assert_eq!(
                validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &malformed)
                    .unwrap_err(),
                HostGrantError::MalformedToolName(bad.into()),
                "bad name {bad:?}"
            );
        }

        // Duplicate/overlap/empty/malformed in expected grant tables.
        assert_eq!(
            validate_host_catalog(HostRole::Manager, &["get_run", "get_run"], &[], &[])
                .unwrap_err(),
            HostGrantError::DuplicateToolName("get_run".into())
        );
        assert_eq!(
            validate_host_catalog(HostRole::Hub, &["get_run"], &["get_run"], &[]).unwrap_err(),
            HostGrantError::DuplicateToolName("get_run".into())
        );
        assert_eq!(
            validate_host_catalog(HostRole::Manager, &["get_run"], &["get_run"], &[]).unwrap_err(),
            HostGrantError::DuplicateToolName("get_run".into())
        );
        assert_eq!(
            validate_host_catalog(
                HostRole::Hub,
                &["get_run"],
                &["dispatch_task", "dispatch_task"],
                &[]
            )
            .unwrap_err(),
            HostGrantError::DuplicateToolName("dispatch_task".into())
        );
        assert_eq!(
            validate_host_catalog(HostRole::Manager, &[""], &[], &[]).unwrap_err(),
            HostGrantError::EmptyToolName
        );
        assert_eq!(
            validate_host_catalog(HostRole::Manager, &["mcp__other__get_run"], &[], &[])
                .unwrap_err(),
            HostGrantError::MalformedToolName("mcp__other__get_run".into())
        );

        // Corrupt catalog entry shapes.
        let mut non_object = base_mgr.clone();
        non_object[0] = json!("not-an-object");
        assert!(matches!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &non_object),
            Err(HostGrantError::InvalidCatalogEntry(_))
        ));

        let mut missing_name = base_mgr.clone();
        missing_name[0].as_object_mut().unwrap().remove("name");
        assert!(matches!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &missing_name),
            Err(HostGrantError::InvalidCatalogEntry(_))
        ));

        let mut blank_desc = base_mgr.clone();
        blank_desc[0]["description"] = json!("   ");
        assert!(matches!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &blank_desc),
            Err(HostGrantError::InvalidCatalogEntry(_))
        ));

        let mut bad_schema = base_mgr.clone();
        bad_schema[0]["inputSchema"] = json!({"type": "array"});
        assert!(matches!(
            validate_host_catalog(HostRole::Manager, HUB_TOOLS, CENTRAL_TOOLS, &bad_schema),
            Err(HostGrantError::InvalidCatalogEntry(_))
        ));

        // Foreign service declaration carrying a valid host tool name.
        let mut foreign_service = base_mgr;
        foreign_service[0]["service"] = json!("other-service");
        assert_eq!(
            validate_host_catalog(
                HostRole::Manager,
                HUB_TOOLS,
                CENTRAL_TOOLS,
                &foreign_service
            )
            .unwrap_err(),
            HostGrantError::ForeignService {
                tool: foreign_service[0]["name"].as_str().unwrap().to_owned(),
                service: "other-service".into(),
            }
        );
    }

    #[test]
    fn other_service_matching_name_is_not_a_host_grant() {
        let hub_grant = checked_host_grant("hub").unwrap();
        let mgr_grant = checked_host_grant("manager").unwrap();

        assert!(hub_grant.allows_service_tool(HOST_SERVICE_NAME, "read_repo_file"));
        assert!(hub_grant.allows_service_tool(HOST_SERVICE_NAME, "dispatch_task"));
        assert!(mgr_grant.allows_service_tool(HOST_SERVICE_NAME, "read_repo_file"));
        assert!(!mgr_grant.allows_service_tool(HOST_SERVICE_NAME, "dispatch_task"));

        for foreign_service in [
            "other-service",
            "host-other",
            "",
            "polyclave-hub ",
            "POLYCLAVE-HUB",
            "mcp__other__polyclave-hub",
        ] {
            assert!(
                !hub_grant.allows_service_tool(foreign_service, "read_repo_file"),
                "foreign service {foreign_service:?} must not match host grant"
            );
            assert!(
                !mgr_grant.allows_service_tool(foreign_service, "read_repo_file"),
                "foreign service {foreign_service:?} must not match manager host grant"
            );
        }

        for qualified in [
            "mcp__other__read_repo_file",
            "mcp__host__read_repo_file",
            "other.read_repo_file",
            "other::read_repo_file",
            "other/read_repo_file",
        ] {
            assert!(
                !hub_grant.allows_tool(qualified),
                "qualified name {qualified:?} must not match host grant"
            );
            assert!(
                !mgr_grant.allows_tool(qualified),
                "qualified name {qualified:?} must not match manager host grant"
            );
        }
    }

    #[tokio::test]
    async fn unknown_role_refused_in_production_dispatch_for_harmless_local_read() {
        let (dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let repo_str = dir.path().join("repo").to_str().unwrap().to_owned();

        // Warm static grants before checking per-call build count.
        let _ = checked_host_grant("hub").unwrap();
        let _ = checked_host_grant("manager").unwrap();
        let warmed_builds = static_declaration_build_count();

        // Confirm the harmless local read succeeds for both valid roles.
        for valid_role in ["hub", "manager"] {
            let caller = ToolScope::new(1, "hub", valid_role, &repo_str);
            let via_exec = hub
                .execute_tool(
                    caller.clone(),
                    "read_repo_file".into(),
                    json!({"rel_path": "hello.txt"}),
                    Stop::default(),
                )
                .await
                .unwrap_or_else(|e| panic!("valid role {valid_role} execute_tool failed: {e}"));
            assert!(
                via_exec.to_string().contains("line1"),
                "expected local file content for {valid_role}: {via_exec}"
            );
            let via_call = hub
                .call_tool(&caller, "read_repo_file", json!({"rel_path": "hello.txt"}))
                .await
                .unwrap_or_else(|e| panic!("valid role {valid_role} call_tool failed: {e}"));
            assert!(
                via_call.to_string().contains("line1"),
                "expected local file content for {valid_role}: {via_call}"
            );
        }

        // Manager cannot call any central tool.
        let mgr = ToolScope::new(1, "hub", "manager", &repo_str);
        for central in CENTRAL_TOOLS {
            assert!(
                matches!(
                    hub.call_tool(&mgr, central, json!({})).await,
                    Err(Error::Policy)
                ),
                "manager must be denied central tool {central}"
            );
        }

        // Service-qualified / foreign names are refused even for a valid Hub caller.
        let hub_caller = ToolScope::new(1, "hub", "hub", &repo_str);
        for qualified in [
            "mcp__other__read_repo_file",
            "mcp__host__read_repo_file",
            "other::read_repo_file",
            "other.read_repo_file",
        ] {
            assert!(
                matches!(
                    hub.call_tool(&hub_caller, qualified, json!({"rel_path": "hello.txt"}))
                        .await,
                    Err(Error::Policy)
                ),
                "qualified name {qualified} must be refused in call_tool"
            );
            assert!(
                matches!(
                    hub.execute_tool(
                        hub_caller.clone(),
                        qualified.into(),
                        json!({"rel_path": "hello.txt"}),
                        Stop::default(),
                    )
                    .await,
                    Err(Error::Policy)
                ),
                "qualified name {qualified} must be refused in execute_tool"
            );
        }

        // Unknown/non-exact roles are refused through every production dispatch path
        // for both sync local reads and async read tools.
        for bad_role in [
            "", "worker", "reviewer", "admin", "HUB", "Manager", "hub ", " manager", "hub\n",
            "other",
        ] {
            let caller = ToolScope::new(1, "hub", bad_role, &repo_str);
            assert!(
                matches!(
                    hub.execute_tool(
                        caller.clone(),
                        "read_repo_file".into(),
                        json!({"rel_path": "hello.txt"}),
                        Stop::default(),
                    )
                    .await,
                    Err(Error::Policy)
                ),
                "execute_tool must refuse unknown role {bad_role:?}"
            );
            assert!(
                matches!(
                    hub.call_tool(&caller, "read_repo_file", json!({"rel_path": "hello.txt"}))
                        .await,
                    Err(Error::Policy)
                ),
                "call_tool must refuse unknown role {bad_role:?}"
            );
            assert!(
                matches!(
                    hub.tool(&caller, "read_repo_file", json!({"rel_path": "hello.txt"})),
                    Err(Error::Policy)
                ),
                "tool must refuse unknown role {bad_role:?}"
            );
            assert!(
                matches!(
                    hub.execute_tool(caller, "list_branches".into(), json!({}), Stop::default(),)
                        .await,
                    Err(Error::Policy)
                ),
                "async execute_tool arm must refuse unknown role {bad_role:?}"
            );
        }

        // Per-call dispatch must not rebuild static JSON tool declarations.
        assert_eq!(
            static_declaration_build_count(),
            warmed_builds,
            "per-call dispatch rebuilt static JSON tool declarations"
        );

        hub.close().await;
    }

    #[derive(Default)]
    struct RecordingApiProvider {
        requests: Mutex<Vec<HubRequest>>,
        replies: Mutex<std::collections::VecDeque<HubReply>>,
    }

    impl RecordingApiProvider {
        fn with_replies(replies: Vec<HubReply>) -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
                replies: Mutex::new(replies.into_iter().collect()),
            }
        }

        fn recorded(&self) -> Vec<HubRequest> {
            self.requests.lock().unwrap().clone()
        }

        fn call_count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    impl HubModelProvider for RecordingApiProvider {
        fn complete(
            &self,
            request: HubRequest,
            _events: broadcast::Sender<ProviderEvent>,
        ) -> ProviderFuture<'_> {
            self.requests.lock().unwrap().push(request);
            let reply = self
                .replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| HubReply {
                    text: "recorded-ok".into(),
                    ..Default::default()
                });
            Box::pin(async move { Ok(reply) })
        }
    }

    fn insert_manager_session(hub: &Hub, repo_str: &str) {
        let repo = repo_str.to_owned();
        hub.store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr','Manager','manager',?1,'api','m1','now')",
                    [&repo],
                )?;
                Ok(())
            })
            .unwrap();
    }

    fn authorize_mcp_turn(hub: &Hub, session: &str, req_id: &str) -> HubTurn {
        hub.store
            .hub_enqueue(session, req_id, "mcp fixture")
            .unwrap();
        let turn = hub
            .store
            .hub_claim(session, "fixture-host", &hub.boot)
            .unwrap()
            .unwrap();
        hub.store.hub_authorize(turn.id, None).unwrap();
        turn
    }

    fn corrupt_catalog_variants(role: HostRole) -> Vec<(&'static str, Vec<Value>)> {
        let base = raw_tool_declarations(role);
        let mut duplicate = base.clone();
        duplicate.push(base[0].clone());

        let mut missing = base.clone();
        missing.pop();

        let mut extra = base.clone();
        extra.push(json!({
            "name": "shell_exec",
            "description": "unexpected extra tool",
            "inputSchema": {"type": "object", "properties": {}}
        }));

        let mut malformed = base.clone();
        malformed[0]["name"] = json!("mcp__other__read_repo_file");

        let mut foreign = base;
        foreign[0]["service"] = json!("other-service");

        vec![
            ("duplicate", duplicate),
            ("missing", missing),
            ("extra", extra),
            ("malformed", malformed),
            ("foreign_service", foreign),
        ]
    }

    async fn post_mcp(
        app: &Router,
        bearer: Option<&str>,
        origin: Option<&str>,
        payload: Value,
    ) -> (StatusCode, Vec<u8>) {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let mut builder = Request::post("/mcp").header("content-type", "application/json");
        if let Some(token) = bearer {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if let Some(origin_val) = origin {
            builder = builder.header("origin", origin_val);
        }
        let req = builder.body(Body::from(payload.to_string())).unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1024 * 1024)
            .await
            .unwrap()
            .to_vec();
        (status, bytes)
    }

    #[tokio::test]
    async fn http_mcp_tools_list_and_call_enforce_checked_grants_and_preserve_transport() {
        let (dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let repo_str = dir.path().join("repo").to_str().unwrap().to_owned();
        insert_manager_session(&hub, &repo_str);

        let hub_turn = authorize_mcp_turn(&hub, "hub", "mcp-hub-valid");
        let mgr_turn = authorize_mcp_turn(&hub, "mgr", "mcp-mgr-valid");
        let app = Router::new()
            .route("/mcp", post(http::mcp))
            .with_state(hub.clone());

        // Preserved transport protections: origin 403, missing/bad auth 401, secret leak 401.
        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            Some("https://evil.example"),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.is_empty());

        let (status, body) = post_mcp(
            &app,
            None,
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(body.is_empty());

        let (status, body) = post_mcp(
            &app,
            Some("invalid-bearer"),
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(body.is_empty());
        assert!(hub.store.last_hub_mcp_activity(hub_turn.id).is_none());

        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":hub_turn.turn_credential()}}}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(body.is_empty());

        // Notification (no id) returns 202 and records activity.
        let (status, _) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert!(hub.store.last_hub_mcp_activity(hub_turn.id).is_some());

        // Initialize and ping remain unchanged.
        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let init: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], HOST_SERVICE_NAME);

        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let ping: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(ping["result"], json!({}));

        // Valid Hub tools/list equals checked_host_grant("hub").tools().
        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let hub_list: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            hub_list["result"]["tools"].as_array().unwrap().as_slice(),
            checked_host_grant("hub").unwrap().tools()
        );

        // Valid Hub read_repo_file succeeds.
        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":"hello.txt"}}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let hub_read: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(hub_read["result"]["isError"], false);
        assert!(hub_read["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("line1"));

        // Valid Manager tools/list equals checked_host_grant("manager").tools() and excludes all central tools.
        let (status, body) = post_mcp(
            &app,
            Some(mgr_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/list"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let mgr_list: Value = serde_json::from_slice(&body).unwrap();
        let mgr_tools = mgr_list["result"]["tools"].as_array().unwrap();
        assert_eq!(
            mgr_tools.as_slice(),
            checked_host_grant("manager").unwrap().tools()
        );
        let mgr_names: BTreeSet<&str> = mgr_tools
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for central in CENTRAL_TOOLS {
            assert!(
                !mgr_names.contains(central),
                "manager MCP tools/list must exclude central tool {central}"
            );
        }

        // Valid Manager local read succeeds.
        let (status, body) = post_mcp(
            &app,
            Some(mgr_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":"hello.txt"}}}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let mgr_read: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(mgr_read["result"]["isError"], false);
        assert!(mgr_read["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("line1"));

        // Manager calling any central tool through /mcp is refused with zero side effects.
        for central in CENTRAL_TOOLS {
            let (status, body) = post_mcp(
                &app,
                Some(mgr_turn.turn_credential()),
                None,
                json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":central,"arguments":{"title":"blocked","prompt":"blocked","node_id":"n1","action":"worker_run","run_id":"r1","id":"m1","prior":"m0"}}}),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            let resp: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(resp["result"]["isError"], true, "central tool {central}");
            assert_eq!(resp["result"]["content"][0]["text"], "Tool request refused");
        }
        let (ticket_count, run_count, memory_count): (i64, i64, i64) = hub
            .store
            .read(|db| {
                Ok((
                    db.query_row("SELECT COUNT(*) FROM tickets", [], |r| r.get(0))?,
                    db.query_row("SELECT COUNT(*) FROM runs", [], |r| r.get(0))?,
                    db.query_row("SELECT COUNT(*) FROM memory_items", [], |r| r.get(0))?,
                ))
            })
            .unwrap();
        assert_eq!((ticket_count, run_count, memory_count), (0, 0, 0));

        // Revoked turn is rejected for both tools/list and tools/call.
        let revoked_id = mgr_turn.id;
        hub.store
            .write(move |db| {
                db.execute("UPDATE turns SET mcp_revoked=1 WHERE id=?1", [revoked_id])?;
                Ok(())
            })
            .unwrap();
        for method in ["tools/list", "tools/call"] {
            let (status, body) = post_mcp(
                &app,
                Some(mgr_turn.turn_credential()),
                None,
                json!({"jsonrpc":"2.0","id":8,"method":method,"params":{"name":"read_repo_file","arguments":{"rel_path":"hello.txt"}}}),
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            assert!(body.is_empty());
        }

        hub.close().await;
    }

    #[tokio::test]
    async fn http_mcp_fails_closed_on_invalid_role_and_corrupt_catalog() {
        let (dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let repo_str = dir.path().join("repo").to_str().unwrap().to_owned();
        insert_manager_session(&hub, &repo_str);
        let app = Router::new()
            .route("/mcp", post(http::mcp))
            .with_state(hub.clone());

        // Layer 1: non-hub/manager role and role/mode mismatch fail closed at POST /mcp with 401 and empty body.
        for (session_role, turn_mode, label) in [
            ("worker", "hub", "worker-session-hub-mode"),
            ("worker", "manager", "worker-session-manager-mode"),
            ("manager", "hub", "manager-session-hub-mode"),
            ("hub", "manager", "hub-session-manager-mode"),
        ] {
            let turn = authorize_mcp_turn(&hub, "hub", label);
            let sr = session_role.to_owned();
            let tm = turn_mode.to_owned();
            let tid = turn.id;
            hub.store
                .write(move |db| {
                    db.execute("UPDATE sessions SET role=?1 WHERE id='hub'", [&sr])?;
                    db.execute("UPDATE turns SET mode=?1 WHERE id=?2", params![tm, tid])?;
                    Ok(())
                })
                .unwrap();

            for payload in [
                json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":"hello.txt"}}}),
            ] {
                let (status, body) =
                    post_mcp(&app, Some(turn.turn_credential()), None, payload).await;
                assert_eq!(status, StatusCode::UNAUTHORIZED, "case {label}");
                assert!(body.is_empty(), "must not leak body or tools for {label}");
                assert!(
                    !String::from_utf8_lossy(&body).contains(turn.turn_credential()),
                    "must not leak credential"
                );
            }
            assert!(hub.store.last_hub_mcp_activity(turn.id).is_none());

            // Restore hub role and close out turn before next case.
            hub.store
                .write(move |db| {
                    db.execute("UPDATE sessions SET role='hub' WHERE id='hub'", [])?;
                    db.execute("UPDATE turns SET mode='hub' WHERE id=?1", [tid])?;
                    Ok(())
                })
                .unwrap();
            hub.store.hub_end_without_reply(tid, "cancel").unwrap();
        }

        // Layer 2: defense-in-depth in handle_mcp_scoped rejects invalid roles with 403 and no activity.
        let hub_turn = authorize_mcp_turn(&hub, "hub", "mcp-scoped-defense");
        for bad_role in ["", "worker", "HUB", "Manager", "hub ", "manager\n"] {
            for payload in [
                json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":"hello.txt"}}}),
                json!({"jsonrpc":"2.0","id":3,"method":"initialize"}),
                json!({"jsonrpc":"2.0","id":4,"method":"ping"}),
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            ] {
                let resp =
                    http::handle_mcp_scoped(&hub, hub_turn.id, "hub", bad_role, &repo_str, payload)
                        .await;
                assert_eq!(resp.status(), StatusCode::FORBIDDEN, "role {bad_role:?}");
                let bytes = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
                assert!(bytes.is_empty(), "must not fabricate empty tools result");
            }
            assert!(hub.store.last_hub_mcp_activity(hub_turn.id).is_none());
        }

        // Corrupt catalogs fail closed through the real POST /mcp route for both Hub and Manager.
        let mgr_turn = authorize_mcp_turn(&hub, "mgr", "mcp-mgr-corrupt");
        for (session_role, turn) in [(HostRole::Hub, &hub_turn), (HostRole::Manager, &mgr_turn)] {
            for (label, bad_catalog) in corrupt_catalog_variants(session_role) {
                hub.set_host_catalog_override_for_tests(Some(bad_catalog));
                for payload in [
                    json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
                    json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":"hello.txt"}}}),
                ] {
                    let (status, body) =
                        post_mcp(&app, Some(turn.turn_credential()), None, payload).await;
                    assert_eq!(
                        status,
                        StatusCode::FORBIDDEN,
                        "{session_role:?} corrupt catalog {label}"
                    );
                    assert!(
                        body.is_empty(),
                        "{session_role:?} corrupt catalog {label} must not fabricate tools/error details"
                    );
                    let text = String::from_utf8_lossy(&body);
                    assert!(!text.contains(turn.turn_credential()));
                    assert!(!text.contains("shell_exec"));
                    assert!(!text.contains("other-service"));
                }
                assert!(
                    hub.store.last_hub_mcp_activity(turn.id).is_none(),
                    "{session_role:?} corrupt catalog {label} must not record activity"
                );
            }
        }

        // Clearing override restores valid tools/list responses.
        hub.set_host_catalog_override_for_tests(None);
        let (status, body) = post_mcp(
            &app,
            Some(hub_turn.turn_credential()),
            None,
            json!({"jsonrpc":"2.0","id":9,"method":"tools/list"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let restored: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            restored["result"]["tools"].as_array().unwrap().len(),
            HUB_TOOLS.len() + CENTRAL_TOOLS.len()
        );

        hub.close().await;
    }

    #[tokio::test]
    async fn api_turn_and_process_enforce_checked_grants_with_zero_provider_calls_on_invalid_scope()
    {
        let (dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let repo_str = dir.path().join("repo").to_str().unwrap().to_owned();
        insert_manager_session(&hub, &repo_str);

        // Warm static grants and verify deterministic zero-rebuild cost across MCP + API paths.
        let expected_hub_api = checked_host_grant("hub").unwrap().api_tools();
        let expected_mgr_api = checked_host_grant("manager").unwrap().api_tools();
        let warmed_builds = static_declaration_build_count();

        let expected_inline_hub: Vec<Value> = checked_host_grant("hub")
            .unwrap()
            .tools()
            .iter()
            .map(|v| {
                json!({"type":"function","function":{
                    "name":v["name"],"description":v["description"],"parameters":v["inputSchema"]}})
            })
            .collect();
        assert_eq!(expected_hub_api, expected_inline_hub.as_slice());

        // Valid Hub turn via drain -> process -> api_turn receives exact HUB + CENTRAL api_tools.
        let hub_provider = Arc::new(RecordingApiProvider::default());
        hub.set_test_provider(hub_provider.clone());
        hub.store
            .hub_enqueue("hub", "api-hub-ok", "hello hub")
            .unwrap();
        assert!(hub.drain("hub", &Stop::default()).await);
        let hub_reqs = hub_provider.recorded();
        assert_eq!(hub_reqs.len(), 1);
        assert_eq!(hub_reqs[0].tools.as_slice(), expected_hub_api);

        // Valid Manager turn receives ONLY HUB_TOOLS and refuses any central tool call emitted by provider.
        let central_calls = CENTRAL_TOOLS
            .iter()
            .enumerate()
            .map(|(idx, name)| polyclave_hub::provider::ToolCall {
                id: format!("mgr_central_{idx}"),
                kind: "function".into(),
                function: polyclave_hub::provider::FunctionCall {
                    name: (*name).to_owned(),
                    arguments: json!({"title":"blocked","prompt":"blocked","node_id":"n1","action":"worker_run","run_id":"r1","id":"m1","prior":"m0"}).to_string(),
                },
            })
            .collect();
        let mgr_provider = Arc::new(RecordingApiProvider::with_replies(vec![
            HubReply {
                calls: central_calls,
                ..Default::default()
            },
            HubReply {
                text: "mgr-done".into(),
                ..Default::default()
            },
        ]));
        hub.set_test_provider(mgr_provider.clone());
        hub.store
            .hub_enqueue("mgr", "api-mgr-ok", "hello manager")
            .unwrap();
        assert!(hub.drain("mgr", &Stop::default()).await);
        let mgr_reqs = mgr_provider.recorded();
        assert_eq!(mgr_reqs.len(), 2);
        assert_eq!(mgr_reqs[0].tools.as_slice(), expected_mgr_api);
        let mgr_tool_names: BTreeSet<&str> = mgr_reqs[0]
            .tools
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        for central in CENTRAL_TOOLS {
            assert!(
                !mgr_tool_names.contains(central),
                "manager HubRequest must exclude central tool {central}"
            );
        }
        let tool_msgs: Vec<_> = mgr_reqs[1]
            .messages
            .iter()
            .filter(|m| m.role == Role::Tool)
            .collect();
        assert_eq!(tool_msgs.len(), CENTRAL_TOOLS.len());
        for msg in tool_msgs {
            assert_eq!(
                serde_json::from_str::<Value>(&msg.content).unwrap(),
                json!({"error":"tool request refused"})
            );
        }
        let (ticket_count, run_count, memory_count): (i64, i64, i64) = hub
            .store
            .read(|db| {
                Ok((
                    db.query_row("SELECT COUNT(*) FROM tickets", [], |r| r.get(0))?,
                    db.query_row("SELECT COUNT(*) FROM runs", [], |r| r.get(0))?,
                    db.query_row("SELECT COUNT(*) FROM memory_items", [], |r| r.get(0))?,
                ))
            })
            .unwrap();
        assert_eq!((ticket_count, run_count, memory_count), (0, 0, 0));

        // Negative case: invalid roles passed directly to api_turn produce ZERO provider calls and ZERO events.
        let neg_provider = Arc::new(RecordingApiProvider::default());
        for bad_role in [
            "", "worker", "reviewer", "admin", "HUB", "Manager", "hub ", " manager", "hub\n",
            "other",
        ] {
            hub.store
                .hub_enqueue("hub", &format!("api-bad-{bad_role}"), "should fail")
                .unwrap();
            let claim = hub
                .store
                .hub_claim("hub", "fixture-host", &hub.boot)
                .unwrap()
                .unwrap();
            let tid = claim.id;
            let (ev_tx, _ev_rx) = broadcast::channel(8);
            let err = hub
                .api_turn(
                    neg_provider.as_ref(),
                    false,
                    claim,
                    bad_role,
                    vec![ChatMessage::text(Role::User, "should fail")],
                    None,
                    &Stop::default(),
                    ev_tx,
                )
                .await
                .unwrap_err();
            assert!(
                matches!(err, Error::Policy),
                "api_turn must refuse invalid role {bad_role:?}: {err:?}"
            );
            let events: i64 = hub
                .store
                .read(move |db| {
                    Ok(db.query_row(
                        "SELECT COUNT(*) FROM hub_api_turn_events WHERE turn_id=?1",
                        [tid],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            assert_eq!(events, 0);
            hub.store.hub_end_without_reply(tid, "exit").unwrap();
        }
        assert_eq!(
            neg_provider.call_count(),
            0,
            "invalid role must trigger zero provider calls"
        );

        // Negative case: corrupt catalog fails closed in drain -> process -> api_turn with zero provider calls and clean turn teardown.
        hub.set_test_provider(neg_provider.clone());
        for (session, role) in [("hub", HostRole::Hub), ("mgr", HostRole::Manager)] {
            for (label, bad_catalog) in corrupt_catalog_variants(role) {
                hub.set_host_catalog_override_for_tests(Some(bad_catalog));
                let msg = hub
                    .store
                    .hub_enqueue(
                        session,
                        &format!("corrupt-{session}-{label}"),
                        "must not send",
                    )
                    .unwrap();
                assert!(hub.drain(session, &Stop::default()).await);
                assert_eq!(
                    neg_provider.call_count(),
                    0,
                    "{session} corrupt catalog {label} must make zero provider calls"
                );
                let (turn_id, status, end_reason, phase, mcp_revoked, events, err_text): (
                    i64,
                    String,
                    Option<String>,
                    String,
                    i64,
                    i64,
                    String,
                ) = hub
                    .store
                    .read(move |db| {
                        let (tid, status, end_reason, phase, mcp_revoked) = db.query_row(
                            "SELECT id, status, end_reason, phase, mcp_revoked FROM turns WHERE id=(SELECT turn_id FROM messages WHERE id=?1)",
                            [msg.id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                        )?;
                        let events = db.query_row(
                            "SELECT COUNT(*) FROM hub_api_turn_events WHERE turn_id=?1",
                            [tid],
                            |r| r.get(0),
                        )?;
                        let err_text = db.query_row(
                            "SELECT text FROM messages WHERE turn_id=?1 AND json_extract(metadata_json,'$.kind')='hub_error'",
                            [tid],
                            |r| r.get(0),
                        )?;
                        Ok((tid, status, end_reason, phase, mcp_revoked, events, err_text))
                    })
                    .unwrap();
                assert_eq!(status, "failed");
                assert_eq!(end_reason.as_deref(), Some("exit"));
                assert_eq!(phase, "prepared");
                assert_eq!(mcp_revoked, 1);
                assert_eq!(events, 0);
                assert!(!err_text.contains("shell_exec"));
                assert!(!err_text.contains("other-service"));
                let queued: i64 = hub
                    .store
                    .read(move |db| {
                        Ok(db.query_row(
                            "SELECT queued FROM messages WHERE id=?1",
                            [msg.id],
                            |r| r.get(0),
                        )?)
                    })
                    .unwrap();
                assert_eq!(queued, 0);
                assert!(hub.store.last_hub_mcp_activity(turn_id).is_none());
            }
        }

        // Direct api_turn with corrupt catalog also returns Err(Error::Policy) with zero provider calls.
        let (_, bad_catalog) = corrupt_catalog_variants(HostRole::Hub)
            .into_iter()
            .next()
            .unwrap();
        hub.set_host_catalog_override_for_tests(Some(bad_catalog));
        hub.store
            .hub_enqueue("hub", "direct-api-corrupt", "blocked")
            .unwrap();
        let claim = hub
            .store
            .hub_claim("hub", "fixture-host", &hub.boot)
            .unwrap()
            .unwrap();
        let tid = claim.id;
        let (ev_tx, _ev_rx) = broadcast::channel(8);
        assert!(matches!(
            hub.api_turn(
                neg_provider.as_ref(),
                false,
                claim,
                "hub",
                vec![ChatMessage::text(Role::User, "blocked")],
                None,
                &Stop::default(),
                ev_tx,
            )
            .await,
            Err(Error::Policy)
        ));
        assert_eq!(neg_provider.call_count(), 0);
        hub.store.hub_end_without_reply(tid, "exit").unwrap();

        // Corrupt catalog fails with Error::Policy BEFORE credential/profile resolution when no test provider is set.
        *hub.lifecycle.api_provider.lock().unwrap() = None;
        hub.store
            .hub_enqueue("hub", "no-cred-lookup-corrupt", "blocked")
            .unwrap();
        let claim = hub
            .store
            .hub_claim("hub", "fixture-host", &hub.boot)
            .unwrap()
            .unwrap();
        let tid = claim.id;
        let (ev_tx, _ev_rx) = broadcast::channel(8);
        let err = hub
            .process(claim, &Stop::default(), ev_tx)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Policy),
            "grant check must precede ApiHubProvider::from_registered credential/profile resolution: {err:?}"
        );
        hub.store.hub_end_without_reply(tid, "exit").unwrap();

        // Contrast: with a valid catalog, the same unconfigured API profile reaches Profile/Credential resolution instead of Policy.
        hub.set_host_catalog_override_for_tests(None);
        hub.store
            .hub_enqueue("hub", "no-cred-lookup-valid", "reaches provider")
            .unwrap();
        let claim = hub
            .store
            .hub_claim("hub", "fixture-host", &hub.boot)
            .unwrap()
            .unwrap();
        let tid = claim.id;
        let (ev_tx, _ev_rx) = broadcast::channel(8);
        let err = hub
            .process(claim, &Stop::default(), ev_tx)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Profile | Error::Credential),
            "valid grant must proceed to ApiHubProvider::from_registered: {err:?}"
        );
        hub.store
            .hub_end_without_reply(tid, "never_started")
            .unwrap();

        // Deterministic cost check: zero static declaration rebuilds across all HTTP MCP + API turns.
        let app = Router::new()
            .route("/mcp", post(http::mcp))
            .with_state(hub.clone());
        let hub_mcp_turn = authorize_mcp_turn(&hub, "hub", "cost-mcp-hub");
        let mgr_mcp_turn = authorize_mcp_turn(&hub, "mgr", "cost-mcp-mgr");
        for _ in 0..4 {
            let (s1, _) = post_mcp(
                &app,
                Some(hub_mcp_turn.turn_credential()),
                None,
                json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            )
            .await;
            let (s2, _) = post_mcp(
                &app,
                Some(mgr_mcp_turn.turn_credential()),
                None,
                json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            )
            .await;
            assert_eq!((s1, s2), (StatusCode::OK, StatusCode::OK));
        }
        assert_eq!(
            static_declaration_build_count(),
            warmed_builds,
            "MCP tools/list and API turns must not rebuild static JSON tool declarations"
        );

        hub.close().await;
    }
}
