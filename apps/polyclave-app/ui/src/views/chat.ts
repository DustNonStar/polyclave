// Center pane: breadcrumb, messages and live turn.
import type { Api, HubMessage, SessionWithTurn } from '../api/client.js';
import { t } from '../i18n.js';
import type { JsonValue, RunDto } from '../generated/proto.js';
import { S, visibleHubSessions, runLabel, runTone, selectedSession, sessionRuns, vendorLabel, vendorOf } from '../state/store.js';
import type { Actions } from '../state/store.js';
import { withFocusPreserved } from '../state/focus.js';
import { basename, button, byId, compact, growPrompt, h, richText, short } from './elements.js';
import { icon } from './icons.js';
import { createTicket, rememberRule } from './flows.js';
import { currentModelLabel } from './model-select.js';

const rendered = new Set<string>();
const expandedHostGroups = new Set<string>();
const liveTiming = new Map<string, { turnId: number; startedAtMs: number; lastActivityMs: number; seenDelta: boolean; lastLen: number }>();
let liveApi: Api | null = null;
let liveAct: Actions | null = null;
// One local clock for the page: it rewrites the live turn's timings while the box is
// visible and does nothing otherwise. A start/stop pair around renders lost the timer
// whenever a render saw no live turn for a moment, which froze the numbers exactly
// when they mattered.
window.setInterval(() => {
  if (!S.selected || S.global) return;
  const box = document.getElementById('live');
  if (box && !box.hidden) updateLiveTimingDisplay(S.selected);
  const tray = document.getElementById('queued-tray');
  if (tray && !tray.hidden) updateQueuedTurnAge(S.selected);
}, 1000);

function formatElapsed(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000));
  if (secs < 60) return t('conversation.durationSec', { n: secs });
  if (secs < 3600) return t('conversation.durationMin', { n: Math.floor(secs / 60) });
  return t('conversation.durationHour', { n: Math.floor(secs / 3600) });
}

// The server's numbers are a snapshot: keep the moment it arrived, once per turn, so
// every later render and tick can advance from it instead of re-reading the snapshot.
let liveAnchor: { sessionId: string; turnId: number; at: number; workMs: number; quietMs: number } | null = null;

function anchorLiveTurn(sessionId: string, turn: { id: number; work_secs: number; quiet_secs: number }): void {
  if (liveAnchor?.sessionId === sessionId && liveAnchor?.turnId === turn.id) return;
  liveAnchor = {
    sessionId,
    turnId: turn.id,
    at: Date.now(),
    workMs: Math.max(0, turn.work_secs) * 1000,
    quietMs: Math.max(0, turn.quiet_secs) * 1000,
  };
}

function runningTurnAgeMs(sessionId: string): number | null {
  if (liveAnchor && liveAnchor.sessionId === sessionId) {
    return liveAnchor.workMs + (Date.now() - liveAnchor.at);
  }
  const s = selectedSession() as SessionWithTurn | undefined;
  if (s?.id === sessionId && s.live_turn) {
    return Math.max(0, s.live_turn.work_secs) * 1000;
  }
  const timing = liveTiming.get(sessionId);
  return timing ? Date.now() - timing.startedAtMs : null;
}

function clearLiveTiming(): void {
  const timing = document.getElementById('live-timing');
  if (timing) timing.textContent = '';
}

function clearLiveDom(think = byId<HTMLDetailsElement>('live-think')): void {
  think.hidden = true;
  byId('live-reasoning').textContent = '';
  byId('live-state').textContent = '';
  clearLiveTiming();
  const stream = byId('stream');
  if (stream.textContent !== '') stream.textContent = '';
}

function updateQueuedTurnAge(sessionId: string): void {
  const el = document.querySelector<HTMLElement>('#queued-tray .queued-sub');
  if (!el) return;
  const ageMs = runningTurnAgeMs(sessionId);
  el.textContent = ageMs === null
    ? t('conversation.sendsAfterTurn')
    : t('conversation.sendsAfterTurnWithAge', { age: formatElapsed(ageMs) });
}

function updateLiveTimingDisplay(sessionId: string): void {
  if (!liveAnchor || liveAnchor.sessionId !== sessionId) { clearLiveTiming(); return; }
  const el = document.getElementById('live-timing');
  if (!el) return;
  const now = Date.now();
  const elapsed = now - liveAnchor.at;
  el.textContent = t('conversation.liveTurnTiming', {
    work: formatElapsed(liveAnchor.workMs + elapsed),
    quiet: formatElapsed(liveAnchor.quietMs + elapsed),
  });
}

function ensureLiveControls(): void {
  const head = byId('live').querySelector('.msg-head');
  if (!head) return;
  if (!document.getElementById('live-timing')) {
    const timing = h('span', { id: 'live-timing', class: 'live-timing' });
    const spacer = h('span', { class: 'spacer' });
    const stopBtn = button([icon('stop', 'ic--sm'), h('span', { id: 'live-stop-label', text: t('conversation.stop') })], () => {
      if (!S.selected || !liveApi) return;
      stopBtn.disabled = true;
      void liveApi.cancelTurn(S.selected)
        .then(() => liveAct?.tell(t('conversation.stoppingTurn'), 'info'))
        .catch(e => liveAct?.problem(e))
        .finally(() => { stopBtn.disabled = false; });
    }, 'btn-ghost live-stop', { id: 'live-stop', 'data-focus-key': 'live-stop', 'aria-label': t('composer.stopTurn') });
    head.append(timing, spacer, stopBtn);
  } else {
    const stopBtn = document.getElementById('live-stop');
    const stopLabel = document.getElementById('live-stop-label');
    if (stopBtn) stopBtn.setAttribute('aria-label', t('composer.stopTurn'));
    if (stopLabel) stopLabel.textContent = t('conversation.stop');
  }
}

interface ToolCall { name: string; args: string }
function toolCalls(m: HubMessage): ToolCall[] {
  const meta = (m.metadata ?? m.metadata_json) as JsonValue | undefined;
  if (!meta || typeof meta !== 'object' || Array.isArray(meta)) return [];
  const calls = meta.tool_calls;
  if (!Array.isArray(calls)) return [];
  return calls.flatMap(c => {
    if (!c || typeof c !== 'object' || Array.isArray(c)) return [];
    const fn = c.function;
    if (fn && typeof fn === 'object' && !Array.isArray(fn)) return [{ name: String(fn.name ?? 'tool'), args: String(fn.arguments ?? '') }];
    return [{ name: String(c.name ?? 'tool'), args: '' }];
  });
}

function thinkCard(text: string, open = false, live = false): HTMLDetailsElement {
  const d = h('details', { class: 'think-card' },
    h('summary', null, h('span', { class: 'dot dot--think' + (live ? ' pulse' : '') }), live ? t('conversation.thinking') : t('conversation.thoughtProcess'), icon('chevronDown', 'ic--sm')),
    h('div', { class: 'think-body', text }));
  d.open = open;
  return d;
}

function messageText(text: string, act: Actions): DocumentFragment {
  const fragment = richText(text);
  const runs = new Map(sessionRuns().map(run => [run.id, run]));
  const walker = document.createTreeWalker(fragment, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      return node.parentElement?.closest('code, pre, a') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT;
    },
  });
  const nodes: ChildNode[] = [];
  while (walker.nextNode()) nodes.push(walker.currentNode as ChildNode);
  for (const node of nodes) {
    const textValue = node.textContent ?? '';
    const replacement = document.createDocumentFragment();
    let offset = 0;
    for (const match of textValue.matchAll(/\br[0-9a-f]{8}\b/g)) {
      const run = runs.get(match[0]);
      if (!run || match.index === undefined) continue;
      replacement.append(document.createTextNode(textValue.slice(offset, match.index)));
      const tag = button(run.id, () => {
        S.activeRun = run.id;
        act.setPanel('Topology');
        act.setPane('inspect');
        requestAnimationFrame(() => document.getElementById('session-run-' + run.id)?.scrollIntoView({ block: 'nearest' }));
      }, 'run-tag pill-tag', { 'data-tone': runTone(run.status) });
      replacement.append(tag);
      offset = match.index + match[0].length;
    }
    replacement.append(document.createTextNode(textValue.slice(offset)));
    node.replaceWith(replacement);
  }
  return fragment;
}

function isReviewer(m: HubMessage): boolean {
  const metadata = m.metadata;
  return m.source === 'user' && !!metadata && typeof metadata === 'object' && !Array.isArray(metadata) && metadata.sender === 'reviewer';
}

function messageNode(api: Api, act: Actions, m: HubMessage): HTMLElement {
  const key = 'm' + m.id;
  const enter = !rendered.has(key);
  rendered.add(key);
  const reviewer = isReviewer(m);
  const cls = 'msg msg--' + m.source + (reviewer ? ' msg--reviewer' : '') + (enter ? ' enter' : '');
  if (m.source === 'user') {
    const tools = h('div', { class: 'msg-tools' },
      button([icon('memory', 'ic--sm'), t('conversation.rememberRule')], () => rememberRule(api, act, m.text, { message_id: m.id }), undefined, { 'data-focus-key': 'remember-' + m.id }),
      button([icon('ticket', 'ic--sm'), t('conversation.createTicket')], () => createTicket(api, act, m.id, m.text), undefined, { 'data-focus-key': 'ticket-' + m.id }));
    return h('article', { class: cls, 'data-kind': 'user' },
      h('header', { class: 'msg-head' }, m.queued ? h('span', { class: 'queued', text: t('conversation.queued') }) : null, h('span', { class: 'msg-who', text: t(reviewer ? 'conversation.mergeReviewer' : 'conversation.you') })),
      h('div', { class: 'msg-bubble msg-body' }, messageText(m.text, act)), tools);
  }
  if (m.source === 'host') {
    return h('article', { class: cls, 'data-kind': 'host' }, h('p', { class: 'msg-body', text: m.text }));
  }
  const card = h('div', { class: 'msg-card' });
  if (m.reasoning) card.append(thinkCard(m.reasoning));
  const calls = toolCalls(m);
  if (calls.length) {
    card.append(h('div', { class: 'tool-list', 'aria-label': t('conversation.toolCalls') }, ...calls.map(c =>
      h('div', { class: 'tool-row' }, icon('tool', 'ic--sm'), h('span', { class: 'name', text: c.name }), h('span', { class: 'args', text: c.args }), h('span', { class: 'pill-tag', 'data-tone': 'done', text: t('status.done') })))));
  }
  if (m.text) card.append(h('div', { class: 'msg-body' }, messageText(m.text, act)));
  return h('article', { class: cls, 'data-kind': 'agent' },
    h('header', { class: 'msg-head' }, h('span', { class: 'msg-who', text: 'Hub' }), m.provider_label ? h('span', { text: m.provider_label }) : null),
    card);
}

export function runCard(act: Actions, r: RunDto, opts: { compact?: boolean } = {}): HTMLElement {
  const tone = runTone(r.status);
  const live = S.live.get(r.id);
  const pct = r.status === 'done' ? 100 : Math.round(100 * Math.min(1, r.current_attempt / Math.max(1, r.max_attempts)));
  const sha = r.observed_sha ?? r.result_sha;
  const card = h('article', { class: 'card run-card' + (opts.compact ? ' compact' : ''), 'data-tone': tone },
    h('div', { class: 'run-top' },
      h('span', { class: 'run-id', text: r.id }),
      h('span', { class: 'vendor-tag', 'data-vendor': r.vendor, text: vendorLabel(r.vendor) }),
      r.model ? h('span', { class: 'vendor-tag', text: r.model }) : null,
      h('span', { class: 'grow' }),
      h('span', { class: 'pill-tag', 'data-tone': tone, text: runLabel(r.status) + (r.status === 'needs_review' && sha ? ' · ' + short(sha) : '') })),
    h('p', { class: 'run-text', text: r.instructions }),
    live?.text ? h('p', { class: 'run-meta', text: '› ' + live.text.slice(-140) }) : null,
    r.status === 'failed' && r.detail ? h('p', { class: 'card-sub', text: r.detail }) : null,
    h('div', { class: 'run-meta' },
      h('span', { text: t('chat.attempt', { current: r.current_attempt, max: r.max_attempts }) }),
      h('span', { class: 'progress grow', 'data-tone': tone, style: '--value:' + pct + '%' }, h('i')),
      h('span', { text: r.base_branch + ' @ ' + short(r.base_sha) })),
    h('div', { class: 'run-actions' },
      button([icon('review', 'ic--sm'), r.status === 'needs_review' ? t('chat.reviewSha', { sha: short(sha) }) : t('chat.open')], () => act.openRun(r.id, true), undefined, { 'data-focus-key': 'open-' + r.id })));
  return card;
}

function overview(act: Actions): HTMLElement {
  const wrap = h('section', { class: 'welcome' },
    h('h2', { text: t('chat.globalHub') }),
    h('p', { text: t('chat.overview') }));
  const grid = h('div', { class: 'overview' });
  for (const s of visibleHubSessions()) {
    const runs = sessionRuns(s.id);
    grid.append(h('button', { type: 'button', class: 'card', onclick: () => act.selectSession(s.id), 'data-focus-key': 'ov-' + s.id },
      h('span', { class: 'card-title', text: s.name }),
      h('span', { class: 'card-sub mono', text: basename(s.repo_cwd) }),
      h('span', { class: 'stats' },
        h('span', { text: t('chat.runningCount', { count: runs.filter(r => r.status === 'running').length }) }),
        h('span', { text: t('chat.reviewCount', { count: runs.filter(r => r.status === 'needs_review').length }) }),
        h('span', { text: t('chat.verifiedCount', { count: runs.filter(r => r.status === 'done').length }) }))));
  }
  if (!grid.childElementCount) grid.append(h('p', { class: 'empty', text: t('chat.noProjects') }));
  wrap.append(grid);
  return wrap;
}

function welcome(): HTMLElement {
  return h('section', { class: 'welcome' },
    h('h2', { text: S.selected ? t('chat.startConversation') : t('chat.localPlace') }),
    h('p', { text: t('chat.welcome') }),
    h('ol', { class: 'steps' },
      h('li', { text: t('chat.registerStep') }),
      h('li', { text: t('chat.providerStep') }),
      h('li', { text: t('chat.ticketStep') })));
}

export function renderChat(api: Api, act: Actions): void {
  liveApi = api;
  liveAct = act;
  const s = selectedSession() as SessionWithTurn | undefined;
  if (s && !S.global) {
    if (s.live_turn) {
      anchorLiveTurn(s.id, s.live_turn);
      const now = Date.now();
      const prev = liveTiming.get(s.id);
      liveTiming.set(s.id, {
        turnId: s.live_turn.id,
        startedAtMs: now - Math.max(0, s.live_turn.work_secs) * 1000,
        lastActivityMs: now - Math.max(0, s.live_turn.quiet_secs) * 1000,
        seenDelta: prev?.seenDelta ?? S.live.has(s.id),
        lastLen: prev?.lastLen ?? 0,
      });
    } else if (s.live_turn === null) {
      liveTiming.delete(s.id);
      if (liveAnchor?.sessionId === s.id) liveAnchor = null;
    }
  }
  byId('crumb-project').textContent = S.global ? t('chat.allProjects') : s ? basename(s.repo_cwd) : 'Polyclave';
  byId('title').textContent = S.global ? t('chat.globalHub') : s?.name ?? t('chat.workspaceHub');

  const ticket = s ? S.tickets.filter(t => t.hub === s.id && t.status !== 'done' && t.status !== 'cancelled').slice(-1)[0] : undefined;
  const chip = byId<HTMLButtonElement>('ticket-chip');
  chip.hidden = !ticket || S.global;
  if (ticket) {
    chip.textContent = t('chat.ticketChip', { id: ticket.id, used: ticket.used, limit: ticket.limit });
    chip.dataset.tone = ticket.status === 'blocked_on_user' ? 'review' : '';
    chip.onclick = () => act.setPanel('Topology');
  }

  const scroller = byId('history-scroll');
  const atBottom = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 64;
  const queued = S.global ? [] : S.messages.filter(m => m.queued && m.source === 'user');
  const visibleMessages = S.messages.filter(m => !(m.queued && m.source === 'user'));
  const tray = byId<HTMLDetailsElement>('queued-tray');
  tray.hidden = queued.length === 0;
  if (queued.length && s) {
    byId('queued-count').textContent = String(queued.length);
    updateQueuedTurnAge(s.id);
    byId('queued-list').replaceChildren(...queued.map((m, idx) => {
      const reviewer = isReviewer(m);
      const sender = t(reviewer ? 'conversation.mergeReviewer' : 'conversation.you');
      return h('li', { class: 'queued-item' + (reviewer ? ' queued-item--reviewer' : '') },
        h('div', { class: 'queued-body' },
          h('div', { class: 'queued-meta' },
            h('span', { class: 'queued-sender', text: sender }),
            h('span', { class: 'queued-pill', text: '#' + (idx + 1) })),
          h('div', { class: 'queued-text', text: m.text })),
        button(t('conversation.withdraw'), () => {
          void api.withdrawMessage(s.id, m.id).then(async ({ text }) => {
            // The server has already withdrawn it, so put the words back in the
            // composer before anything that can fail: a rejected refresh must not
            // cost the person what they wrote.
            const composer = byId<HTMLTextAreaElement>('prompt');
            composer.value = text;
            composer.focus();
            growPrompt();
            act.tell(t('conversation.withdrawn'), 'info');
            await act.refresh();
          }).catch(act.problem);
        }, 'btn-ghost queued-withdraw', { 'data-focus-key': 'withdraw-' + m.id }));
    }));
  } else {
    byId('queued-list').replaceChildren();
    const sub = tray.querySelector<HTMLElement>('.queued-sub');
    if (sub) sub.textContent = t('conversation.sendsAfterTurn');
  }
  const history = byId('history');
  withFocusPreserved(history, () => {
    history.replaceChildren();
    if (S.global) { history.append(overview(act)); return; }
    if (!visibleMessages.length && !sessionRuns().length) { history.append(welcome()); return; }
    const messages = visibleMessages.slice().sort((a, b) => (a.created_at ?? '').localeCompare(b.created_at ?? ''));
    for (let i = 0; i < messages.length;) {
      const message = messages[i];
      if (!message) break;
      if (message.source !== 'host') { history.append(messageNode(api, act, message)); i++; continue; }
      const group: HubMessage[] = [];
      while (i < messages.length) {
        const next = messages[i];
        if (!next || next.source !== 'host') break;
        group.push(next); i++;
      }
      const first = group[0];
      if (!first) break;
      if (group.length === 1) history.append(messageNode(api, act, first));
      else {
        const details = h('details', { class: 'host-group' },
          h('summary', { text: t('conversation.hostNotices', { count: group.length }) }),
          ...group.map(m => messageNode(api, act, m)));
        const groupKey = (S.selected ?? '') + ':' + group.map(m => m.id).join(',');
        details.open = expandedHostGroups.has(groupKey);
        details.addEventListener('toggle', () => {
          if (details.open) expandedHostGroups.add(groupKey);
          else expandedHostGroups.delete(groupKey);
        });
        history.append(details);
      }
    }
  });

  renderLive();
  if (atBottom) scroller.scrollTop = scroller.scrollHeight;

  // Composer chrome
  const prompt = byId<HTMLTextAreaElement>('prompt');
  prompt.disabled = S.global || !s;
  prompt.placeholder = S.global ? t('chat.chooseHub') : s ? t('chat.messagePlaceholder', { name: s.name }) : t('chat.registerProject');
  byId<HTMLButtonElement>('send').disabled = S.global || !s;
  const pill = byId<HTMLButtonElement>('model-pill');
  pill.replaceChildren(h('span', { class: 'label', text: currentModelLabel() }), icon('chevronDown', 'ic--sm'));
  pill.disabled = !s || S.global;
  const verified = S.memory.filter(m => m.status === 'verified').length;
  byId('memory-chip').replaceChildren(icon('memory', 'ic--sm'), h('span', { text: t('chat.memoryCount', { count: verified }) }));
  const vendor = vendorOf(s ? s.profile_id + ' ' + s.provider_model : '');
  const usage = S.usage.find(u => vendorOf(u.vendor) === vendor);
  const ctx = usage?.context ?? null;
  byId('vial-label').textContent = (ctx ? compact(ctx) : '—') + ' / 512K';
  byId('vial-wrap').title = ctx ? t('chat.contextTitle', { count: ctx.toLocaleString() }) : t('chat.contextUnreported');
  document.dispatchEvent(new CustomEvent('pc-context', { detail: ctx ? ctx / 512000 : 0 }));
}

/** Update only the live turn (called on every delta, so it never rebuilds history). */
export function renderLive(): void {
  const sid = S.selected && !S.global ? S.selected : null;
  const s = sid ? (selectedSession() as SessionWithTurn | undefined) : undefined;
  const streamLive = sid ? S.live.get(sid) : undefined;
  const serverTurn = sid && s?.live_turn ? s.live_turn : null;
  if (sid && streamLive) {
    const len = streamLive.text.length + streamLive.reasoning.length;
    const prev = liveTiming.get(sid);
    const now = Date.now();
    if (!prev) {
      liveTiming.set(sid, { turnId: serverTurn?.id ?? 0, startedAtMs: now, lastActivityMs: now, seenDelta: true, lastLen: len });
    } else {
      prev.seenDelta = true;
      if (len > prev.lastLen) {
        prev.lastActivityMs = now;
        prev.lastLen = len;
      }
    }
  } else if (sid && !streamLive) {
    const prev = liveTiming.get(sid);
    if (serverTurn) {
      if (!prev) {
        const now = Date.now();
        liveTiming.set(sid, {
          turnId: serverTurn.id,
          startedAtMs: now - Math.max(0, serverTurn.work_secs) * 1000,
          lastActivityMs: now - Math.max(0, serverTurn.quiet_secs) * 1000,
          seenDelta: false,
          lastLen: 0,
        });
      } else {
        prev.seenDelta = false;
      }
    } else if (prev?.seenDelta) {
      liveTiming.delete(sid);
    }
  }
  const active = Boolean(streamLive || serverTurn);
  const box = byId('live');
  box.hidden = !active;
  byId('cancel').hidden = !active;
  const think = byId<HTMLDetailsElement>('live-think');
  if (!active || !sid) {
    liveAnchor = null;
    clearLiveDom(think);
    return;
  }
  if (serverTurn) anchorLiveTurn(sid, serverTurn);
  else if (liveAnchor && liveAnchor.sessionId !== sid) liveAnchor = null;
  ensureLiveControls();
  updateLiveTimingDisplay(sid);
  const tray = document.getElementById('queued-tray');
  if (tray && !tray.hidden) updateQueuedTurnAge(sid);
  const reasoning = streamLive?.reasoning ?? '';
  const text = streamLive?.text ?? '';
  think.hidden = !reasoning;
  byId('live-reasoning').textContent = reasoning;
  byId('live-state').textContent = text ? t('conversation.writing') : t('conversation.thinking');
  const stream = byId('stream');
  if (stream.textContent !== text) stream.textContent = text;
}
