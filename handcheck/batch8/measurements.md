# Batch 8 Live Check Measurements

## Check 1 — Register same repository twice in browser
- Hub count after 1st register (`batch8-first`): 1
- Hub count after 2nd register (`batch8-second`): 1 (same Hub kept, name preserved: `batch8-first`)
- 1440x900 overflow: scrollWidth=1440, innerWidth=1440
- 375x812 overflow: scrollWidth=375, innerWidth=375

## Check 2 — local_only gate with Claude Worker
- Refused `agy/claude-opus-5.5`: HTTP 409 — `{"code":"policy","message":"author model vendor: Anthropic; refused reviewer model vendors: Anthropic; insufficient heterogeneous reviewer seats"}`
- Accepted `agy/gemini-4-hydrogen-medium`: HTTP 200, policy=`local_only`, final status=`awaiting_human_approval`

## Check 3 — Revise limit 2 + signed 4-part escalation report
- Final gate status: `escalated`, `revise_rounds=2`
- Report: `generated_by=reviewer`, `author_model_vendor=google`, `author_model=gemini-4-hydrogen-medium`, options=2
- Route: `{"Hub":{"session_id":"s8a40c199"}}`
- Hub queued `source='host'` message verified containing all 4 headings: `## What Happened`, `## Why`, `## Options`, `## Recommendation`
