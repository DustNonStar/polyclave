import { t, applyStaticI18n, onLangChange } from './i18n.js';
import './motion/index.js';
import { bootstrap, follow, reconnect, Unauthorized } from './api/sse.js';
import type { Frame } from './api/sse.js';
import { api as makeApi } from './api/client.js';
import { S, attentionPrGates, awaitingCouncils, hiddenProject, hubSessions, isSessionVisible, needsReview, selectedSession, visibleHubSessions } from './state/store.js';
import type { Actions, Panel, Pane } from './state/store.js';
import type { SessionDto } from './generated/proto.js';
import { byId, growPrompt } from './views/elements.js';
import { icon, setIcon } from './views/icons.js';
import { loadCollapsed, renderSidebar } from './views/sidebar.js';
import { renderChat, renderLive } from './views/chat.js';
import { mountModelSelect, renderModelSelect, showModelMenu } from './views/model-select.js';
import { layoutTopology, renderInspector } from './views/inspector.js';
import { renderStatus } from './views/statusbar.js';
import { openSettings } from './views/settings.js';
import { registerProject, tokenDialog } from './views/flows.js';

const api = makeApi(() => S.connection);
const stop = new AbortController();
const root = byId('app');
let reviewing = false;
let noticeTimer = 0;
let hiddenSeq = 0;
let syncSeq = 0;
let appliedSeq = 0;
let appliedMsgSeq = 0;

const LAST_SELECTED_KEY = 'pc-selected';
const recentVisible: string[] = [];
try {
  const saved = localStorage.getItem(LAST_SELECTED_KEY);
  if (saved) recentVisible.push(saved);
} catch { /* storage unavailable */ }

function rememberVisibleSelection(id: string): void {
  if (recentVisible[0] === id) return;
  const idx = recentVisible.indexOf(id);
  if (idx !== -1) recentVisible.splice(idx, 1);
  recentVisible.unshift(id);
  if (recentVisible.length > 16) recentVisible.length = 16;
  try { localStorage.setItem(LAST_SELECTED_KEY, id); } catch { /* storage unavailable */ }
}

function pickVisibleSession(visible: SessionDto[]): SessionDto | undefined {
  for (const id of recentVisible) {
    const match = visible.find(s => s.id === id);
    if (match) return match;
  }
  return visible.find(s => s.role === 'hub') ?? visible[0];
}

/** Ensure S.selected points to a visible Hub session, or fall back to Global Hub. */
function ensureVisibleSelection(): boolean {
  if (S.global) return false;
  const visible = visibleHubSessions();
  if (S.selected && visible.some(s => s.id === S.selected)) {
    rememberVisibleSelection(S.selected);
    return false;
  }
  const prev = S.selected;
  const next = pickVisibleSession(visible);
  S.messages = [];
  S.memory = [];
  S.activeRun = null;
  S.fileText = null;
  S.fileError = '';
  if (next) {
    S.selected = next.id;
    rememberVisibleSelection(next.id);
    return next.id !== prev;
  }
  S.selected = null;
  if (hubSessions().length > 0) S.global = true;
  return false;
}

/* ---------- theme ---------- */
function setTheme(light: boolean): void {
  document.documentElement.dataset.theme = light ? 'light' : 'dark';
  try { localStorage.setItem('pc-theme', light ? 'light' : 'dark'); } catch { /* storage unavailable */ }
  const b = byId('theme');
  setIcon(b, light ? 'moon' : 'sun');
  b.setAttribute('aria-label', light ? t('theme.dark') : t('theme.light'));
  b.title = light ? t('theme.switchToDark') : t('theme.switchToLight');
}
let storedTheme: string | null = null;
try { storedTheme = localStorage.getItem('pc-theme'); } catch { /* ignore */ }
setTheme(storedTheme === 'light');

/* ---------- actions shared with views ---------- */
const act: Actions = {
  selectSession(id) {
    if (!isSessionVisible(id)) {
      if (S.sessions.some(s => s.id === id && hiddenProject(s.repo_cwd))) {
        act.tell(t('app.projectHiddenInSettings'), 'info');
      }
      return;
    }
    S.global = false; S.selected = id; S.activeRun = null; S.fileText = null; S.fileError = ''; S.memFilter = 'all';
    rememberVisibleSelection(id);
    act.setPane('chat');
    void loadSession().catch(act.problem);
  },
  selectGlobal() {
    S.global = true; S.activeRun = null; S.messages = [];
    act.setPane('chat'); act.rerender();
  },
  openRun(id, focusPanel = false) {
    const run = S.runs.find(r => r.id === id);
    const runSession = run ? S.sessions.find(s => s.id === run.hub_session_id) : undefined;
    if (run && (hiddenProject(run.repo_cwd) || (runSession && hiddenProject(runSession.repo_cwd)))) {
      act.tell(t('app.projectHiddenInSettings'), 'info');
      return;
    }
    if (run && (run.hub_session_id !== S.selected || S.global) && isSessionVisible(run.hub_session_id)) {
      S.selected = run.hub_session_id;
      S.global = false;
      rememberVisibleSelection(run.hub_session_id);
      void loadSession().catch(act.problem);
    }
    S.activeRun = id; S.panel = 'Review';
    if (focusPanel) act.setPane('inspect');
    act.rerender();
  },
  setPanel(p: Panel) {
    S.panel = p;
    if (root.dataset.pane !== 'inspect' && matchMedia('(max-width: 859px)').matches) act.setPane('inspect');
    void renderInspector(api, act).catch(act.problem);
  },
  setPane(p: Pane) {
    S.pane = p; root.dataset.pane = p;
    for (const b of root.querySelectorAll<HTMLElement>('.mobile-nav button')) b.setAttribute('aria-pressed', String(b.dataset.pane === p));
    if (p === 'inspect') requestAnimationFrame(layoutTopology);
  },
  rerender() {
    renderSidebar(act); renderChat(api, act); renderModelSelect(); renderStatus();
    void renderInspector(api, act).catch(act.problem);
  },
  tell(message, tone = 'error') {
    byId('announcement').textContent = message;
    const n = byId('notice');
    n.dataset.tone = tone; n.replaceChildren(icon(tone === 'error' ? 'fail' : 'check', 'ic--sm'), document.createTextNode(message));
    n.hidden = false;
    clearTimeout(noticeTimer);
    noticeTimer = window.setTimeout(() => { n.hidden = true; }, tone === 'error' ? 8000 : 3200);
  },
  problem(e) { act.tell(e instanceof Error ? e.message : t('app.operationIncomplete')); },
  async hideProject(repo_cwd, hidden) {
    const seq = ++hiddenSeq;
    try {
      const next = await api.setProjectHidden(repo_cwd, hidden);
      if (seq === hiddenSeq) {
        hiddenSeq++;
        S.hiddenProjects = next;
        if (ensureVisibleSelection()) {
          await loadSession();
        } else {
          act.rerender();
        }
      }
      act.tell(t(hidden ? 'settings.projectHidden' : 'settings.projectShown'), 'info');
    } catch (e) { act.problem(e); throw e; }
  },
  async deleteProject(repo_cwd) {
    const result = await api.deleteProject(repo_cwd);
    ++hiddenSeq;
    appliedSeq = ++syncSeq;
    const removed = new Set(S.sessions.filter(s => s.repo_cwd === repo_cwd).map(s => s.id));
    const removedRuns = new Set(S.runs.filter(run => run.repo_cwd === repo_cwd).map(run => run.id));
    S.sessions = S.sessions.filter(s => s.repo_cwd !== repo_cwd);
    S.hiddenProjects = S.hiddenProjects.filter(repo => repo !== repo_cwd);
    S.runs = S.runs.filter(run => run.repo_cwd !== repo_cwd);
    S.prGates = S.prGates.filter(gate => !removedRuns.has(gate.run_id));
    S.tickets = S.tickets.filter(ticket => ticket.repo !== repo_cwd);
    S.councils = S.councils.filter(council => council.repo_cwd !== repo_cwd);
    for (const id of removed) S.live.delete(id);
    for (const id of removedRuns) { S.live.delete(id); S.details.delete(id); }
    if (!S.global && S.selected && removed.has(S.selected)) {
      if (ensureVisibleSelection()) { act.rerender(); await loadSession().catch(act.problem); }
      else { S.global = true; act.rerender(); }
    } else act.rerender();
    if (result.cleanup_errors.length) act.tell(result.cleanup_errors.join(' · '));
  },
  refresh: () => sync(),
};

/* ---------- data ---------- */
async function loadSession(): Promise<void> {
  if (!S.connection || S.global || !S.selected || !isSessionVisible(S.selected)) {
    if (S.selected && !isSessionVisible(S.selected)) {
      S.messages = [];
      S.memory = [];
    }
    act.rerender();
    return;
  }
  const id = S.selected;
  const [messages, memory] = await Promise.all([api.messages(id), api.memory(id).catch(() => [])]);
  if (S.selected !== id || S.global || !isSessionVisible(id)) return;
  S.messages = messages; S.memory = memory;
  act.rerender();
}

async function sync(): Promise<void> {
  if (!S.connection) return;
  const mySyncSeq = ++syncSeq;
  const myHiddenSeq = hiddenSeq;
  const [sessions, runs, profiles, tickets, usage, councils, prGates, pause, devices, meshNodes, meshLimits, notificationChannels, evolutionSuggestions, localSkills, rolePresets, reviewPolicy, hiddenProjects] = await Promise.all([
    api.sessions(), api.runs(), api.profiles(), api.tickets().catch(() => S.tickets), api.usage().catch(() => S.usage),
    api.councils().catch(() => S.councils), api.prGates().catch(() => S.prGates), api.pauseState().catch(() => S.pause),
    api.devices().catch(() => S.devices), api.meshNodes().catch(() => S.meshNodes), api.meshLimits().catch(() => S.meshLimits), api.notificationChannels().catch(() => S.notificationChannels),
    api.evolutionSuggestions().catch(() => S.evolutionSuggestions), api.localSkills().catch(() => S.localSkills),
    api.rolePresets().catch(() => S.rolePresets), api.reviewPolicy().catch(() => S.reviewPolicy), api.hiddenProjects().catch(() => S.hiddenProjects),
  ]);
  if (mySyncSeq <= appliedSeq) return;
  appliedSeq = mySyncSeq;
  if (myHiddenSeq === hiddenSeq) S.hiddenProjects = hiddenProjects;
  S.sessions = sessions; S.runs = runs; S.profiles = profiles; S.tickets = tickets; S.usage = usage;
  S.councils = councils; S.prGates = prGates; S.pause = pause;
  S.devices = devices; S.meshNodes = meshNodes; S.meshLimits = meshLimits; S.notificationChannels = notificationChannels;
  S.evolutionSuggestions = evolutionSuggestions; S.localSkills = localSkills;
  if (Array.isArray(rolePresets)) S.rolePresets = rolePresets;
  if (reviewPolicy && Array.isArray(reviewPolicy.blind_seats)) S.reviewPolicy = reviewPolicy;
  ensureVisibleSelection();
  if (!S.global && S.selected && isSessionVisible(S.selected)) {
    const id = S.selected;
    const [messages, memory] = await Promise.all([api.messages(id), api.memory(id).catch(() => S.memory)]);
    if (mySyncSeq <= appliedMsgSeq) return;
    appliedMsgSeq = mySyncSeq;
    if (S.selected === id && !S.global && isSessionVisible(id)) {
      S.messages = messages; S.memory = memory;
    }
  } else {
    appliedMsgSeq = Math.max(appliedMsgSeq, mySyncSeq);
    S.messages = []; S.memory = [];
  }
  act.rerender();
  const waiting = needsReview().some(r => S.global || r.hub_session_id === S.selected);
  if (waiting && !reviewing) document.dispatchEvent(new Event('pc-review'));
  if (!waiting && reviewing && !S.live.size) document.dispatchEvent(new Event('pc-idle'));
  reviewing = waiting;
}

let pending = 0;
function queueSync(): void {
  if (pending) return;
  pending = window.setTimeout(() => { pending = 0; void sync().catch(act.problem); }, 60);
}

type AgentFrame = { run_id: string; message: { kind: string; text?: string; success?: boolean } };
async function frame(f: Frame): Promise<void> {
  if (f.event === 'resync_required') {
    // The stream lost its place: drop every transient delta and re-read the
    // snapshot, so nothing from the old connection is shown as if it were live.
    S.live.clear();
    if (S.selected) renderLive();
    renderSidebar(act); renderStatus();
    await sync();
    return;
  }
  if (f.event === 'change') { queueSync(); return; }
  if (f.event !== 'agent') return;
  const e = f.data as AgentFrame;
  const id = e.run_id;
  const kind = e.message.kind;
  if (kind === 'text_delta' || kind === 'reasoning_delta') {
    const live = S.live.get(id) ?? { text: '', reasoning: '' };
    const first = !S.live.has(id);
    if (kind === 'text_delta') live.text += e.message.text ?? ''; else live.reasoning += e.message.text ?? '';
    S.live.set(id, live);
    if (id === S.selected && !S.global) {
      renderLive();
      if (kind === 'text_delta') document.dispatchEvent(new Event('pc-stream'));
      else if (first) document.dispatchEvent(new Event('pc-start'));
      const scroller = byId('history-scroll');
      if (scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 120) scroller.scrollTop = scroller.scrollHeight;
    } else if (first) document.dispatchEvent(new Event('pc-stream'));
    if (first) { renderSidebar(act); renderStatus(); }
    return;
  }
  if (kind === 'finished') {
    S.live.delete(id);
    if (id === S.selected) renderLive();
    if (!S.live.size) document.dispatchEvent(new Event(reviewing ? 'pc-review' : 'pc-idle'));
    renderSidebar(act); renderStatus();
    if (e.message.success === false && id === S.selected) act.tell(t('app.turnIncomplete'));
    queueSync();
  }
}

/* ---------- static controls ---------- */
setIcon(byId('register'), 'plus');
setIcon(byId('usage'), 'gear', t('settings.usageAndLimits'));
byId('global-hub').prepend(icon('globe', 'ic--sm'));
byId('global-hub').querySelector('.dot')?.remove();
setIcon(byId('send'), 'send');
setIcon(byId('cancel'), 'stop');
byId('live-think').querySelector('summary')?.append(icon('chevronDown', 'ic--sm'));

byId('theme').addEventListener('click', () => setTheme(document.documentElement.dataset.theme !== 'light'));
byId('register').addEventListener('click', () => registerProject(api, act));
byId('global-hub').addEventListener('click', () => act.selectGlobal());
byId('needs-you').addEventListener('click', () => {
  // An exact-SHA approval comes first: it is the one decision that goes stale
  // while it waits, and older failed Runs must not bury it.
  const approval = attentionPrGates().find(g => g.status === 'awaiting_human_approval');
  if (approval) { S.activePrGate = approval.id; S.reviewView = 'pr_gates'; act.setPanel('Review'); return; }
  const firstRun = needsReview()[0];
  if (firstRun) { S.reviewView = 'runs'; act.openRun(firstRun.id, true); return; }
  const firstCouncil = awaitingCouncils()[0];
  if (firstCouncil) { S.activeCouncil = firstCouncil.id; S.reviewView = 'council'; act.setPanel('Review'); return; }
  const firstGate = attentionPrGates()[0];
  if (firstGate) { S.activePrGate = firstGate.id; S.reviewView = 'pr_gates'; act.setPanel('Review'); return; }
  act.tell(t('app.nothingToReview'), 'info');
});
byId('pause-toggle').addEventListener('click', () => {
  const b = byId<HTMLButtonElement>('pause-toggle');
  b.disabled = true;
  const op = S.pause.paused ? api.resume() : api.pause('Paused from Polyclave UI');
  void op.then(state => {
    S.pause = state;
    act.tell(state.paused ? t('app.hostPaused') : t('app.hostResumed'), 'info');
    return sync();
  }).catch(act.problem).finally(() => { b.disabled = false; });
});
byId('usage').addEventListener('click', () => {
  void api.usage().then(v => { S.usage = v; renderStatus(); }).catch(() => {}).finally(() => openSettings(api, act, setTheme));
});
for (const b of root.querySelectorAll<HTMLButtonElement>('.mobile-nav button')) b.addEventListener('click', () => act.setPane((b.dataset.pane ?? 'chat') as Pane));
byId('model-pill').addEventListener('click', () => showModelMenu());
byId('memory-chip').addEventListener('click', () => act.setPanel('Memory'));
byId('auto').addEventListener('click', () => {
  const b = byId('auto');
  const on = b.getAttribute('aria-pressed') !== 'true';
  b.setAttribute('aria-pressed', String(on));
  b.textContent = on ? t('composer.auto') : t('composer.manual');
  b.title = on ? t('composer.autoTitle') : t('composer.manualTitle');
});

const prompt = byId<HTMLTextAreaElement>('prompt');
const reviewerToggle = document.createElement('button');
reviewerToggle.type = 'button';
reviewerToggle.id = 'reviewer-toggle';
reviewerToggle.className = 'pill reviewer-toggle';
reviewerToggle.dataset.i18n = 'composer.sendAsReviewer';
reviewerToggle.textContent = t('composer.sendAsReviewer');
reviewerToggle.setAttribute('aria-pressed', 'false');
reviewerToggle.addEventListener('click', () => reviewerToggle.setAttribute('aria-pressed', String(reviewerToggle.getAttribute('aria-pressed') !== 'true')));
prompt.after(reviewerToggle);
const grow = growPrompt;
prompt.addEventListener('input', grow);
prompt.addEventListener('keydown', e => {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); byId<HTMLFormElement>('compose').requestSubmit(); }
});
byId('compose').addEventListener('submit', e => {
  e.preventDefault();
  const text = prompt.value.trim();
  const s = selectedSession();
  if (!text || !s || S.global) return;
  if (!S.connection) { act.tell(t('connection.connectFirst')); return; }
  const reviewer = reviewerToggle.getAttribute('aria-pressed') === 'true';
  reviewerToggle.setAttribute('aria-pressed', 'false');
  void api.send(s.id, text, reviewer).then(() => {
    if (prompt.value.trim() === text) { prompt.value = ''; grow(); }
    if (!S.live.has(s.id)) { S.live.set(s.id, { text: '', reasoning: '' }); renderLive(); }
    document.dispatchEvent(new Event('pc-start'));
    queueSync();
  }).catch(act.problem);
});
byId('cancel').addEventListener('click', () => {
  if (S.selected) void api.cancelTurn(S.selected).then(() => act.tell(t('conversation.stoppingTurn'), 'info')).catch(act.problem);
});

mountModelSelect(o => {
  const s = selectedSession();
  if (!s) return;
  void api.switchProfile(s.id, o.profile.id, o.model).then(() => { act.tell(t('app.model', { model: o.label }), 'info'); return sync(); }).catch(act.problem);
});

function setConnectionText(key: 'connection.credentialRejected' | 'connection.unreachable' | 'connection.connected' | 'connection.disconnected'): void {
  const connection = byId('connection');
  connection.dataset.i18n = key;
  connection.textContent = t(key);
}

/* ---------- start ---------- */
applyStaticI18n();
byId('auto').textContent = t('composer.auto');
onLangChange(() => {
  applyStaticI18n();
  setTheme(document.documentElement.dataset.theme === 'light');
  setIcon(byId('usage'), 'gear', t('settings.usageAndLimits'));
  const auto = byId('auto');
  const on = auto.getAttribute('aria-pressed') === 'true';
  auto.textContent = on ? t('composer.auto') : t('composer.manual');
  auto.title = on ? t('composer.autoTitle') : t('composer.manualTitle');
  act.rerender();
  if (byId<HTMLDialogElement>('modal').open && document.getElementById('set-language')) {
    const main = document.querySelector<HTMLElement>('.settings-main');
    const scroll = main?.scrollTop ?? 0;
    openSettings(api, act, setTheme);
    const updated = document.querySelector<HTMLElement>('.settings-main');
    if (updated) updated.scrollTop = scroll;
    document.querySelector<HTMLButtonElement>('#set-language [aria-checked="true"]')?.focus({ preventScroll: true });
  }
});
loadCollapsed();
act.rerender();
/**
 * A restarted daemon rotates the loopback token, so a `401` is not a network
 * blip: re-read the connection once, and if that changes, drop every transient
 * delta and snapshot again with the new credential. Otherwise ask the person to
 * pair or paste a token — never keep retrying a dead one.
 */
async function recoverAuth(): Promise<boolean> {
  S.live.clear();
  if (S.selected) renderLive();
  renderSidebar(act); renderStatus();
  const next = await reconnect().catch(() => null);
  const changed = next !== null && (S.connection === null || next.bearer !== S.connection.bearer || next.origin !== S.connection.origin);
  if (!next || !changed) {
    setConnectionText('connection.credentialRejected');
    renderStatus(); tokenDialog(act);
    return false;
  }
  S.connection = next;
  try { await sync(); } catch { setConnectionText('connection.unreachable'); renderStatus(); return false; }
  S.online = true;
  setConnectionText('connection.connected');
  renderStatus(); renderSidebar(act);
  return true;
}

function startFollow(): void {
  if (!S.connection || stop.signal.aborted) return;
  S.live.clear();
  if (S.selected) renderLive();
  void follow(S.connection, frame, stop.signal).catch(async (e: unknown) => {
    if (e instanceof Unauthorized && await recoverAuth()) {
      startFollow();
    }
  });
}

void (async () => {
  try { S.connection = await bootstrap(); } catch (e) { act.problem(e); }
  if (!S.connection) {
    setConnectionText('connection.disconnected');
    renderStatus(); tokenDialog(act); return;
  }
  try { await sync(); } catch (e) {
    if (e instanceof Unauthorized && await recoverAuth()) { startFollow(); return; }
    setConnectionText('connection.unreachable'); act.problem(e); renderStatus(); return;
  }
  S.online = true;
  setConnectionText('connection.connected');
  renderStatus(); renderSidebar(act);
  startFollow();
})();
window.addEventListener('pagehide', () => stop.abort(), { once: true });
