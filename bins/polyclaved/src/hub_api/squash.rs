use super::{is_full_commit_sha, run_clean_git};
use std::collections::{HashMap, HashSet};
use std::path::Path as FsPath;

pub(super) struct SquashCandidate<'a> {
    pub(super) run_id: &'a str,
    pub(super) base_sha: &'a str,
    pub(super) result_sha: &'a str,
}

struct ChainLink<'a> {
    run_id: &'a str,
    base_sha: String,
    result_sha: String,
}

fn order_linear_chain<'a>(
    candidates: &[SquashCandidate<'a>],
) -> Result<Vec<ChainLink<'a>>, String> {
    if candidates.is_empty() {
        return Err("exact squash verification refused: no candidate runs".to_owned());
    }

    let mut links = Vec::with_capacity(candidates.len());
    let mut by_base: HashMap<&str, usize> = HashMap::with_capacity(candidates.len());
    let mut by_result: HashMap<&str, usize> = HashMap::with_capacity(candidates.len());

    for candidate in candidates {
        let run_id = candidate.run_id;
        if !is_full_commit_sha(candidate.base_sha) {
            return Err(format!(
                "exact squash verification refused: run {run_id} base_sha `{}` is not a valid commit SHA",
                candidate.base_sha
            ));
        }
        if !is_full_commit_sha(candidate.result_sha) {
            return Err(format!(
                "exact squash verification refused: run {run_id} result_sha `{}` is not a valid commit SHA",
                candidate.result_sha
            ));
        }
        let base_sha = candidate.base_sha.to_ascii_lowercase();
        let result_sha = candidate.result_sha.to_ascii_lowercase();
        if base_sha == result_sha {
            return Err(format!(
                "exact squash verification refused: run {run_id} has empty range ({base_sha})"
            ));
        }
        links.push(ChainLink {
            run_id,
            base_sha,
            result_sha,
        });
    }

    for (idx, link) in links.iter().enumerate() {
        if let Some(prev_idx) = by_base.insert(link.base_sha.as_str(), idx) {
            return Err(format!(
                "exact squash verification refused: fork or duplicate base_sha {} between runs {} and {}",
                link.base_sha, links[prev_idx].run_id, link.run_id
            ));
        }
        if let Some(prev_idx) = by_result.insert(link.result_sha.as_str(), idx) {
            return Err(format!(
                "exact squash verification refused: duplicate result_sha {} between runs {} and {}",
                link.result_sha, links[prev_idx].run_id, link.run_id
            ));
        }
    }

    let roots: Vec<usize> = links
        .iter()
        .enumerate()
        .filter(|(_, link)| !by_result.contains_key(link.base_sha.as_str()))
        .map(|(idx, _)| idx)
        .collect();

    if roots.is_empty() {
        return Err(
            "exact squash verification refused: candidate chain contains a cycle".to_owned(),
        );
    }
    if roots.len() > 1 {
        let root_runs: Vec<&str> = roots.iter().map(|&idx| links[idx].run_id).collect();
        return Err(format!(
            "exact squash verification refused: candidate chain is broken or disconnected (multiple start runs: {})",
            root_runs.join(", ")
        ));
    }

    let mut ordered_indices = Vec::with_capacity(links.len());
    let mut visited = HashSet::with_capacity(links.len());
    let mut cur = Some(roots[0]);
    while let Some(idx) = cur {
        if !visited.insert(idx) {
            return Err(
                "exact squash verification refused: candidate chain contains a cycle".to_owned(),
            );
        }
        ordered_indices.push(idx);
        cur = by_base.get(links[idx].result_sha.as_str()).copied();
    }

    if ordered_indices.len() != links.len() {
        return Err(
            "exact squash verification refused: candidate chain is disconnected or contains a cycle"
                .to_owned(),
        );
    }

    let mut ordered = Vec::with_capacity(ordered_indices.len());
    for idx in ordered_indices {
        let link = &links[idx];
        ordered.push(ChainLink {
            run_id: link.run_id,
            base_sha: link.base_sha.clone(),
            result_sha: link.result_sha.clone(),
        });
    }
    Ok(ordered)
}

fn verify_commit_exists(
    repo_path: &FsPath,
    repo_cwd: &str,
    label: &str,
    sha: &str,
) -> Result<(), String> {
    let commit_ref = format!("{sha}^{{commit}}");
    let out = run_clean_git(
        repo_path,
        &["rev-parse", "--verify", "--end-of-options", &commit_ref],
    )?;
    if !out.status.success() {
        return Err(format!(
            "exact squash verification refused: {label} {sha} is not a commit in `{repo_cwd}`"
        ));
    }
    let resolved = std::str::from_utf8(&out.stdout).map_err(|_| {
        format!(
            "exact squash verification refused: git rev-parse returned non-UTF-8 output for {label} {sha}"
        )
    })?;
    if !resolved.trim().eq_ignore_ascii_case(sha) {
        return Err(format!(
            "exact squash verification refused: {label} {sha} resolved to unexpected object `{}`",
            resolved.trim()
        ));
    }
    Ok(())
}

fn check_is_ancestor(repo_path: &FsPath, ancestor: &str, descendant: &str) -> Result<(), String> {
    let out = run_clean_git(
        repo_path,
        &["merge-base", "--is-ancestor", ancestor, descendant],
    )?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(1) => Err(format!(
            "exact squash verification refused: {ancestor} is not an ancestor of {descendant}"
        )),
        _ => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Err(format!(
                "exact squash verification refused: git merge-base --is-ancestor failed for {ancestor} and {descendant}: {stderr}"
            ))
        }
    }
}

fn commit_tree_oid(repo_path: &FsPath, label: &str, sha: &str) -> Result<String, String> {
    let tree_ref = format!("{sha}^{{tree}}");
    let out = run_clean_git(
        repo_path,
        &["rev-parse", "--verify", "--end-of-options", &tree_ref],
    )?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(format!(
            "exact squash verification refused: could not resolve tree for {label} {sha}: {stderr}"
        ));
    }
    let tree = std::str::from_utf8(&out.stdout)
        .map_err(|_| {
            format!(
                "exact squash verification refused: git rev-parse returned non-UTF-8 tree for {label} {sha}"
            )
        })?
        .trim();
    if !is_full_commit_sha(tree) {
        return Err(format!(
            "exact squash verification refused: invalid tree OID `{tree}` for {label} {sha}"
        ));
    }
    Ok(tree.to_ascii_lowercase())
}

fn verify_single_parent(
    repo_path: &FsPath,
    merged_sha: &str,
    expected_parent: &str,
) -> Result<(), String> {
    let out = run_clean_git(repo_path, &["rev-list", "--parents", "-n", "1", merged_sha])?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(format!(
            "exact squash verification refused: git rev-list --parents failed for {merged_sha}: {stderr}"
        ));
    }
    let raw = std::str::from_utf8(&out.stdout).map_err(|_| {
        format!(
            "exact squash verification refused: git rev-list --parents returned non-UTF-8 output for {merged_sha}"
        )
    })?;
    let line = raw.trim_end_matches(&['\r', '\n'][..]);
    if line.is_empty() || line.contains('\n') || line.contains('\r') {
        return Err(format!(
            "exact squash verification refused: git rev-list --parents returned malformed output for {merged_sha}"
        ));
    }
    let mut parts = line.split_ascii_whitespace();
    let Some(commit) = parts.next() else {
        return Err(format!(
            "exact squash verification refused: git rev-list --parents returned empty output for {merged_sha}"
        ));
    };
    if !commit.eq_ignore_ascii_case(merged_sha) {
        return Err(format!(
            "exact squash verification refused: git rev-list --parents returned unexpected commit `{commit}` for {merged_sha}"
        ));
    }
    let parents: Vec<&str> = parts.collect();
    if parents.len() != 1 {
        return Err(format!(
            "exact squash verification refused: merged_sha {merged_sha} must have exactly 1 parent equal to first base {expected_parent}, found {}",
            parents.len()
        ));
    }
    let parent = parents[0];
    if !is_full_commit_sha(parent) || !parent.eq_ignore_ascii_case(expected_parent) {
        return Err(format!(
            "exact squash verification refused: merged_sha {merged_sha} parent {parent} does not match first base {expected_parent}"
        ));
    }
    Ok(())
}

fn range_commit_count(
    repo_path: &FsPath,
    label: &str,
    base_sha: &str,
    result_sha: &str,
) -> Result<usize, String> {
    check_is_ancestor(repo_path, base_sha, result_sha)?;
    let range = format!("{base_sha}..{result_sha}");
    let merges = run_clean_git(repo_path, &["rev-list", "--merges", &range])?;
    if !merges.status.success() {
        let stderr = String::from_utf8_lossy(&merges.stderr).trim().to_owned();
        return Err(format!(
            "exact squash verification refused: git rev-list --merges failed for {label} ({range}): {stderr}"
        ));
    }
    let merges_stdout = std::str::from_utf8(&merges.stdout).map_err(|_| {
        format!(
            "exact squash verification refused: git rev-list --merges returned non-UTF-8 output for {label} ({range})"
        )
    })?;
    if let Some(first_merge) = merges_stdout.lines().find(|l| !l.trim().is_empty()) {
        return Err(format!(
            "exact squash verification refused: {label} range {range} contains merge commit {}",
            first_merge.trim()
        ));
    }
    let count_out = run_clean_git(repo_path, &["rev-list", "--count", &range])?;
    if !count_out.status.success() {
        let stderr = String::from_utf8_lossy(&count_out.stderr).trim().to_owned();
        return Err(format!(
            "exact squash verification refused: git rev-list --count failed for {label} ({range}): {stderr}"
        ));
    }
    let count_str = std::str::from_utf8(&count_out.stdout)
        .map_err(|_| {
            format!(
                "exact squash verification refused: git rev-list --count returned non-UTF-8 output for {label} ({range})"
            )
        })?
        .trim();
    count_str.parse::<usize>().map_err(|_| {
        format!(
            "exact squash verification refused: git rev-list --count returned invalid count `{count_str}` for {label} ({range})"
        )
    })
}

pub(super) fn verify_exact_squash_chain(
    repo_path: &FsPath,
    repo_cwd: &str,
    merged_sha: &str,
    candidates: &[SquashCandidate<'_>],
) -> Result<(), String> {
    if !is_full_commit_sha(merged_sha) {
        return Err(format!(
            "exact squash verification refused: merged_sha `{merged_sha}` is not a valid commit SHA"
        ));
    }
    let merged_sha = merged_sha.to_ascii_lowercase();
    let chain = order_linear_chain(candidates)?;
    let first_base = chain[0].base_sha.as_str();
    let final_result = chain[chain.len() - 1].result_sha.as_str();

    verify_commit_exists(repo_path, repo_cwd, "merged_sha", &merged_sha)?;
    check_is_ancestor(repo_path, &merged_sha, "refs/heads/main")?;
    verify_single_parent(repo_path, &merged_sha, first_base)?;

    let mut first_base_tree = String::new();
    let mut final_result_tree = String::new();
    for (idx, link) in chain.iter().enumerate() {
        let base_label = format!("run {} base_sha", link.run_id);
        let result_label = format!("run {} result_sha", link.run_id);
        verify_commit_exists(repo_path, repo_cwd, &base_label, &link.base_sha)?;
        verify_commit_exists(repo_path, repo_cwd, &result_label, &link.result_sha)?;
        let count = range_commit_count(
            repo_path,
            &format!("run {}", link.run_id),
            &link.base_sha,
            &link.result_sha,
        )?;
        if count == 0 {
            return Err(format!(
                "exact squash verification refused: run {} range {}..{} is empty",
                link.run_id, link.base_sha, link.result_sha
            ));
        }
        let base_tree = commit_tree_oid(repo_path, &base_label, &link.base_sha)?;
        let result_tree = commit_tree_oid(repo_path, &result_label, &link.result_sha)?;
        if base_tree == result_tree {
            return Err(format!(
                "exact squash verification refused: run {} has empty net delta ({}..{})",
                link.run_id, link.base_sha, link.result_sha
            ));
        }
        if idx == 0 {
            first_base_tree = base_tree;
        }
        if idx + 1 == chain.len() {
            final_result_tree = result_tree;
        }
    }

    let combined_count = range_commit_count(repo_path, "combined chain", first_base, final_result)?;
    if combined_count < 2 {
        return Err(format!(
            "exact squash verification refused: combined range {first_base}..{final_result} has {combined_count} commit(s), need at least 2"
        ));
    }
    if first_base_tree == final_result_tree {
        return Err(format!(
            "exact squash verification refused: combined range {first_base}..{final_result} has zero net change"
        ));
    }

    let merged_tree = commit_tree_oid(repo_path, "merged_sha", &merged_sha)?;
    if merged_tree != final_result_tree {
        return Err(format!(
            "exact squash verification refused: merged_sha {merged_sha} tree {merged_tree} does not match final result tree {final_result_tree}"
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand<'a>(run_id: &'a str, base_sha: &'a str, result_sha: &'a str) -> SquashCandidate<'a> {
        SquashCandidate {
            run_id,
            base_sha,
            result_sha,
        }
    }

    #[test]
    fn order_linear_chain_orders_independent_of_input_order_and_rejects_bad_graphs() {
        let a = "1111111111111111111111111111111111111111";
        let b = "2222222222222222222222222222222222222222";
        let c = "3333333333333333333333333333333333333333";
        let d = "4444444444444444444444444444444444444444";

        // Out-of-order input still produces exact chain order a->b, b->c, c->d.
        let ordered = order_linear_chain(&[cand("r3", c, d), cand("r1", a, b), cand("r2", b, c)])
            .expect("valid chain");
        let ids: Vec<&str> = ordered.iter().map(|l| l.run_id).collect();
        assert_eq!(ids, vec!["r1", "r2", "r3"]);

        // Cycle.
        let cycle = order_linear_chain(&[cand("r1", a, b), cand("r2", b, a)])
            .err()
            .unwrap();
        assert!(cycle.contains("cycle"), "{cycle}");

        // Root plus disconnected cycle.
        let root_cycle =
            order_linear_chain(&[cand("r1", a, b), cand("r2", c, d), cand("r3", d, c)])
                .err()
                .unwrap();
        assert!(
            root_cycle.contains("disconnected") || root_cycle.contains("cycle"),
            "{root_cycle}"
        );

        // Duplicate result (convergent join).
        let join = order_linear_chain(&[cand("r1", a, c), cand("r2", b, c)])
            .err()
            .unwrap();
        assert!(join.contains("duplicate result_sha"), "{join}");

        // Fork (duplicate base).
        let fork = order_linear_chain(&[cand("r1", a, b), cand("r2", a, c)])
            .err()
            .unwrap();
        assert!(fork.contains("fork or duplicate base_sha"), "{fork}");

        // Broken / missing link.
        let broken = order_linear_chain(&[cand("r1", a, b), cand("r2", c, d)])
            .err()
            .unwrap();
        assert!(broken.contains("broken or disconnected"), "{broken}");

        // Self-loop / empty range.
        let self_loop = order_linear_chain(&[cand("r1", a, a)]).err().unwrap();
        assert!(self_loop.contains("empty range"), "{self_loop}");
    }

    #[test]
    fn verify_exact_squash_chain_rejects_single_commit_range() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let run = |args: &[&str]| -> String {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Test"]);
        run(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(repo.join("README.md"), "init\n").unwrap();
        run(&["add", "README.md"]);
        run(&["commit", "-m", "init"]);
        let base_sha = run(&["rev-parse", "HEAD"]);
        std::fs::write(repo.join("only.txt"), "only\n").unwrap();
        run(&["add", "only.txt"]);
        run(&["commit", "-m", "single commit"]);
        let only_sha = run(&["rev-parse", "HEAD"]);
        let tree = run(&["rev-parse", &format!("{only_sha}^{{tree}}")]);
        let squash_sha = run(&["commit-tree", &tree, "-p", &base_sha, "-m", "amended"]);
        run(&["update-ref", "refs/heads/main", &squash_sha]);

        let err = verify_exact_squash_chain(
            repo,
            repo.to_str().unwrap(),
            &squash_sha,
            &[cand("r1", &base_sha, &only_sha)],
        )
        .err()
        .unwrap();
        assert!(err.contains("need at least 2"), "{err}");
    }
}
