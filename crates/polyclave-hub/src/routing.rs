use crate::Result;
use polyclave_proto::{ModelVendor, RouteTarget};
use polyclave_store::Store;

/// Batch 11 will try the primary owner, secondary owner and priority list,
/// skipping the Worker's model vendor and unavailable quota, then the Hub.
pub fn route_problem(
    _store: &Store,
    _project_repo: &str,
    hub_session_id: &str,
    _decision_ids: &[String],
    _worker: ModelVendor,
) -> Result<RouteTarget> {
    Ok(RouteTarget::Hub {
        session_id: hub_session_id.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_problem_returns_hub_until_batch_11() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("ledger.db")).unwrap();
        assert_eq!(
            route_problem(
                &store,
                "repo",
                "hub",
                &["decision".into()],
                ModelVendor::Openai
            )
            .unwrap(),
            RouteTarget::Hub {
                session_id: "hub".into()
            }
        );
    }
}
