// Dialog flows that create durable records. Each one shows the exact data and saves only on explicit confirmation.
import { t } from '../i18n.js';
import type { Api } from '../api/client.js';
import type { CouncilLevel, MemoryKind, PlanningPreference, PrGateDefaultsDto, PrGateDto, PrGateKind, ReviewMode, RunDto, Vendor } from '../generated/proto.js';
import { S, activeRunDto, selectedSession, vendorLabel } from '../state/store.js';
import type { Actions } from '../state/store.js';
import { button, h } from './elements.js';
import { areaField, closeDialog, openDialog, segmented, selectField, textField } from './dialog.js';
import { icon } from './icons.js';

const KINDS: readonly MemoryKind[] = ['constraint', 'preference', 'pitfall', 'decision', 'codebase_fact'];
const lines = (v: string) => v.split(/[\n,]/).map(s => s.trim()).filter(Boolean);

function errorLine(): HTMLElement { const p = h('p', { class: 'field-hint', role: 'alert' }); p.style.color = 'var(--red)'; return p; }

export function rememberRule(api: Api, act: Actions, text: string, source: { message_id: number } | { run_id: string }): void {
  const session = S.selected;
  if (!session) return;
  const [titleL, title] = textField(t('flows.ruleTitle'), { value: text.split('\n')[0]?.slice(0, 64) || 'Project rule' });
  const [ruleL, rule] = areaField(t('flows.ruleText'), { value: text, rows: 5 });
  const [kindL, kind] = selectField(t('flows.kind'), KINDS, 'constraint', { constraint: t('flows.kindConstraint'), preference: t('flows.kindPreference'), pitfall: t('flows.kindPitfall'), decision: t('flows.kindDecision'), codebase_fact: t('flows.kindCodebaseFact') });
  const err = errorLine();
  const save = button([icon('check'), t('flows.confirmAndSave')], () => {
    const ruleTitle = title.value.trim(), c = rule.value.trim();
    if (!ruleTitle || !c) { err.textContent = t('flows.aTitleAndRuleTextAreRequired'); return; }
    save.disabled = true;
    void (async () => {
      const draft = await api.draftMemory(session, kind.value as MemoryKind, ruleTitle, c, source);
      await api.commitMemory(session, draft.id);
      closeDialog();
      act.tell(t('flows.verifiedRuleSaved'), 'info');
      act.setPanel('Memory');
      await act.refresh();
    })().catch(e => { save.disabled = false; err.textContent = e instanceof Error ? e.message : t('flows.theRuleWasNotSaved'); });
  }, 'btn-primary');
  openDialog(t('flows.rememberThisRule'), [
    h('p', { text: t('flows.checkTheWordingTheRuleIsDrafted') }),
    titleL, ruleL, kindL,
    h('p', { class: 'field-hint', text: t('flows.scopeThisProjectEarlierVersionsAreKept') }), err,
  ], { footer: [button(t('flows.cancel'), closeDialog, 'btn-ghost'), save] });
}

export function createTicket(api: Api, act: Actions, messageId: number, text: string): void {
  const session = S.selected;
  if (!session) return;
  const [titleL, title] = textField(t('flows.ticketTitle'), { value: text.split('\n')[0]?.slice(0, 80) ?? '' });
  const [goalL, goal] = areaField(t('flows.goal'), { value: text, rows: 3 });
  const [pathsL, paths] = areaField(t('flows.allowedPaths'), { placeholder: 'crates/polyclave-os/\ndocs/notes.md', rows: 2, hint: t('flows.onePerLineRelativeToTheRepository') });
  const [forbidL, forbid] = areaField(t('flows.forbiddenActions'), { placeholder: t('flows.pushToMain'), rows: 2, hint: t('flows.optionalOnePerLine') });
  const [critL, crit] = areaField(t('flows.acceptanceCriteria'), { placeholder: t('flows.cargoTestPasses'), rows: 2, hint: t('flows.optionalOnePerLine') });
  const [maxL, max] = textField(t('flows.runBudget'), { value: '4', type: 'text', hint: t('flows.runBudgetHint') });
  max.inputMode = 'numeric';
  const err = errorLine();
  const save = button([icon('ticket'), t('flows.createTicket')], () => {
    const allowed = lines(paths.value);
    const budget = Number.parseInt(max.value, 10);
    if (!title.value.trim() || !goal.value.trim()) { err.textContent = t('flows.aTitleAndGoalAreRequired'); return; }
    if (!allowed.length) { err.textContent = t('flows.listAtLeastOneAllowedPath'); return; }
    if (!Number.isInteger(budget) || budget < 1 || budget > 12) { err.textContent = t('flows.theRunBudgetMustBeAWhole'); return; }
    save.disabled = true;
    void api.createTicket(session, messageId, title.value.trim(), {
      goal: goal.value.trim(), allowed_paths: allowed, forbidden_actions: lines(forbid.value), acceptance_criteria: lines(crit.value),
    }, budget).then(async () => {
      closeDialog(); act.tell(t('flows.ticketCreated'), 'info'); act.setPanel('Topology'); await act.refresh();
    }).catch(e => { save.disabled = false; err.textContent = e instanceof Error ? e.message : t('flows.theTicketWasNotCreated'); });
  }, 'btn-primary');
  openDialog(t('flows.createTicket'), [
    h('p', { text: t('flows.aTicketRecordsAnExplicitMandateFrom') }),
    titleL, goalL, h('div', { class: 'grid-2' }, pathsL, forbidL), critL, maxL, err,
  ], { footer: [button(t('flows.cancel'), closeDialog, 'btn-ghost'), save] });
}

export function dispatchWorker(api: Api, act: Actions, ticketId: string | null): void {
  const s = selectedSession();
  if (!s) { act.tell(t('flows.chooseAProjectHubFirst')); return; }
  let vendor: Vendor = 'codex';
  const vendorSeg = segmented(t('flows.workerVendor'), ['codex', 'claude', 'agy', 'dsh', 'mcode'] as const, vendor, v => { vendor = v; }, { codex: vendorLabel('codex'), claude: vendorLabel('claude'), agy: vendorLabel('agy'), dsh: vendorLabel('dsh'), mcode: vendorLabel('mcode') });
  const [modelL, model] = textField(t('flows.model'), { placeholder: t('flows.vendorDefault'), hint: t('flows.leaveEmptyToUseTheVendorDefault'), mono: true });
  const [branchL, branch] = textField(t('flows.baseBranch'), { value: 'main', mono: true });
  const [instL, inst] = areaField(t('flows.instructions'), { rows: 6, placeholder: t('flows.describeTheChangeTheFilesInvolvedAnd') });
  const err = errorLine();
  const go = button([icon('bolt'), t('flows.dispatchWorker')], () => {
    if (!inst.value.trim()) { err.textContent = t('flows.instructionsAreRequired'); return; }
    if (!branch.value.trim()) { err.textContent = t('flows.aBaseBranchIsRequired'); return; }
    go.disabled = true;
    void api.dispatch({
      hub_session_id: s.id, request_id: crypto.randomUUID(), vendor, model: model.value.trim() || null, repo_cwd: s.repo_cwd,
      instructions: inst.value.trim(), base_branch: branch.value.trim(), ticket_id: ticketId,
    }).then(async run => {
      closeDialog(); act.tell(t('flows.workerDispatched', { id: run.id }), 'info'); await act.refresh(); act.openRun(run.id, true);
    }).catch(e => { go.disabled = false; err.textContent = e instanceof Error ? e.message : t('flows.theWorkerWasNotDispatched'); });
  }, 'btn-primary');
  openDialog(ticketId ? t('flows.dispatchTitle', { id: ticketId }) : t('flows.dispatchWorker'), [
    h('p', { text: t('flows.theHostPreparesAnIsolatedAttemptWorktree') }),
    h('div', { class: 'field-label' }, h('span', { text: t('flows.vendor') }), vendorSeg), h('div', { class: 'grid-2' }, modelL, branchL), instL, err,
  ], { footer: [button(t('flows.cancel'), closeDialog, 'btn-ghost'), go] });
}

export function startCouncilDialog(api: Api, act: Actions): void {
  const s = selectedSession();
  if (!s) { act.tell(t('flows.chooseAProjectHubFirst')); return; }
  let level: CouncilLevel = 'direction';
  let preference: PlanningPreference = 'balanced';
  const levelSeg = segmented(t('flows.councilLevel'), ['direction', 'detail'] as const, level, v => { level = v; }, { direction: t('flows.directionUserPicks'), detail: t('flows.detailAutoSelectsIfSafe') });
  const prefSeg = segmented(t('flows.planningPreference'), ['thorough', 'balanced', 'conservative'] as const, preference, v => { preference = v; }, { thorough: t('flows.thorough'), balanced: t('flows.balanced'), conservative: t('flows.conservative') });
  const [promptL, prompt] = areaField(t('flows.proposalPrompt'), { rows: 5, placeholder: t('flows.describeTheArchitecturalQuestionOrImplementationTrade') });
  const err = errorLine();
  const go = button([icon('bolt'), t('flows.startCouncil')], () => {
    const text = prompt.value.trim();
    if (!text) { err.textContent = t('flows.aPromptIsRequired'); return; }
    go.disabled = true;
    void api.startCouncil({ hub_session_id: s.id, repo_cwd: s.repo_cwd, level, preference, prompt: text }).then(async council => {
      closeDialog();
      S.activeCouncil = council.id;
      S.reviewView = 'council';
      act.setPanel('Review');
      act.tell(t('flows.councilStarted', { id: council.id }), 'info');
      await act.refresh();
    }).catch(e => { go.disabled = false; err.textContent = e instanceof Error ? e.message : t('flows.theCouncilCouldNotBeStarted'); });
  }, 'btn-primary');
  openDialog(t('flows.startBlindCouncil'), [
    h('p', { text: t('flows.enabledManagersProduceIndependentProposalsWithoutSeeing') }),
    h('div', { class: 'field-label' }, h('span', { text: t('flows.level') }), levelSeg),
    h('div', { class: 'field-label' }, h('span', { text: t('flows.preference') }), prefSeg),
    promptL, err,
  ], { footer: [button(t('flows.cancel'), closeDialog, 'btn-ghost'), go] });
}

export function registerProject(api: Api, act: Actions): void {
  const [nameL, name] = textField(t('flows.projectName'), { placeholder: 'polyclave' });
  const [pathL, path] = textField(t('flows.localRepositoryPath'), { placeholder: '~/Developer/project', mono: true, hint: t('flows.theDaemonResolvesAndChecksThePath') });
  const err = errorLine();
  const go = button([icon('plus'), t('flows.register')], () => {
    if (!name.value.trim() || !path.value.trim()) { err.textContent = t('flows.aNameAndAPathAreRequired'); return; }
    go.disabled = true;
    void api.register(name.value.trim(), path.value.trim()).then(async s => {
      closeDialog(); await act.refresh(); act.selectSession(s.id);
    }).catch(e => { go.disabled = false; err.textContent = e instanceof Error ? e.message : t('flows.theProjectWasNotRegistered'); });
  }, 'btn-primary');
  openDialog(t('flows.registerProject'), [nameL, pathL, err], { footer: [button(t('flows.cancel'), closeDialog, 'btn-ghost'), go] });
}

export function tokenDialog(act: Actions): void {
  const https = location.protocol === 'https:';
  // On the phone the pairing link is the only way in: the loopback capability
  // token is printed on the host's own machine and is useless here. A device
  // token can still be pasted if the link was consumed on another tab.
  const [tokL, tok] = textField(https ? t('flows.pairedDeviceToken') : t('flows.localDaemonToken'), {
    type: 'password', mono: true, autocomplete: 'off',
    hint: https ? t('flows.issuedWhenThePairingLinkWasOpened') : t('flows.printedByPolyclavedAtStartUpAfter'),
  });
  const err = errorLine();
  const go = button(https ? t('flows.reconnect') : t('flows.connect'), () => {
    const value = tok.value.trim();
    tok.value = '';
    if (!/^[0-9a-f]{32,64}$/i.test(value)) {
      err.textContent = https
        ? t('flows.openThePairingLinkAgainToGet')
        : t('flows.localDaemonAddressHint');
      return;
    }
    try {
      if (https) localStorage.setItem('pc-device', value); else sessionStorage.setItem('pc-session', value);
    } catch { act.tell(t('flows.storageIsUnavailable')); return; }
    location.reload();
  }, 'btn-primary');
  openDialog(https ? t('flows.reconnectThisDevice') : t('flows.connectToTheLocalDaemon'), [
    h('p', { text: https
      ? t('flows.deviceHint')
      : t('flows.openTheAddressPolyclavedPrintedOrPaste') }),
    tokL, err,
  ], { footer: [go] });
}

const GATE_KINDS: readonly PrGateKind[] = ['per_run', 'job_branch'];
const gateKindNames = (): Record<PrGateKind, string> => ({ per_run: t('gateKind.per_run'), job_branch: t('gateKind.job_branch') });

/** The gate's kind in words, or null when the host did not send a known one. */
export function gateKindLabel(gate: PrGateDto): string | null {
  return GATE_KINDS.includes(gate.kind) ? gateKindNames()[gate.kind] : null;
}

/** Tells a per-run publication from a job-branch merge; never guesses a missing kind. */
export function gateKindBadge(gate: PrGateDto): HTMLElement | null {
  const label = gateKindLabel(gate);
  return label ? h('span', { class: 'pill-tag gate-kind', 'data-gate-kind': gate.kind, title: t('gateKind.label'), text: label }) : null;
}

// `rerun` re-runs that gate (failed, escalated, scope violation or paused):
// the reviewer is chosen again here, because a re-run without one falls back
// to repository defaults that rarely hold a heterogeneous reviewer.
const prGateDefaultsLoading = new Map<string, object>();

export function openPrGateDialog(api: Api, act: Actions, run: RunDto, rerun?: PrGateDto): void {
  if (rerun) { showPrGateDialog(api, act, run, rerun); return; }
  if (prGateDefaultsLoading.has(run.id)) return;
  const request = {};
  prGateDefaultsLoading.set(run.id, request);
  const timeout = setTimeout(() => {
    if (prGateDefaultsLoading.get(run.id) === request) prGateDefaultsLoading.delete(run.id);
  }, 15_000);
  const finish = (defaults?: PrGateDefaultsDto) => {
    if (prGateDefaultsLoading.get(run.id) !== request) return;
    clearTimeout(timeout);
    prGateDefaultsLoading.delete(run.id);
    if ((document.getElementById('modal') as HTMLDialogElement).open || activeRunDto()?.id !== run.id) return;
    showPrGateDialog(api, act, run, undefined, defaults);
  };
  void api.prGateDefaults(run.id).then(
    defaults => finish(defaults),
    () => finish(),
  );
}

function showPrGateDialog(api: Api, act: Actions, run: RunDto, rerun?: PrGateDto, defaults?: PrGateDefaultsDto): void {
  const defaultReviewer: Vendor = run.vendor === 'claude' ? 'codex' : 'claude';
  const preset = S.rolePresets.find(p => p.role === 'reviewer');
  let selectedMode: ReviewMode = defaults?.review_mode ?? S.reviewPolicy.mode ?? 'daily_heterogeneous';
  let reviewerVendor: Vendor = defaults?.reviewer.vendor ?? preset?.vendor ?? defaultReviewer;
  let reviewerEffort: string = defaults ? (defaults.reviewer.reasoning_effort ?? 'default') : (preset?.reasoning_effort ?? 'default');
  let modelEdited = false;
  const policy = defaults?.scm_policy ?? rerun?.scm_policy;
  const mergerLogin = defaults?.merger_login ?? rerun?.merger_login;
  const localOnly = policy === 'local_only';
  const [slugL, slug] = textField(t(localOnly ? 'flows.localResultBranch' : 'flows.gitHubRepositoryOwnerRepo'), { placeholder: 'owner/repo', value: defaults?.repo_slug ?? rerun?.repo_slug, mono: true, hint: defaults && defaults.scm_policy !== 'local_only' && defaults.repo_slug === null ? t('flows.githubOriginMissing') : undefined });
  slug.readOnly = localOnly;
  if (localOnly) slug.classList.add('field--readonly');
  const [branchL, branch] = textField(t('flows.pRBranch'), { value: defaults?.branch ?? rerun?.branch ?? 'polyclave/' + run.id, mono: true });
  // Auto sends no kind, so the host keeps choosing it as before.
  let selectedKind: 'auto' | PrGateKind = 'auto';
  let branchEdited = false;
  branch.addEventListener('input', () => { branchEdited = true; });
  const suggestedBranch = branch.value;
  const rerunKind = rerun ? gateKindLabel(rerun) : null;
  const kindHint = h('p', { class: 'field-hint', 'data-gate-kind-hint': '' });
  const syncKindUi = () => {
    // The host refuses a per-run gate on a lead/ branch, so an untouched
    // job-branch suggestion moves to the Run's own branch, and back.
    if (!rerun && !branchEdited) {
      branch.value = selectedKind === 'per_run' && suggestedBranch.startsWith('lead/') ? 'polyclave/' + run.id : suggestedBranch;
    }
    kindHint.textContent = rerunKind ? t('gateKind.hintRerun', { kind: rerunKind })
      : t(selectedKind === 'per_run' ? 'gateKind.hintPerRun' : selectedKind === 'job_branch' ? 'gateKind.hintJobBranch' : 'gateKind.hintAuto');
  };
  const kindSeg = segmented(
    t('gateKind.label'),
    ['auto', ...GATE_KINDS] as const,
    selectedKind,
    v => { selectedKind = v; syncKindUi(); },
    { auto: t('gateKind.auto'), ...gateKindNames() },
  );
  syncKindUi();
  const [titleL, title] = textField(t('flows.pRTitle'), { value: defaults?.pr_title ?? (run.instructions.split('\n')[0] || 'Polyclave ' + run.id).slice(0, 80) });
  const [modelL, model] = textField(t('flows.reviewerModel'), { value: defaults?.reviewer.model ?? preset?.model ?? (reviewerVendor === 'claude' ? 'claude-sonnet-4-6' : 'default'), mono: true });
  model.addEventListener('input', () => { modelEdited = true; });
  const revSeg = segmented(
    t('flows.reviewerVendor'),
    ['codex', 'claude', 'agy', 'dsh', 'mcode'] as const,
    reviewerVendor,
    v => {
      reviewerVendor = v;
      if (!modelEdited) model.value = v === 'claude' ? 'claude-sonnet-4-6' : 'default';
    },
    { codex: vendorLabel('codex'), claude: vendorLabel('claude'), agy: vendorLabel('agy'), dsh: vendorLabel('dsh'), mcode: vendorLabel('mcode') },
  );
  const effortSeg = segmented(
    t('flows.reviewerReasoningEffort'),
    ['default', 'low', 'medium', 'high', 'xhigh', 'max'] as const,
    reviewerEffort as 'default' | 'low' | 'medium' | 'high' | 'xhigh' | 'max',
    v => { reviewerEffort = v; },
    { default: t('flows.default'), low: t('flows.low'), medium: t('flows.med'), high: t('flows.high'), xhigh: t('flows.xHigh'), max: t('flows.max') },
  );
  const reviewerWrap = h('div', { style: 'display:grid;gap:10px;min-width:0' },
    h('div', { class: 'field-label' }, h('span', { text: t('flows.reviewerVendor') }), revSeg),
    modelL,
    h('div', { class: 'field-label' }, h('span', { text: t('flows.reviewerReasoningEffort') }), effortSeg),
  );
  const seatsSummary = h('p', { class: 'field-hint' });
  const syncModeUi = () => {
    const isOff = selectedMode === 'off';
    const usesConfiguredBlindSeats =
      (selectedMode === 'token_saver_blind' || selectedMode === 'milestone_cross_review') &&
      S.reviewPolicy.blind_seats.length > 0;
    reviewerWrap.style.display = isOff || usesConfiguredBlindSeats ? 'none' : 'grid';
    if (isOff) {
      seatsSummary.textContent = t('flows.aIReviewIsOffForThisPR');
      seatsSummary.style.display = 'block';
    } else if (usesConfiguredBlindSeats) {
      seatsSummary.textContent = t('flows.seatsSummary', { count: S.reviewPolicy.blind_seats.length, seats: S.reviewPolicy.blind_seats.map(s => s.vendor + (s.model ? '/' + s.model : '') + (s.reasoning_effort ? ' (' + s.reasoning_effort + ')' : '')).join(', ') });
      seatsSummary.style.display = 'block';
    } else {
      seatsSummary.style.display = 'none';
    }
  };
  const modeSeg = segmented(
    t('flows.reviewMode'),
    ['off', 'daily_heterogeneous', 'token_saver_blind', 'milestone_cross_review'] as const,
    selectedMode,
    v => { selectedMode = v; syncModeUi(); },
    { off: t('flows.off'), daily_heterogeneous: t('flows.daily'), token_saver_blind: t('flows.blind'), milestone_cross_review: t('flows.milestone') },
  );
  syncModeUi();
  const err = errorLine();
  const go = button([icon('review'), rerun ? t('flows.runPRGate') : t('flows.openPRGate')], () => {
    const repoSlug = slug.value.trim();
    if (!localOnly && !/^[^/\s]+\/[^/\s]+$/.test(repoSlug)) { err.textContent = t('flows.enterRepositoryAsOwnerRepo'); return; }
    go.disabled = true;
    const usesConfiguredBlindSeats =
      (selectedMode === 'token_saver_blind' || selectedMode === 'milestone_cross_review') &&
      S.reviewPolicy.blind_seats.length > 0;
    const payload: Record<string, unknown> = {
      ...(!localOnly ? { repo_slug: repoSlug } : {}),
      branch: branch.value.trim() || undefined,
      pr_title: title.value.trim() || undefined,
      review_mode: selectedMode,
      hub_session_id: run.hub_session_id,
      ...(selectedKind !== 'auto' ? { kind: selectedKind } : {}),
    };
    if (selectedMode !== 'off' && !usesConfiguredBlindSeats) {
      payload.reviewers = [{
        vendor: reviewerVendor,
        model: model.value.trim() || 'default',
        ...(reviewerEffort !== 'default' ? { reasoning_effort: reviewerEffort } : {}),
      }];
    }
    void api.runPrGate(rerun?.id ?? run.id, payload).then(async gate => {
      closeDialog();
      S.activePrGate = gate.id;
      S.reviewView = 'pr_gates';
      act.setPanel('Review');
      act.tell(t('flows.gateStarted', { id: gate.id }), 'info');
      await act.refresh();
    }).catch(e => { go.disabled = false; err.textContent = e instanceof Error ? e.message : t('flows.pRGateCouldNotBeStarted'); });
  }, 'btn-primary');
  openDialog(rerun ? t('flows.runGateTitle', { id: rerun.id }) : t('flows.openGateTitle', { id: run.id }), [
    h('p', { text: t('flows.gateHint', { sha: String(run.result_sha?.slice(0, 7)) }) }),
    ...(policy ? [h('p', { class: 'field-hint', text: policy === 'local_only' ? t('flows.mergeLocal') : policy === 'designated_merger' ? t('flows.mergeDesignated', { login: mergerLogin ?? '' }) : t(policy === 'strict' ? 'flows.mergeSecond' : 'flows.mergeSingle') })] : []),
    h('div', { class: 'field-label' }, h('span', { text: t('flows.reviewMode') }), modeSeg),
    seatsSummary,
    h('div', { class: 'field-label' }, h('span', { text: t('gateKind.label') }), kindSeg), kindHint,
    slugL, h('div', { class: 'grid-2' }, branchL, titleL),
    reviewerWrap, err,
  ], { footer: [button(t('flows.cancel'), closeDialog, 'btn-ghost'), go] });
}
