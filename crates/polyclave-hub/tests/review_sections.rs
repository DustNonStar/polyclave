//! Required review sections keep the body written under their nested headings,
//! without accepting empty, heading-only or missing sections.

use polyclave_hub::pr_gate::{
    check_review_chunk, enforce_review_sections, missing_review_sections, ReviewOutcome,
};
use polyclave_proto::ReviewVerdict;

const CALLERS: &str = "## Callers";
const SAFETY: &str = "## Safety constraints";
const FREQUENCY: &str = "## Frequency claims";
const NONE: Vec<&str> = Vec::new();

/// `callers` supplies the whole Callers section; the other two are complete.
fn report(callers: &str) -> String {
    format!(
        "{callers}\n## Safety constraints\nkept\n## Frequency claims\nonce per Run\n\nVERDICT: APPROVE"
    )
}

fn approve(comments: String) -> ReviewOutcome {
    ReviewOutcome {
        verdict: ReviewVerdict::Approve,
        comments,
    }
}

/// Synthetic report in the shape of v24beed03 Part 2, which was falsely
/// reported as missing sections.
const NESTED_PART: &str = "\
# Review: Part 2

## Callers

### `crates/example/src/lib.rs`

- `run` is called by `main` (src/main.rs:10).
- `stop` is called by `run` (src/lib.rs:42).

### `crates/example/src/store.rs`

- `load` is called by `run` (src/lib.rs:20).

## Safety constraints

### Isolation

- Unchanged.

## Frequency claims

### `load`

- Once at startup.

VERDICT: APPROVE";

#[test]
fn body_under_nested_heading_counts() {
    for callers in [
        "## Callers\n### `src/lib.rs`\n- main calls run",
        "## Callers\n\n### `src/lib.rs`\n\nmain calls run",
        // Several nested headings, with the body only under the last one.
        "## Callers\n### a\n### b\n#### c\nmain calls run",
        // Coming back up to a level that is still nested keeps the section.
        "## Callers\n#### deep\n### less deep\nmain calls run",
    ] {
        assert_eq!(
            missing_review_sections(&report(callers)),
            NONE,
            "{callers:?}"
        );
    }
}

#[test]
fn nested_headings_without_body_are_still_missing() {
    for callers in [
        "## Callers",
        "## Callers\n### `src/lib.rs`",
        "## Callers\n\n### `src/lib.rs`\n   \n#### run\n\n### `src/main.rs`\n",
    ] {
        assert_eq!(
            missing_review_sections(&report(callers)),
            vec![CALLERS],
            "{callers:?}"
        );
    }
    // A verdict line under a nested heading is not a body either.
    assert_eq!(
        missing_review_sections(
            "## Callers\nok\n## Safety constraints\nok\n## Frequency claims\n### load\nVERDICT: APPROVE"
        ),
        vec![FREQUENCY]
    );
}

#[test]
fn heading_only_safety_constraints_is_rejected() {
    for safety in [
        "## Safety constraints",
        "## Safety constraints\n### Isolation",
    ] {
        let text = format!(
            "## Callers\nmain calls run\n{safety}\n## Frequency claims\nonce\nVERDICT: APPROVE"
        );
        assert_eq!(missing_review_sections(&text), vec![SAFETY], "{safety:?}");
        assert_eq!(
            check_review_chunk(approve(text)).unwrap().verdict,
            ReviewVerdict::Revise,
            "{safety:?}"
        );
    }
}

#[test]
fn unrelated_same_level_or_shallower_heading_ends_the_section() {
    for callers in [
        "## Callers\n\n## Notes\nunrelated body",
        "## Callers\n# Notes\nunrelated body",
        // Headings nested under the unrelated one do not reopen the section.
        "## Callers\n## Notes\n### detail\nunrelated body",
        "## Callers\n### lib\n## Notes\n### detail\nunrelated body",
    ] {
        assert_eq!(
            missing_review_sections(&report(callers)),
            vec![CALLERS],
            "{callers:?}"
        );
    }
}

#[test]
fn nesting_is_relative_to_the_required_heading_level() {
    assert_eq!(
        missing_review_sections(&report("### callers:\n#### `src/lib.rs`\nmain calls run")),
        NONE
    );
    for callers in [
        "### callers:\n#### `src/lib.rs`",
        "### callers:\n### Notes\nunrelated body",
        "### callers:\n## Notes\nunrelated body",
        "### callers:\n#### `src/lib.rs`\n## Notes\nunrelated body",
    ] {
        assert_eq!(
            missing_review_sections(&report(callers)),
            vec![CALLERS],
            "{callers:?}"
        );
    }
}

#[test]
fn required_heading_at_any_level_switches_section() {
    // Deeper and shallower required headings each take over the body, and the
    // nesting level is then measured from the new heading.
    assert_eq!(
        missing_review_sections(
            "## Callers\n### Safety constraints\n#### Isolation\nkept\n# Frequency claims\n## load\nonce\nVERDICT: APPROVE"
        ),
        vec![CALLERS]
    );
    assert_eq!(
        missing_review_sections(
            "## Callers\nok\n#### Safety constraints\n### Notes\nunrelated body\n## Frequency claims\nonce\nVERDICT: APPROVE"
        ),
        vec![SAFETY]
    );
}

#[test]
fn normalized_required_headings_still_match() {
    assert_eq!(
        missing_review_sections(
            "### callers:\nmain calls run\n  # SAFETY CONSTRAINTS:  \nkept\n#### frequency claims\nonce\nVERDICT: APPROVE"
        ),
        NONE
    );
}

#[test]
fn fenced_lines_are_neither_headings_nor_body() {
    for callers in [
        "## Callers\n### lib\n```\nmain calls run\n```",
        "## Callers\n### lib\n~~~\n## Callers\nmain calls run\n~~~",
        "```\n## Callers\n### lib\nmain calls run\n```",
    ] {
        assert_eq!(
            missing_review_sections(&report(callers)),
            vec![CALLERS],
            "{callers:?}"
        );
    }
    // A fenced unrelated heading does not end the section.
    assert_eq!(
        missing_review_sections(&report(
            "## Callers\n### lib\n```\n## Notes\n```\nmain calls run"
        )),
        NONE
    );
}

#[test]
fn absent_sections_are_still_missing() {
    assert_eq!(
        missing_review_sections("## Notes\n### lib\nbody\nVERDICT: APPROVE"),
        vec![CALLERS, SAFETY, FREQUENCY]
    );
}

#[test]
fn nested_review_part_has_no_missing_sections() {
    assert_eq!(missing_review_sections(NESTED_PART), NONE);
    let outcome = approve(NESTED_PART.into());
    assert_eq!(check_review_chunk(outcome.clone()).unwrap(), outcome);
}

#[test]
fn enforcement_keeps_nested_body_and_revises_heading_only() {
    let valid = approve(report("## Callers\n### `src/lib.rs`\n- main calls run"));
    assert_eq!(enforce_review_sections(valid.clone()), valid);
    assert_eq!(check_review_chunk(valid.clone()).unwrap(), valid);

    let empty = approve(report("## Callers\n### `src/lib.rs`"));
    let revised = ReviewOutcome {
        verdict: ReviewVerdict::Revise,
        comments: format!(
            "Review approval rejected by host: missing required section(s): ## Callers.\n\n{}",
            empty.comments
        ),
    };
    assert_eq!(enforce_review_sections(empty.clone()), revised);
    assert_eq!(check_review_chunk(empty).unwrap(), revised);

    // Complete sections do not make up for a missing or disagreeing verdict.
    let unlabelled = valid.comments.replace("\n\nVERDICT: APPROVE", "");
    assert!(check_review_chunk(approve(unlabelled)).is_err());
    let disagreeing = valid
        .comments
        .replace("VERDICT: APPROVE", "VERDICT: REQUEST CHANGES");
    assert!(check_review_chunk(approve(disagreeing)).is_err());
}
