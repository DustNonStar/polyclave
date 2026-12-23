// Right inspector: Topology DAG, Review decisions, read-only Files and verified Memory.
import type { Api, Decision, RunDetail } from '../api/client.js';
import type { CouncilDto, PrGateDiffDto, PrGateDto, RunDto } from '../generated/proto.js';
import {
  S, activeRunDto, attentionPrGates, awaitingCouncils, needsReview, runLabel, runTone,
  selectedSession, totalNeedsCount, vendorLabel, visibleRuns,
} from '../state/store.js';
import type { Actions, Panel, ReviewView } from '../state/store.js';
import { withFocusPreserved } from '../state/focus.js';
import { button, byId, h, short, svgEl } from './elements.js';
import { icon } from './icons.js';
import type { IconName } from './icons.js';
import { dispatchWorker, gateKindBadge, gateKindLabel, openPrGateDialog, rememberRule, startCouncilDialog } from './flows.js';
import { areaField } from './dialog.js';
import { approvalEvidence, evidenceCard } from './evidence.js';
import { t } from '../i18n.js';
import { runCard } from './chat.js';

function displayStatus(value: string): string {
  switch (value) {
    case 'active': return t('inspector.status.active');
    case 'proposed': return t('inspector.status.proposed');
    case 'running': return t('inspector.status.running');
    case 'awaiting_user': return t('inspector.status.awaiting_user');
    case 'decided': return t('inspector.status.decided');
    case 'failed': return t('inspector.status.failed');
    case 'reviewing': return t('inspector.status.reviewing');
    case 'awaiting_merger': return t('inspector.status.awaiting_merger');
    case 'awaiting_human_approval': return t('inspector.status.awaiting_human_approval');
    case 'scope_violation': return t('inspector.status.scope_violation');
    case 'revise_requested': return t('inspector.status.revise_requested');
    case 'escalated': return t('inspector.status.escalated');
    case 'paused': return t('inspector.status.paused');
    case 'approved': return t('inspector.status.approved');
    case 'auto_merge_armed': return t('inspector.status.auto_merge_armed');
    case 'merged': return t('inspector.status.merged');
    case 'verified': return t('inspector.status.verified');
    case 'candidate': return t('inspector.status.candidate');
    case 'archived': return t('inspector.status.archived');
    case 'all': return t('inspector.status.all');
    case 'pending': return t('inspector.status.pending');
    case 'passed': return t('inspector.status.passed');
    case 'skipped': return t('inspector.status.skipped');
    case 'blocked_on_user': return t('inspector.status.blocked_on_user');
    case 'done': return t('inspector.status.done');
    case 'cancelled': return t('inspector.status.cancelled');
    case 'superseded': return t('inspector.status.superseded');
    case 'global': return t('inspector.status.global');
    case 'project': return t('inspector.status.project');
    case 'run': return t('inspector.status.run');
    case 'decision': return t('inspector.status.decision');
    case 'constraint': return t('inspector.status.constraint');
    case 'progress': return t('inspector.status.progress');
    case 'codebase_fact': return t('inspector.status.codebase_fact');
    case 'pitfall': return t('inspector.status.pitfall');
    case 'preference': return t('inspector.status.preference');
    case 'receipt': return t('inspector.status.receipt');
    case 'direction': return t('inspector.status.direction');
    case 'detail': return t('inspector.status.detail');
    case 'approve': return t('inspector.status.approve');
    case 'revise': return t('inspector.status.revise');
    default: return value.replaceAll('_', ' ');
  }
}

const PANELS: readonly [Panel, IconName][] = [['Topology', 'topology'], ['Review', 'review'], ['Files', 'file'], ['Memory', 'memory']];
let closingTicketId: string | null = null;
let closingTicketPending: string | null = null;

export function renderTabs(act: Actions): void {
  const tabs = byId('inspect-tabs');
  if (!tabs.childElementCount) {
    PANELS.forEach(([name], i) => {
      const b = button(name, () => act.setPanel(name), 'tab', { role: 'tab', id: 'tab-' + name.toLowerCase(), 'aria-controls': 'inspect' });
      b.addEventListener('keydown', e => {
        const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
        if (!step) return;
        const next = PANELS[(i + step + PANELS.length) % PANELS.length];
        if (next) { act.setPanel(next[0]); document.getElementById('tab-' + next[0].toLowerCase())?.focus(); }
      });
      tabs.append(b);
    });
  }
  const waiting = totalNeedsCount();
  for (const [name] of PANELS) {
    const b = byId('tab-' + name.toLowerCase());
    const on = name === S.panel;
    b.setAttribute('aria-selected', String(on)); b.tabIndex = on ? 0 : -1;
    const label = name === 'Topology' ? t('inspector.topology') : name === 'Review' ? t('inspector.review') : name === 'Files' ? t('inspector.files') : t('inspector.memory');
    b.replaceChildren(document.createTextNode(label));
    if (name === 'Review' && waiting) b.append(h('span', { class: 'badge', text: String(waiting), 'aria-label': t('inspector.waiting', { count: waiting }) }));
  }
}

export async function renderInspector(api: Api, act: Actions): Promise<void> {
  renderTabs(act);
  const which = S.panel;
  if (which !== 'Topology') closingTicketId = null;
  const panel = byId('inspect');
  panel.setAttribute('aria-labelledby', 'tab-' + which.toLowerCase());
  let nodes: Node[];
  if (which === 'Topology') nodes = topology(api, act);
  else if (which === 'Review') nodes = await review(api, act);
  else if (which === 'Files') nodes = files(api, act);
  else nodes = memory(api, act);
  if (S.panel !== which) return;
  withFocusPreserved(panel, () => panel.replaceChildren(...nodes));
  if (which === 'Topology') layoutTopology();
}

/* ---------- Topology ---------- */
function topology(api: Api, act: Actions): Node[] {
  const s = selectedSession();
  if (closingTicketId && (S.global || !s || !S.tickets.slice().filter(ticket => ticket.hub === s.id).slice(-6).some(ticket =>
    ticket.id === closingTicketId && ticket.status !== 'done' && ticket.status !== 'cancelled' &&
    !S.runs.some(r => r.ticket_id === ticket.id && (r.status === 'pending' || r.status === 'running'))))) closingTicketId = null;
  const runs = visibleRuns().slice(-8);
  const head = h('header', { class: 'panel-head' },
    h('h2', { text: S.global ? t('inspector.networkAll') : t('inspector.network') }),
    h('small', { text: t(runs.length === 1 ? 'inspector.workerSingle' : 'inspector.workers', { count: runs.length }) }));
  const topo = h('div', { class: 'topo', id: 'topo' });
  const wires = svgEl('svg', { class: 'topo-wires', id: 'topo-wires', 'aria-hidden': 'true' });
  topo.append(wires);
  const hub = h('button', { type: 'button', class: 'topo-node hub', 'data-node': 'hub', 'data-focus-key': 'topo-hub', onclick: () => act.setPane('chat') },
    h('div', { class: 'n-top' }, h('span', { class: 'vendor-tag', text: S.global ? t('inspector.global') : t('inspector.hub') }), h('span', { class: 'model', text: s ? (s.profile_id === 'builtin-hub' ? t('inspector.local') : s.provider_model) : '' })),
    h('div', { class: 'n-title', text: S.global ? t('inspector.globalHub') : s?.name ?? t('inspector.noProject') }),
    h('div', { class: 'n-foot' }, h('span', { class: 'dot ' + (s && S.live.has(s.id) ? 'dot--think pulse' : 'dot--idle') }), h('span', { text: s && S.live.has(s.id) ? t('inspector.thinking') : t('inspector.coordinating') })));
  topo.append(hub);
  for (const r of runs) {
    const tone = runTone(r.status);
    const pct = r.status === 'done' ? 100 : Math.round(100 * Math.min(1, r.current_attempt / Math.max(1, r.max_attempts)));
    topo.append(h('button', {
      type: 'button', class: 'topo-node', 'data-node': r.id, 'data-tone': tone, 'aria-pressed': String(r.id === S.activeRun), 'data-focus-key': 'topo-' + r.id,
      onclick: () => act.openRun(r.id, true), title: r.instructions.slice(0, 240),
    },
    h('div', { class: 'n-top' }, h('span', { class: 'vendor-tag', 'data-vendor': r.vendor, text: vendorLabel(r.vendor) }), h('span', { class: 'model', text: r.model ?? t('inspector.defaultModel') })),
    h('div', { class: 'n-title', text: r.instructions.split('\n')[0] || r.id }),
    h('div', { class: 'n-foot' }, h('span', { text: runLabel(r.status) }), h('span', { class: 'progress', 'data-tone': tone, style: '--value:' + pct + '%' }, h('i')), h('span', { text: r.current_attempt + '/' + r.max_attempts }))));
  }
  if (!runs.length) topo.append(h('p', { class: 'topo-empty', text: t('inspector.noWorkerRuns') }));

  const nodes: Node[] = [head, topo];
  if (!S.global && s) {
    const cards = visibleRuns().map(r => {
      const card = runCard(act, r, { compact: true });
      card.id = 'session-run-' + r.id;
      return card;
    });
    nodes.push(h('section', { class: 'session-runs' }, ...cards));
  }
  if (!S.global && s) {
    const tickets = S.tickets.filter(t => t.hub === s.id);
    const list = h('div', { class: 'ticket-list' });
    for (const ticket of tickets.slice(-6).reverse()) {
      const open = ticket.status !== 'done' && ticket.status !== 'cancelled';
      const closeSlot = h('div');
      const close = button(t('inspector.closeTicket'), () => {
        closingTicketId = ticket.id;
        void renderInspector(api, act).then(() => document.querySelector<HTMLElement>('[data-focus-key="close-done-' + ticket.id + '"]')?.focus());
      }, 'btn-ghost', { 'data-focus-key': 'close-' + ticket.id });
      if (open && !S.runs.some(r => r.ticket_id === ticket.id && (r.status === 'pending' || r.status === 'running'))) {
        const restore = () => {
          closingTicketId = null;
          void renderInspector(api, act).then(() => document.querySelector<HTMLElement>('[data-focus-key="close-' + ticket.id + '"]')?.focus());
        };
        const run = (status: 'done' | 'cancelled') => {
          closingTicketPending = ticket.id;
          done.disabled = true; cancelTicket.disabled = true; back.disabled = true;
          void api.closeTicket(ticket.id, status).then(() => {
            if (closingTicketId === ticket.id) closingTicketId = null;
            closingTicketPending = null;
            return act.refresh();
          }).catch(e => { closingTicketPending = null; act.problem(e); if (closingTicketId === ticket.id) restore(); });
        };
        const disabled = closingTicketPending === ticket.id;
        const done = button(t('inspector.closeDone'), () => run('done'), 'btn-primary', { 'data-focus-key': 'close-done-' + ticket.id, disabled });
        const cancelTicket = button(t('inspector.cancelTicket'), () => run('cancelled'), 'btn-ghost', { 'data-focus-key': 'close-cancel-ticket-' + ticket.id, disabled });
        const back = button(t('flows.cancel'), restore, 'btn-ghost', { 'data-focus-key': 'close-back-' + ticket.id, disabled });
        const row = h('div', { class: 'actions', role: 'group', 'aria-label': t('inspector.closeTicket') }, done, cancelTicket, back);
        row.addEventListener('keydown', e => { if (e.key === 'Escape' && !back.disabled) restore(); });
        closeSlot.append(closingTicketId === ticket.id ? row : close);
      }
      list.append(h('div', { class: 'ticket-row' },
        icon('ticket', 'ic--sm'), h('span', { class: 'id', text: ticket.id }),
        h('span', { class: 'grow ellipsis', text: t('inspector.ticketRuns', { status: displayStatus(ticket.status), used: ticket.used, limit: ticket.limit }) }),
        open && ticket.used < ticket.limit ? button(t('inspector.dispatch'), () => dispatchWorker(api, act, ticket.id), undefined, { 'data-focus-key': 'disp-' + ticket.id }) : null, closeSlot));
    }
    nodes.push(h('header', { class: 'panel-head' }, h('h2', { text: t('inspector.tickets') }),
      button([icon('bolt', 'ic--sm'), t('inspector.dispatchWorker')], () => dispatchWorker(api, act, null), 'btn-ghost', { 'data-focus-key': 'disp-free' })));
    nodes.push(tickets.length ? list : h('p', { class: 'empty', text: t('inspector.noTickets') }));
  }
  const waiting = runs.find(r => r.status === 'needs_review');
  if (waiting) {
    const sha = waiting.observed_sha ?? waiting.result_sha;
    nodes.push(h('article', { class: 'card', 'data-tone': 'review' },
      h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: t('inspector.waitingDecision', { id: waiting.id }) }), h('span', { class: 'vendor-tag', 'data-vendor': waiting.vendor, text: waiting.vendor })),
      h('p', { class: 'card-sub', text: sha ? t('inspector.verificationResult', { detail: waiting.detail ?? t('inspector.verificationFinished'), sha: short(sha) }) : (waiting.detail ?? t('inspector.verificationFinished')) }),
      h('div', { class: 'actions' }, button([icon('review', 'ic--sm'), t('inspector.openReview')], () => act.openRun(waiting.id, true), 'btn-primary', { 'data-focus-key': 'quick-review' }))));
  }
  return nodes;
}

let observer: ResizeObserver | null = null;
export function layoutTopology(): void {
  const topo = document.getElementById('topo');
  if (!topo) return;
  if (!observer) observer = new ResizeObserver(() => layoutTopology());
  observer.disconnect(); observer.observe(topo.parentElement ?? topo);
  const W = topo.clientWidth || 380;
  const pad = 12, gap = 12;
  const hub = topo.querySelector<HTMLElement>('[data-node="hub"]');
  const workers = [...topo.querySelectorAll<HTMLElement>('.topo-node:not(.hub)')];
  const hubW = Math.min(240, W - pad * 2), hubH = 78;
  const hx = (W - hubW) / 2, hy = pad;
  if (hub) Object.assign(hub.style, { left: hx + 'px', top: hy + 'px', width: hubW + 'px', height: hubH + 'px' });
  const cols = W >= 330 ? 2 : 1;
  const nodeW = (W - pad * 2 - gap * (cols - 1)) / cols, nodeH = 92, rowGap = 40;
  const top0 = hy + hubH + 46;
  const wires = topo.querySelector('#topo-wires');
  wires?.replaceChildren();
  const startX = W / 2, startY = hy + hubH;
  workers.forEach((n, i) => {
    const col = i % cols, row = Math.floor(i / cols);
    // Centre a lone last node.
    const lone = cols === 2 && i === workers.length - 1 && workers.length % 2 === 1;
    const x = lone ? (W - nodeW) / 2 : pad + col * (nodeW + gap);
    const y = top0 + row * (nodeH + rowGap);
    Object.assign(n.style, { left: x + 'px', top: y + 'px', width: nodeW + 'px', height: nodeH + 'px' });
    if (wires) {
      const ex = x + nodeW / 2, ey = y;
      // First row: a direct Bézier. Lower rows drop down the centre trunk between columns, then curve in.
      const d = row === 0
        ? `M${startX} ${startY} C${startX} ${startY + (ey - startY) * 0.55} ${ex} ${ey - (ey - startY) * 0.55} ${ex} ${ey}`
        : `M${startX} ${startY} L${startX} ${ey - 26} C${startX} ${ey - 10} ${ex} ${ey - 22} ${ex} ${ey}`;
      wires.append(svgEl('path', { d, 'data-tone': n.dataset.tone ?? '' }));
      wires.append(svgEl('circle', { cx: ex, cy: ey, r: 2.5 }));
    }
  });
  if (wires && workers.length) wires.append(svgEl('circle', { cx: startX, cy: startY, r: 3 }));
  const rows = Math.ceil(workers.length / cols);
  const height = workers.length ? top0 + rows * nodeH + (rows - 1) * rowGap + pad : hy + hubH + 70;
  topo.style.height = height + 'px';
  const empty = topo.querySelector<HTMLElement>('.topo-empty');
  if (empty) { empty.style.position = 'absolute'; empty.style.left = '0'; empty.style.right = '0'; empty.style.top = (hy + hubH + 8) + 'px'; }
}

/* ---------- Review ---------- */
let confirmAccept: string | null = null;

function parseFiles(files: string): { path: string; add: string; del: string }[] {
  return files.split('\n').map(l => l.trim()).filter(Boolean).map(line => {
    const tab = line.split('\t');
    if (tab.length >= 3) return { add: tab[0] ?? '', del: tab[1] ?? '', path: tab.slice(2).join('\t') };
    const stat = /^(.*?)\s*\|\s*(\d+)\s*([+-]*)$/.exec(line);
    if (stat) { const plus = (stat[3] ?? '').split('+').length - 1; const minus = (stat[3] ?? '').length - plus; return { path: (stat[1] ?? '').trim(), add: plus ? String(plus) : '', del: minus ? String(minus) : '' }; }
    return { path: line, add: '', del: '' };
  });
}

function reviewSubtabs(api: Api, act: Actions): HTMLElement {
  const views: [ReviewView, string, number][] = [
    ['runs', t('inspector.runs'), needsReview().length],
    ['council', t('inspector.council'), awaitingCouncils().length],
    ['pr_gates', t('inspector.prGates'), attentionPrGates().length],
  ];
  const bar = h('div', { class: 'review-subtabs', role: 'group', 'aria-label': t('inspector.reviewSections') });
  for (const [key, label, count] of views) {
    const b = button(label, () => { S.reviewView = key; void renderInspector(api, act); }, 'subtab', {
      'aria-pressed': String(S.reviewView === key),
      'data-review-view': key,
      'data-focus-key': 'rev-sub-' + key,
    });
    if (count > 0) b.append(h('span', { class: 'badge', text: String(count) }));
    bar.append(b);
  }
  return bar;
}

function councilTone(status: CouncilDto['status']): string {
  switch (status) {
    case 'running': return 'run';
    case 'awaiting_user': return 'review';
    case 'decided': return 'done';
    case 'failed': return 'fail';
    default: return 'idle';
  }
}

function isLocalOnlyPublish(gate: PrGateDto): boolean {
  return gate.status === 'merged' && gate.scm_policy === 'local_only' && !gate.merged_sha;
}

function displayGateStatus(gate: PrGateDto): string {
  return isLocalOnlyPublish(gate) ? t('inspector.status.published_local') : displayStatus(gate.status);
}

function prGateTone(status: PrGateDto['status']): string {
  switch (status) {
    case 'reviewing': return 'run';
    case 'awaiting_merger': case 'awaiting_human_approval': return 'review';
    case 'scope_violation': case 'revise_requested': case 'escalated': case 'paused': return 'review';
    case 'approved': case 'auto_merge_armed': case 'merged': return 'done';
    case 'failed': return 'fail';
    default: return 'idle';
  }
}

function prGateCardTone(gate: PrGateDto): string {
  return isLocalOnlyPublish(gate) ? 'review' : prGateTone(gate.status);
}

function councilSection(api: Api, act: Actions): Node[] {
  const list = S.councils;
  const active = list.find(c => c.id === S.activeCouncil) ?? list.find(c => c.status === 'awaiting_user') ?? list.slice(-1)[0];
  const head = h('header', { class: 'panel-head' },
    h('h2', { text: t('inspector.blindCouncil') }),
    button([icon('bolt', 'ic--sm'), t('inspector.newCouncil')], () => startCouncilDialog(api, act), 'btn-ghost', { 'data-focus-key': 'new-council', disabled: S.pause.paused }));
  if (!active) {
    return [head, h('p', { class: 'empty', text: t('inspector.noCouncils') })];
  }
  const nodes: Node[] = [head];
  if (list.length > 1) {
    const picker = h('select', { class: 'field run-picker', 'aria-label': t('inspector.councilSession'), 'data-focus-key': 'council-picker' });
    for (const c of list.slice().reverse()) {
      picker.add(new Option(c.id + ' · ' + displayStatus(c.status) + ' · ' + c.prompt.slice(0, 44), c.id));
    }
    picker.value = active.id;
    picker.addEventListener('change', () => { S.activeCouncil = picker.value; void renderInspector(api, act); });
    nodes.push(picker);
  }

  const meta = h('section', { class: 'review-head' },
    h('div', { class: 'row' },
      h('span', { class: 'eyebrow grow', text: active.id + ' · ' + displayStatus(active.level) }),
      h('span', { class: 'pill-tag', 'data-tone': councilTone(active.status), text: displayStatus(active.status) })),
    h('h2', { text: active.prompt }),
    active.escalation_reasons.length
      ? h('div', { class: 'chips' }, ...active.escalation_reasons.map(r => h('span', { class: 'pill-tag', 'data-tone': 'review', text: r })))
      : null);
  nodes.push(meta);

  const grid = h('div', { class: 'council-grid' });
  let selectedLabel = active.chosen_label ?? active.proposals[0]?.label ?? '';
  for (const p of active.proposals) {
    const revealed = active.status === 'decided' && p.vendor;
    const isChosen = active.chosen_label === p.label;
    const card = h('article', {
      class: 'card proposal-card',
      'data-chosen': String(isChosen),
      'data-blind': String(!revealed),
    },
    h('div', { class: 'row' },
      h('span', { class: 'card-title grow', text: p.label }),
      revealed
        ? h('span', { class: 'vendor-tag', 'data-vendor': p.vendor ?? undefined, text: vendorLabel(p.vendor!) + (p.model ? ' · ' + p.model : '') })
        : h('span', { class: 'pill-tag', text: t('inspector.blind') })),
    h('p', { class: 'proposal-summary', text: p.payload.summary }),
    h('p', { class: 'card-sub', text: p.payload.approach }),
    h('div', { class: 'risk-chips' },
      h('span', { class: 'pill-tag', text: t('inspector.pathsCount', { count: p.payload.touched_paths.length }) }),
      p.payload.security_sensitive ? h('span', { class: 'pill-tag', 'data-tone': 'review', text: t('inspector.securitySensitive') }) : null,
      p.payload.public_interface_changes ? h('span', { class: 'pill-tag', 'data-tone': 'review', text: t('inspector.publicApiChange') }) : null,
      p.payload.new_dependencies.length ? h('span', { class: 'pill-tag', 'data-tone': 'review', text: t('inspector.depsCount', { count: p.payload.new_dependencies.length }) }) : null,
      p.payload.beyond_request ? h('span', { class: 'pill-tag', 'data-tone': 'review', text: t('inspector.beyondRequest') }) : null,
      p.payload.open_questions.length ? h('span', { class: 'pill-tag', 'data-tone': 'review', text: t('inspector.questionsCount', { count: p.payload.open_questions.length }) }) : null),
    p.payload.pros.length ? h('p', { class: 'decision-note', text: t('inspector.pros', { items: p.payload.pros.join(' · ') }) }) : null,
    p.payload.cons.length ? h('p', { class: 'decision-note', text: t('inspector.cons', { items: p.payload.cons.join(' · ') }) }) : null);
    grid.append(card);
  }
  nodes.push(grid);

  if (active.status === 'awaiting_user' && active.proposals.length) {
    const [noteL, note] = areaField(t('inspector.decisionNote'), { rows: 2, placeholder: t('inspector.optionalRationale') });
    note.dataset.focusKey = 'council-note-' + active.id;
    const choiceBar = h('div', { class: 'actions' });
    const btns: HTMLButtonElement[] = [];
    for (const p of active.proposals) {
      const b = button(t('inspector.chooseProposal', { label: p.label }), () => {
        selectedLabel = p.label;
        for (const x of btns) x.setAttribute('aria-pressed', String(x === b));
      }, 'btn-ghost', { 'aria-pressed': String(selectedLabel === p.label), 'data-focus-key': 'choose-' + p.label });
      btns.push(b);
      choiceBar.append(b);
    }
    const confirm = button([icon('check'), t('inspector.confirmDecision')], () => {
      if (!selectedLabel) return;
      confirm.disabled = true;
      void api.resolveCouncil(active.id, selectedLabel, note.value.trim() || null).then(async updated => {
        S.activeCouncil = updated.id;
        act.tell(t('inspector.councilDecided', { label: selectedLabel }), 'info');
        await act.refresh();
      }).catch(e => { confirm.disabled = false; act.problem(e); });
    }, 'btn-primary', { 'data-focus-key': 'confirm-council' });
    nodes.push(h('section', { class: 'card decision', 'data-tone': 'review' },
      h('span', { class: 'card-title', text: t('inspector.selectProposal') }),
      choiceBar, noteL, h('div', { class: 'actions' }, confirm)));
  } else if (active.decision_note) {
    nodes.push(h('p', { class: 'decision-note', text: t('inspector.decisionNoteValue', { note: active.decision_note }) }));
  }
  return nodes;
}

function safeHttpsUrl(raw: string | null | undefined): string | null {
  if (!raw) return null;
  try {
    const parsed = new URL(raw);
    return parsed.protocol === 'https:' ? parsed.href : null;
  } catch {
    return null;
  }
}

/** The mirror diff for the gate's exact SHA, cached by gate id + head SHA. */
function approvalDiffSlot(api: Api, act: Actions, gate: PrGateDto): HTMLElement {
  const diffKey = gate.id + ':' + gate.head_sha;
  const slot = h('div', { class: 'approval-diff', 'data-diff-sha': gate.head_sha });
  const cached = S.prGateDiffs.get(diffKey);
  if (cached) {
    slot.append(diffPanel(cached, gate.pr_url));
    return slot;
  }
  const load = button(t('inspector.showDiff', { sha: short(gate.head_sha) }), () => {
    load.disabled = true;
    void api.prGateDiff(gate.id).then(diff => {
      S.prGateDiffs.set(diffKey, diff);
      slot.replaceChildren(diffPanel(diff, gate.pr_url));
    }).catch((e: unknown) => {
      load.disabled = false;
      act.tell(e instanceof Error ? e.message : t('inspector.diffReadError'), 'info');
    });
  }, 'btn-ghost', { 'data-focus-key': 'show-diff' });
  slot.append(load);
  return slot;
}

function diffPanel(diff: PrGateDiffDto, prUrl?: string | null): HTMLElement {
  const allLines = diff.text.split('\n');
  const lineTruncated = allLines.length > 400;
  const body = h('pre', { class: 'diff-body', text: allLines.slice(0, 400).join('\n') });
  let expanded = false;
  const toggle = lineTruncated
    ? button(t('inspector.showAllLines', { count: allLines.length }), () => {
        expanded = !expanded;
        body.textContent = (expanded ? allLines : allLines.slice(0, 400)).join('\n');
        if (toggle) toggle.textContent = expanded ? t('inspector.showFirstLines') : t('inspector.showAllLines', { count: allLines.length });
      }, 'btn-ghost', { 'data-focus-key': 'toggle-full-diff' })
    : null;
  const safePr = safeHttpsUrl(prUrl);
  return h('div', { class: 'diff-panel', 'data-diff': 'text' },
    h('div', { class: 'diff-title', text: t('inspector.diffBytes', { base: short(diff.base_sha), head: short(diff.head_sha), bytes: diff.bytes }) }),
    diff.truncated || lineTruncated
      ? h('p', { class: 'field-hint', 'data-truncated': 'true', text: lineTruncated && !diff.truncated ? t('inspector.truncatedLines', { count: allLines.length }) : t('inspector.truncatedBytes', { shown: diff.text.length, total: diff.bytes }) },
          toggle,
          safePr ? h('a', { href: safePr, target: '_blank', rel: 'noopener noreferrer', class: 'btn-ghost', text: t('inspector.openGithubPr') }) : null)
      : null,
    body);
}

function prGateEvidenceSlot(gate: PrGateDto): HTMLElement | null {
  const detail = S.details.get(gate.run_id);
  const ev = detail?.evidence;
  const tests = (ev?.test_results ?? []).filter(t => t.sha === gate.head_sha);
  const notDone = ev && (ev.receipt_sha === gate.head_sha || ev.test_sha === gate.head_sha)
    ? ev.receipt_not_done?.trim() || null
    : null;
  const box = h('div', { class: 'diff-well', 'data-gate-evidence': gate.head_sha },
    h('div', { class: 'diff-title', text: t('inspector.evidenceFor', { sha: short(gate.head_sha) }) }));
  if (tests.length) {
    for (const test of tests) {
      box.append(h('div', { class: 'diff-row' },
        h('span', { class: 'pill-tag', 'data-tone': test.status === 'passed' ? 'done' : test.status === 'failed' ? 'fail' : 'review', text: displayStatus(test.status) }),
        h('span', { class: 'path', text: t(test.source === 'ci' ? 'inspector.evidenceCi' : test.source === 'host_run' ? 'inspector.evidenceHost' : 'inspector.evidenceClaim', { name: test.name || test.summary }) })));
    }
  } else {
    box.append(h('div', { class: 'diff-row' }, h('span', { class: 'path', text: t('inspector.noTestResult', { sha: short(gate.head_sha) }) })));
  }
  box.append(h('div', { class: 'diff-row' },
    h('span', { class: 'path', text: notDone ? t('inspector.notDoneWorker', { items: notDone }) : t('inspector.noUnfinished') })));
  return box;
}

function prGatesSection(api: Api, act: Actions): Node[] {
  const list = S.prGates;
  const head = h('header', { class: 'panel-head' },
    h('h2', { text: t('inspector.gatesHeading') }),
    h('small', { text: S.pause.paused ? t('inspector.globallyPaused') : t('inspector.gateCount', { count: list.length }) }));
  const active = list.find(g => g.id === S.activePrGate) ?? attentionPrGates()[0] ?? list.slice(-1)[0];
  if (!active) {
    return [head, h('p', { class: 'empty', text: t('inspector.noGates') })];
  }
  const nodes: Node[] = [head];
  if (list.length > 1) {
    const picker = h('select', { class: 'field run-picker', 'aria-label': t('inspector.prGate'), 'data-focus-key': 'pr-gate-picker' });
    for (const g of list.slice().reverse()) {
      const kind = gateKindLabel(g);
      picker.add(new Option(g.id + ' · ' + displayGateStatus(g) + ' · ' + g.repo_slug + (kind ? ' · ' + kind : ''), g.id));
    }
    picker.value = active.id;
    picker.addEventListener('change', () => { S.activePrGate = picker.value; void renderInspector(api, act); });
    nodes.push(picker);
  }
  const safePr = safeHttpsUrl(active.pr_url);
  const canRunGate = !active.auto_merge_armed && (
    active.status === 'failed'
    || active.status === 'escalated'
    || active.status === 'scope_violation'
    || active.status === 'paused'
  );
  const cardTone = prGateCardTone(active);
  const gateCard = h('section', { class: 'card pr-gate-card', 'data-tone': cardTone },
    h('div', { class: 'row' },
      h('span', { class: 'card-title grow', text: active.repo_slug + (active.pr_number ? ' #' + active.pr_number : '') }),
      safePr ? h('a', { href: safePr, target: '_blank', rel: 'noopener noreferrer', class: 'pill-tag', 'data-pr-link': 'true', text: t('inspector.githubPr') }) : null,
      h('span', { class: 'pill-tag', 'data-tone': cardTone, text: displayGateStatus(active) })),
    h('div', { class: 'chips' },
      gateKindBadge(active),
      h('span', { class: 'sha' }, h('b', { text: t('inspector.branch') }), active.branch),
      h('span', { class: 'sha' }, h('b', { text: t('inspector.base') }), short(active.base_sha)),
      h('span', { class: 'sha', 'data-tone': 'done' }, h('b', { text: t('inspector.head') }), short(active.head_sha)),
      active.auto_merge_armed ? h('span', { class: 'pill-tag', 'data-tone': 'done', text: t('inspector.autoMergeArmed') }) : null,
      active.revise_rounds > 0 ? h('span', { class: 'pill-tag', text: t('inspector.reviseRounds', { count: active.revise_rounds }) }) : null),
    active.scope_violations.length
      ? h('div', { class: 'diff-well' },
          h('div', { class: 'diff-title', text: t('inspector.scopeViolations', { count: active.scope_violations.length }) }),
          ...active.scope_violations.map(v => h('div', { class: 'diff-row' }, h('span', { class: 'path', text: v }))))
      : null,
    active.status === 'awaiting_merger' ? h('p', { class: 'field-hint', text: t('inspector.waitingMerger', { login: active.merger_login ?? '' }) }) : null,
    active.status === 'awaiting_checks' ? h('p', { class: 'field-hint', text: t('inspector.waitingChecks') }) : null,
    active.status_detail
      ? h('p', { class: 'field-hint', text: active.status_detail })
      : isLocalOnlyPublish(active)
        ? h('p', { class: 'field-hint', text: t('inspector.localPublishHint') })
        : null,
    prGateEvidenceSlot(active),
    // Exactly the SHA a person is being asked to approve, and what it contains.
    active.status === 'awaiting_human_approval'
      ? h('div', { class: 'diff-well', 'data-approval': 'pending' },
          h('div', { class: 'diff-title' }, h('span', { class: 'grow', text: t('inspector.waitingApproval', { sha: short(active.head_sha) }) }), gateKindBadge(active)),
          h('p', { class: 'field-hint', text: t(active.review_mode === 'off' ? 'inspector.approvalExplanationReviewOff' : 'inspector.approvalExplanation') }),
          approvalDiffSlot(api, act, active))
      : null,
    h('div', { class: 'actions' },
      active.status === 'awaiting_human_approval'
        ? button([icon('check', 'ic--sm'), t('inspector.approveSha', { sha: short(active.head_sha) })], () => {
            void api.approvePrGate(active.id, active.head_sha).then(async () => {
              act.tell(t('inspector.approvedSha', { sha: short(active.head_sha) }), 'info');
              await act.refresh();
            }).catch((e: unknown) => {
              // A gate whose head moved refuses the old SHA: say so, do not retry.
              act.tell(e instanceof Error ? e.message : t('inspector.approvalRefused'), 'info');
              void act.refresh();
            });
          }, 'btn-primary', { 'data-focus-key': 'approve-pr-gate', disabled: S.pause.paused })
        : null,
      canRunGate
        ? button([icon('review', 'ic--sm'), t('inspector.runPrGate')], () => {
            // A re-run names its heterogeneous reviewer again, as opening one does.
            void api.run(active.run_id).then(d => openPrGateDialog(api, act, d.run, active)).catch(act.problem);
          }, 'btn-primary', { 'data-focus-key': 'run-pr-gate', disabled: S.pause.paused })
        : null));
  nodes.push(gateCard);

  const hostChecks = active.host_checks ?? [];
  if (hostChecks.length) {
    const checkBox = h('section', { class: 'diff-well', 'data-host-checks': active.head_sha },
      h('div', { class: 'diff-title', text: t('inspector.hostChecks', { count: hostChecks.length }) }));
    for (const check of hostChecks) {
      const tone = check.skipped ? 'archive' : check.passed ? 'done' : 'fail';
      const statusText = check.skipped
        ? t('inspector.status.skipped')
        : check.passed
          ? t('inspector.status.passed')
          : t('inspector.status.failed');
      checkBox.append(h('div', { class: 'diff-row', 'data-check-skipped': String(check.skipped) },
        h('span', { class: 'pill-tag', 'data-tone': tone, text: statusText }),
        h('span', { class: 'path', text: check.command + (check.output ? ' — ' + check.output : '') })));
    }
    nodes.push(checkBox);
  }

  if (active.reviews.length) {
    const revBox = h('section', { class: 'diff-well' }, h('div', { class: 'diff-title', text: t('inspector.heterogeneousReviews', { count: active.reviews.length }) }));
    for (const rv of active.reviews) {
      revBox.append(h('div', { class: 'diff-row' },
        h('span', { class: 'vendor-tag', 'data-vendor': rv.reviewer_vendor, text: vendorLabel(rv.reviewer_vendor) }),
        h('span', { class: 'path', text: rv.reviewer_model + ' · ' + displayStatus(rv.verdict) + ' @ ' + short(rv.reviewed_sha) + (rv.comments ? ' — ' + rv.comments : '') })));
    }
    nodes.push(revBox);
  }
  return nodes;
}

async function review(api: Api, act: Actions): Promise<Node[]> {
  const sub = reviewSubtabs(api, act);
  if (S.reviewView === 'council') return [sub, ...councilSection(api, act)];
  if (S.reviewView === 'pr_gates') {
    const activeGate = S.prGates.find(g => g.id === S.activePrGate) ?? attentionPrGates()[0] ?? S.prGates.slice(-1)[0];
    if (activeGate) {
      try {
        const detail = await api.run(activeGate.run_id);
        S.details.set(activeGate.run_id, detail);
      } catch { /* keep cached detail */ }
    }
    return [sub, ...prGatesSection(api, act)];
  }
  const runs = visibleRuns();
  const run = activeRunDto();
  if (!run) return [sub, h('p', { class: 'empty', text: t('inspector.noRunSelected') })];
  let detail: RunDetail | undefined = S.details.get(run.id);
  try { detail = await api.run(run.id); S.details.set(run.id, detail); } catch { /* keep the last known detail */ }
  const r: RunDto = detail?.run ?? run;
  const tone = runTone(r.status);
  const sha = r.observed_sha ?? r.result_sha;

  const picker = h('select', { class: 'field run-picker', 'aria-label': t('inspector.workerRun'), 'data-focus-key': 'run-picker' });
  for (const x of runs.slice().reverse()) picker.add(new Option(x.id + ' · ' + runLabel(x.status) + ' · ' + (x.instructions.split('\n')[0] ?? '').slice(0, 50), x.id));
  picker.value = r.id;
  picker.addEventListener('change', () => act.openRun(picker.value));

  const head = h('section', { class: 'review-head' },
    h('div', { class: 'row' }, h('span', { class: 'eyebrow grow', text: t('inspector.attemptProgress', { id: r.id, current: r.current_attempt, max: r.max_attempts }) }), h('span', { class: 'vendor-tag', 'data-vendor': r.vendor, text: vendorLabel(r.vendor) + (r.model ? ' · ' + r.model : '') })),
    h('h2', { text: r.instructions.split('\n')[0] || r.id }),
    h('div', { class: 'chips' },
      h('span', { class: 'pill-tag', 'data-tone': tone, text: runLabel(r.status) }),
      h('span', { class: 'sha' }, h('b', { text: t('inspector.base') }), short(r.base_sha)),
      r.observed_sha ? h('span', { class: 'sha', 'data-tone': 'review' }, h('b', { text: t('inspector.observed') }), short(r.observed_sha)) : null,
      r.result_sha ? h('span', { class: 'sha', 'data-tone': 'done' }, h('b', { text: t('inspector.result') }), short(r.result_sha)) : null),
    r.detail ? h('p', { class: 'card-sub', text: r.detail }) : null,
    r.resolution ? h('p', { class: 'card-sub', text: t('inspector.resolution', { resolution: r.resolution }) }) : null);

  const evidence = approvalEvidence(r, detail?.evidence);
  const nodes: Node[] = [sub, runs.length > 1 ? picker : h('span'), head, evidenceCard(evidence)];

  const diff = h('section', { class: 'diff-well' }, h('div', { class: 'diff-title' }, icon('branch', 'ic--sm'), t('inspector.whatChanged'), sha ? h('span', { class: 'sha', text: short(sha) }) : null));
  if (detail?.commit) {
    for (const c of detail.commit.commits.split('\n').filter(Boolean)) {
      const [hash, ...rest] = c.split(' ');
      diff.append(h('div', { class: 'diff-row commit' }, h('span', { class: 'hash', text: (hash ?? '').slice(0, 7) }), h('span', { class: 'path', text: rest.join(' ') || c })));
    }
    for (const f of parseFiles(detail.commit.files)) {
      diff.append(h('div', { class: 'diff-row' }, h('span', { class: 'path', text: f.path }), f.add ? h('span', { class: 'add', text: '+' + f.add }) : null, f.del ? h('span', { class: 'del', text: '−' + f.del }) : null));
    }
  } else diff.append(h('div', { class: 'diff-row' }, h('span', { class: 'path', text: r.status === 'running' || r.status === 'pending' ? t('inspector.workerNoResult') : t('inspector.noCommitEvidence') })));
  nodes.push(diff);

  // Decision
  const decision = h('section', { class: 'card decision', 'data-tone': tone });
  const reviewable = r.status === 'needs_review' || r.status === 'interrupted';
  const confirmableFailed = r.status === 'failed' && !r.resolution;
  if (reviewable || confirmableFailed) {
    const [noteL, note] = areaField(t('inspector.decisionNote'), { rows: 2, placeholder: t('inspector.decisionRequired') });
    note.dataset.focusKey = 'decision-note-' + r.id;
    const err = h('p', { class: 'field-hint', role: 'alert' });
    err.style.color = 'var(--red)';
    const resolve = (d: Decision) => {
      const text = note.value.trim();
      if (d !== 'accept' && !text) { err.textContent = t('inspector.writeDecisionNote'); note.focus(); return; }
      void api.resolve(r.id, d, text, d === 'accept' ? sha : null).then(async () => {
        confirmAccept = null;
        act.tell(d === 'accept' ? t('inspector.acceptedSha', { sha: short(sha) }) : d === 'fail' ? t('inspector.runMarkedFailed') : d === 'confirm_failed' ? t('inspector.runConfirmedFailed') : t('inspector.retryAllowed'), 'info');
        if (d !== 'accept' && text) rememberRule(api, act, text, { run_id: r.id });
        await act.refresh();
      }).catch(act.problem);
    };
    const acts = h('div', { class: 'actions' });
    if (reviewable) {
      if (sha && confirmAccept === r.id) {
        acts.append(
          button([icon('check'), t('inspector.confirmAccept', { sha: short(sha) })], () => resolve('accept'), 'btn-primary', { 'data-focus-key': 'confirm-accept' }),
          button(t('inspector.back'), () => { confirmAccept = null; void renderInspector(api, act); }, 'btn-ghost', { 'data-focus-key': 'accept-back' }));
      } else {
        if (sha) acts.append(button([icon('check'), t('inspector.acceptSha', { sha: short(sha) })], () => { confirmAccept = r.id; void renderInspector(api, act).then(() => document.querySelector<HTMLElement>('[data-focus-key="confirm-accept"]')?.focus()); }, 'btn-primary', { 'data-focus-key': 'accept' }));
        acts.append(button(t('inspector.markFailed'), () => resolve('fail'), 'btn-danger', { 'data-focus-key': 'fail' }), button(t('inspector.allowRetry'), () => resolve('allow_retry'), 'btn-ghost', { 'data-focus-key': 'allow-retry' }));
      }
      decision.append(h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: sha ? t('inspector.decisionOnSha', { sha: short(sha) }) : t('inspector.yourDecision') })), noteL, err, acts,
        h('p', { class: 'decision-note', text: sha ? t('inspector.acceptExplanation', { sha: short(sha) }) : t('inspector.noResultSha') }));
    } else {
      acts.append(button(t('inspector.confirmFailure'), () => resolve('confirm_failed'), 'btn-danger', { 'data-focus-key': 'confirm-failure' }));
      decision.append(h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: t('inspector.yourDecision') })), noteL, err, acts);
    }
  } else {
    decision.append(h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: r.status === 'done' ? t('inspector.acceptedVerified') : r.status === 'failed' ? t('inspector.closedFailed') : t('inspector.workerInProgress') })));
  }
  const ops = h('div', { class: 'actions' });
  if (r.status === 'running' || r.status === 'pending') ops.append(button([icon('stop', 'ic--sm'), t('inspector.cancel')], () => { void api.cancelRun(r.id).then(() => { act.tell(t('inspector.cancelRequested'), 'info'); return act.refresh(); }).catch(act.problem); }, 'btn-danger', { 'data-focus-key': 'run-cancel' }));
  if (r.status === 'failed' || r.status === 'interrupted') ops.append(button([icon('retry', 'ic--sm'), t('inspector.retry')], () => { void api.retry(r.id).then(() => { act.tell(t('inspector.retryScheduled'), 'info'); return act.refresh(); }).catch(act.problem); }, 'btn-ghost', { 'data-focus-key': 'run-retry' }));
  if (r.status === 'done' && r.result_source === 'agent' && r.result_sha) {
    const runGates = S.prGates.filter(g => g.run_id === r.id);
    const activeOrMergedGate = runGates.find(g =>
      g.status !== 'failed' && g.status !== 'escalated' && g.status !== 'scope_violation',
    );
    const latestGate = runGates[runGates.length - 1];
    if (latestGate) {
      const shownGate = activeOrMergedGate ?? latestGate;
      const kindBadge = gateKindBadge(shownGate);
      if (kindBadge) ops.append(kindBadge);
      ops.append(button([icon('review', 'ic--sm'), t('inspector.viewPrGate')], () => {
        S.activePrGate = shownGate.id;
        S.reviewView = 'pr_gates';
        act.setPanel('Review');
      }, 'btn-ghost', { 'data-focus-key': 'view-pr-gate' }));
    }
    if (!activeOrMergedGate) {
      ops.append(button([icon('review', 'ic--sm'), t('inspector.openPrGate')], () => openPrGateDialog(api, act, r), 'btn-primary', { 'data-focus-key': 'open-pr-gate', disabled: S.pause.paused }));
    }
  }
  if (ops.childElementCount) decision.append(ops);
  nodes.push(decision);

  // Follow-up chat with the Worker
  if (r.status !== 'done' && r.status !== 'failed') {
    const [chatL, chat] = areaField(t('inspector.askWorker'), { rows: 2, placeholder: t('inspector.followUp') });
    chat.dataset.focusKey = 'worker-chat-' + r.id;
    const live = S.live.get(r.id);
    nodes.push(h('section', { class: 'card chat-box' }, h('div', { class: 'row' }, icon('chat', 'ic--sm'), h('span', { class: 'card-title', text: t('inspector.workerChat') })),
      live?.text ? h('p', { class: 'card-sub mono', text: live.text.slice(-400) }) : null,
      chatL, h('div', { class: 'row chat-send' }, button([icon('send', 'ic--sm'), t('inspector.sendWorker')], () => {
        const text = chat.value.trim();
        if (!text) return;
        void api.workerChat(r.id, text).then(() => { chat.value = ''; act.tell(t('inspector.sentTo', { id: r.id }), 'info'); }).catch(act.problem);
      }, 'btn-ghost', { 'data-focus-key': 'worker-chat-send' }))));
  }
  return nodes;
}

/* ---------- Files ---------- */
function files(api: Api, act: Actions): Node[] {
  const s = selectedSession();
  if (!s) return [h('p', { class: 'empty', text: t('inspector.chooseProjectFiles') })];
  const input = h('input', { type: 'text', value: S.filePath, placeholder: t('inspector.examplePath'), 'aria-label': t('inspector.relativePath'), 'data-focus-key': 'file-path', spellcheck: false });
  const read = () => {
    const path = input.value.trim();
    if (!path) return;
    S.filePath = path;
    void api.repoFile(s.id, path).then(v => { S.fileText = v.text; S.fileError = ''; act.rerender(); })
      .catch(e => { S.fileText = null; S.fileError = e instanceof Error ? e.message : t('inspector.fileReadError'); act.rerender(); });
  };
  input.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); read(); } });
  const form = h('div', { class: 'file-form' }, input, button([icon('file', 'ic--sm'), t('inspector.read')], read, 'btn-ghost', { 'data-focus-key': 'file-read' }));
  const nodes: Node[] = [h('header', { class: 'panel-head' }, h('h2', { text: t('inspector.projectFiles') }), h('small', { text: t('inspector.readOnly') })), form];
  if (S.fileError) nodes.push(h('p', { class: 'empty', role: 'alert', text: S.fileError }));
  if (S.fileText !== null) {
    const ol = h('ol');
    for (const line of S.fileText.split('\n').slice(0, 4000)) ol.append(h('li', { text: line || ' ' }));
    nodes.push(h('div', { class: 'file-view', tabindex: '0', 'aria-label': S.filePath }, ol));
  } else if (!S.fileError) nodes.push(h('p', { class: 'empty', text: t('inspector.pathsInside', { repo: s.repo_cwd.split(/[\\/]/).pop() ?? '' }) }));
  return nodes;
}

/* ---------- Memory ---------- */
function memory(api: Api, act: Actions): Node[] {
  const s = selectedSession();
  if (!s) return [h('p', { class: 'empty', text: t('inspector.chooseProjectMemory') })];
  const kinds = ['all', ...new Set(S.memory.map(m => m.kind))];
  const filters = h('div', { class: 'mem-filters', role: 'group', 'aria-label': t('inspector.filterKind') });
  for (const k of kinds) filters.append(button(displayStatus(k), () => { S.memFilter = k; act.rerender(); }, undefined, { 'aria-pressed': String(S.memFilter === k), 'data-focus-key': 'mem-' + k }));
  const items = S.memory.filter(m => m.status !== 'archived' && (S.memFilter === 'all' || m.kind === S.memFilter));
  const nodes: Node[] = [
    h('header', { class: 'panel-head' }, h('h2', { text: t('inspector.verifiedMemory') }), h('small', { text: t('inspector.verifiedCount', { count: S.memory.filter(m => m.status === 'verified').length }) })),
    h('p', { class: 'card-sub', text: t('inspector.memoryHint') }),
    filters,
  ];
  if (!items.length) nodes.push(h('p', { class: 'empty', text: t('inspector.noMemory') }));
  for (const m of items) {
    const tone = m.status === 'verified' ? 'done' : m.status === 'candidate' ? 'review' : 'archive';
    nodes.push(h('article', { class: 'card mem-item' },
      h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: m.title }),
        m.status === 'verified' ? button(t('inspector.archive'), () => { void api.archiveMemory(s.id, m.id).then(() => act.refresh()).catch(act.problem); }, 'btn-ghost', { 'data-focus-key': 'arch-' + m.id }) : null),
      h('p', { text: m.content }),
      h('div', { class: 'mem-meta' },
        h('span', { class: 'pill-tag', 'data-tone': tone, text: displayStatus(m.status) }),
        h('span', { class: 'pill-tag', text: displayStatus(m.kind) }),
        h('span', { class: 'pill-tag', text: displayStatus(m.scope) }),
        ...m.tags.slice(0, 4).map(t => h('span', { class: 'pill-tag', text: '#' + t })))));
  }
  return nodes;
}
