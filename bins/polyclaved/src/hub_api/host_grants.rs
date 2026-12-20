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
use serde_json::Value;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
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

    #[cfg(test)]
    pub(super) fn tools(&self) -> &[Value] {
        &self.tools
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

    Ok(HostGrant {
        role,
        tools: declared.to_vec(),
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

/// Infallible compatibility wrapper for `tools::tool_list(bool)`.
/// Exposes zero tools if static catalog validation ever fails.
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
    use crate::hub_api::{Stop, ToolScope};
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
}
