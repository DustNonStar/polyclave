// Approval evidence: three separate judgments about one SHA, so the user knows
// exactly what an Accept covers.
//   1. Delivery (R1): the host's own check, read from Run classification.
//   2. Tests for this exact SHA: only rows recorded for that SHA. Only a CI (or
//      future host-run) result for the Run's verified `result_sha` may turn green;
//      the Worker's claim is always labelled as a claim.
//   3. Request satisfied: always the user's judgment; the Worker's text is shown
//      as its claim, never as a check.
import type { RunDto, RunEvidenceDto, TestResultDto } from '../generated/proto.js';
import { t } from '../i18n.js';
import { h, short } from './elements.js';

export type EvidenceTone = 'done' | 'review' | 'fail' | 'none';
export interface EvidenceRow {
  key: 'delivery' | 'tests' | 'decision';
  label: string;
  state: string;
  tone: EvidenceTone;
  facts: string[];
  source: string;
}
export interface ApprovalEvidence { sha: string | null; summary: string; rows: EvidenceRow[] }

/** The marker row `scm_observer` writes for a partial check-run list. */
const INCOMPLETE_CHECKS_NAME = 'polyclave/check-runs';

/** `classify.rs` sets this detail when a writer may still reach the old Attempt. */
const WRITER_DETAIL = 'a writer may still have access to the old Attempt';

function delivery(r: RunDto, ev: RunEvidenceDto | null, sha: string | null): [EvidenceRow, string] {
  const source = t('evidence.deliverySource');
  const receipt = ev?.receipt_sha ?? null;
  const facts = [
    t('evidence.receipt', { receipt: receipt ? short(receipt) : t('evidence.noneSubmitted'), tip: r.observed_sha ? short(r.observed_sha) : t('evidence.noBranch') }),
  ];
  if (r.status === 'pending' || r.status === 'running') {
    return [{ key: 'delivery', label: t('evidence.deliveryLabel'), state: t('evidence.notChecked'), tone: 'none', facts: [t('evidence.hostChecks')], source }, t('evidence.commitUnchecked')];
  }
  if (r.status === 'done' && r.result_source === 'agent' && r.result_sha) {
    return [{
      key: 'delivery', label: t('evidence.deliveryLabel'), state: t('evidence.verified'), tone: 'done',
      facts: [t('evidence.deliveryVerified', { receipt: short(receipt ?? r.result_sha), tip: short(r.result_sha), base: short(r.base_sha), id: r.id })],
      source,
    }, t('evidence.commitVerified')];
  }
  if (r.status === 'done' && r.result_source === 'user') {
    return [{
      key: 'delivery', label: t('evidence.deliveryLabel'), state: t('evidence.notVerified'), tone: 'fail',
      facts: [t('evidence.deliveryManual', { sha: short(r.result_sha) }), ...facts], source,
    }, t('evidence.commitNotVerified')];
  }
  if (r.detail === WRITER_DETAIL) {
    return [{ key: 'delivery', label: t('evidence.deliveryLabel'), state: t('evidence.needsReview'), tone: 'review', facts: [t('evidence.reason', { reason: r.detail }), ...facts], source }, t('evidence.commitNeedsReview')];
  }
  const reason = r.detail ?? (sha ? t('evidence.noReason') : t('evidence.noCommitDelivered'));
  return [{ key: 'delivery', label: t('evidence.deliveryLabel'), state: t('evidence.notVerified'), tone: 'fail', facts: [t('evidence.reason', { reason }), ...facts], source }, t('evidence.commitNotVerified')];
}

function statusWord(status: string): string {
  if (status === 'passed') return t('evidence.statusPassed');
  if (status === 'failed') return t('evidence.statusFailed');
  if (status === 'pending') return t('evidence.statusPending');
  return status;
}
function checkName(): string { return t('evidence.check'); }

function sourceName(row: TestResultDto): string {
  return row.source === 'ci' ? 'CI' : row.source === 'host_run' ? t('evidence.hostRun') : t('evidence.workerClaim');
}

function clip(text: string, max: number): string {
  const trimmed = text.trim();
  return trimmed.length > max ? trimmed.slice(0, max) + '…' : trimmed;
}

function tests(r: RunDto, ev: RunEvidenceDto | null, sha: string | null): [EvidenceRow, string] {
  const label = t('evidence.testsLabel');
  const target = ev?.test_sha ?? sha;
  // Only rows recorded for the SHA this card is about; an older commit's result
  // can never be borrowed, because the comparison is exact.
  const rows = (ev?.test_results ?? []).filter(t => target !== null && t.sha === target);
  const checks = rows.filter(t => t.source === 'ci' || t.source === 'host_run');
  const claims = rows.filter(t => t.source === 'worker_claim');
  const claimFacts = claims.map(c => t('evidence.claimFact', { claim: clip(c.summary, 300), status: statusWord(c.status) }));

  if (rows.length === 0) {
    const fact = target ? t('evidence.noTestFor', { sha: short(target) }) : t('evidence.noCommitToTest');
    return [{
      key: 'tests', label, state: t('evidence.noResult'), tone: 'none', facts: [fact],
      source: t('evidence.testsSourceEmpty'),
    }, target ? t('evidence.noTestTail', { sha: short(target) }) : t('evidence.noCommitTail')];
  }

  if (checks.length === 0) {
    // The Worker's own claim only: never green, whatever it says.
    return [{
      key: 'tests', label, state: t('evidence.workerClaim'), tone: 'review',
      facts: [
        ...claimFacts,
        t('evidence.noHostCheck', { sha: short(target ?? '') }),
      ],
      source: t('evidence.claimSource'),
    }, t('evidence.claimOnly', { sha: short(target ?? '') })];
  }

  const failed = checks.filter(t => t.status === 'failed');
  const pending = checks.filter(t => t.status === 'pending');
  // Green needs the host's own verification of exactly this SHA, not just a
  // matching `result_sha`: a hand accept (`result_source='user'`) sets that
  // field without an R1 receipt, so it can never turn this row green.
  const r1Verified = r.result_source === 'agent';
  const verified = r1Verified && target !== null && r.result_sha === target;
  const state = failed.length ? t('evidence.failed') : pending.length ? t('evidence.running') : verified ? t('evidence.passed') : t('evidence.referenceOnly');
  const tone: EvidenceTone = failed.length ? 'fail' : pending.length ? 'review' : verified ? 'done' : 'review';
  const facts = checks.map(result =>
    t('evidence.checkFact', { source: sourceName(result), name: result.name || checkName(), status: statusWord(result.status), sha: short(result.sha) }));
  if (!verified && !failed.length) {
    facts.push(target !== null && r.result_sha === target && !r1Verified
      ? t('evidence.manualTests', { sha: short(target) })
      : t('evidence.reference', { sha: short(target ?? ''), suffix: r.result_sha ? t('evidence.verifiedOther', { sha: short(r.result_sha) }) : t('evidence.nothingVerified') }));
  }
  // The host writes this marker when it could not read every check run for the
  // commit. It is a pending CI row, so the set can never look complete.
  if (checks.some(t => t.source === 'ci' && t.name === INCOMPLETE_CHECKS_NAME)) {
    facts.push(t('evidence.incomplete'));
  }
  const claim0 = claims[0];
  if (claim0) {
    facts.push(t('evidence.alsoReports', { claim: clip(claim0.summary, 300), status: statusWord(claim0.status) }));
  }
  const tail = failed.length ? t('evidence.testsFailed', { sha: short(target ?? '') })
    : pending.length ? t('evidence.testsRunning', { sha: short(target ?? '') })
    : verified ? t('evidence.testsPassed', { sha: short(target ?? '') })
    : t('evidence.testsRecorded', { sha: short(target ?? '') });
  return [{
    key: 'tests', label, state, tone, facts,
    source: t('evidence.testsSource'),
  }, tail];
}

function decision(r: RunDto, ev: RunEvidenceDto | null, sha: string | null): [EvidenceRow, string] {
  const raw = ev?.worker_claim?.trim();
  const claim = raw && raw.length > 600 ? raw.slice(0, 600) + '…' : raw;
  const submitted = ev?.receipt_tests?.trim();
  const notDone = ev?.receipt_not_done?.trim();
  const facts = [
    claim ? t('evidence.decisionClaim', { claim }) : t('evidence.noProgress', { attempt: ev?.attempt_no ?? r.current_attempt }),
    submitted
      ? t('evidence.submittedTests', { status: ev?.receipt_tests_status ? t('evidence.statusSuffix', { status: statusWord(ev.receipt_tests_status) }) : '', tests: clip(submitted, 400) })
      : t('evidence.noSummary'),
    notDone
      ? t('evidence.notDone', { items: clip(notDone, 400) })
      : t('evidence.noUnfinished'),
  ];
  let tail: string;
  if (r.status === 'needs_review' || r.status === 'interrupted') tail = sha ? t('evidence.waitingDecision') : t('evidence.nothingAccept');
  else if (r.status === 'pending' || r.status === 'running') tail = t('evidence.workerRunning');
  else if (r.status === 'done' && r.resolution === 'accept') { tail = t('evidence.youAccepted', { sha: short(r.result_sha) }); facts.unshift(t('evidence.youAcceptedFact', { sha: short(r.result_sha) })); }
  else if (r.status === 'failed') tail = t('evidence.closedFailed');
  else tail = t('evidence.notJudged');
  return [{
    key: 'decision', label: t('evidence.requestSatisfied'), state: t('evidence.yourDecision'), tone: 'review', facts,
    source: t('evidence.decisionSource'),
  }, tail];
}

export function approvalEvidence(r: RunDto, ev: RunEvidenceDto | null | undefined): ApprovalEvidence {
  const sha = r.observed_sha ?? r.result_sha;
  const e = ev ?? null;
  const [d, ds] = delivery(r, e, sha);
  const [t, ts] = tests(r, e, sha);
  const [u, us] = decision(r, e, sha);
  const summary = ds.charAt(0).toUpperCase() + ds.slice(1) + ' · ' + ts + ' · ' + us;
  return { sha, summary, rows: [d, t, u] };
}

export function evidenceCard(ev: ApprovalEvidence): HTMLElement {
  const card = h('section', { class: 'card evidence', 'aria-label': t('evidence.approvalEvidence') },
    h('p', { class: 'evidence-summary', 'data-evidence-summary': '', text: ev.summary }));
  const list = h('dl', { class: 'evidence-rows' });
  for (const row of ev.rows) {
    list.append(h('div', { class: 'evidence-row', 'data-evidence': row.key, 'data-tone': row.tone },
      h('dt', {},
        h('span', { class: 'evidence-label', text: row.label }),
        h('span', { class: 'pill-tag', 'data-tone': row.tone === 'none' ? undefined : row.tone, text: row.state })),
      h('dd', {},
        ...row.facts.map(f => h('p', { class: 'evidence-fact', text: f })),
        h('p', { class: 'evidence-source', text: row.source }))));
  }
  card.append(list);
  return card;
}
