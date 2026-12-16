import { t, getLangPref, setLangPref } from '../i18n.js';
// Settings · Usage & limits: provider quotas, local usage, context vial, motion, theme and native keychain.
import { native } from '../api/sse.js';
import type { Api, Profile } from '../api/client.js';
import type { ClientKind, NotificationChannelKind, RolePresetDto, Vendor, ReasoningEffort, ReviewMode, RepoScmSettingDto } from '../generated/proto.js';
import { S, hubSessions, hiddenProject, uniqueProjectLabels, vendorLabel } from '../state/store.js';
import type { Actions } from '../state/store.js';
import { button, compact, h } from './elements.js';
import { openDialog, segmented, textField, selectField } from './dialog.js';
import { icon } from './icons.js';
import { renderPairingMatrix } from './qr.js';
import { VENDORS, usageFor } from './statusbar.js';
import type { Intensity } from '../motion/spring.js';

type KeyStatus = { configured: boolean; masked_tail: string | null };
const VENDOR_COLOR: Record<string, string> = { claude: 'var(--v-claude)', codex: '#5b89d6', gemini: 'var(--v-gemini)', deepseek: 'var(--v-deepseek)' };

function meter(label: string, value: number | null, vendor: string): HTMLElement {
  const known = value !== null;
  return h('div', { class: 'meter', 'data-unavailable': String(!known) },
    h('div', { class: 'm-top' }, h('span', { text: label }), h('b', { text: known ? Math.round(value) + '%' : t('settings.notReported') })),
    h('div', { class: 'bar' }, known ? h('i', { style: `--value:${value}%;--vendor:${VENDOR_COLOR[vendor] ?? 'var(--blue)'}`, 'data-high': String(value >= 80) }) : null));
}

function vendorCards(): HTMLElement {
  const grid = h('div', { class: 'vendor-cards' });
  for (const v of VENDORS) {
    const u = usageFor(v.id);
    const five = typeof u?.five_hour === 'number' ? u.five_hour : null;
    const week = typeof u?.weekly === 'number' ? u.weekly : null;
    const card = h('article', { class: 'card vendor-card' },
      h('div', { class: 'v-head' }, h('span', { class: 'dot', style: 'background:' + (VENDOR_COLOR[v.id] ?? 'var(--blue)') }), h('span', { class: 'v-name', text: v.name }), h('small', { text: u ? t('settings.localLedger') : t('settings.noData') })));
    if (v.id === 'deepseek') {
      card.append(h('div', { class: 'meter' }, h('div', { class: 'm-top' }, h('span', { text: t('settings.balance') }), h('b', { text: typeof u?.balance === 'number' ? '¥' + u.balance.toFixed(2) : t('settings.notReported') }))));
    } else {
      card.append(meter(t('settings.fiveHour'), five, v.id), meter(t('settings.weeklyLimit'), week, v.id));
    }
    card.append(h('div', { class: 'v-stats' },
      h('span', null, h('b', { text: u?.tokens ? compact(u.tokens) : '—' }), t('settings.tokensSuffix')),
      h('span', null, h('b', { text: typeof u?.cost === 'number' ? u.cost.toFixed(2) : '—' }), t('settings.costSuffix')),
      h('span', null, h('b', { text: u?.turns ? String(u.turns) : '—' }), t('settings.turnsSuffix'))));
    grid.append(card);
  }
  return grid;
}

function usageBars(): HTMLElement {
  const series = S.usage.map(u => u.series ?? []).filter(s => s.length);
  const bars = h('div', { class: 'bars', role: 'img' });
  let caption: string;
  if (series.length) {
    const hours = Array.from({ length: 24 }, (_, i) => series.reduce((n, s) => n + (s[s.length - 24 + i] ?? 0), 0));
    const max = Math.max(1, ...hours);
    hours.forEach((v, i) => bars.append(h('div', { class: 'bar-col', title: t('settings.tokens', { value: v.toLocaleString() }) }, h('i', { style: '--amount:' + (100 * v / max).toFixed(1) + '%' }), h('span', { text: i % 6 === 0 ? String(i - 23) + 'h' : '' }))));
    caption = t('settings.hourlyCaption');
  } else {
    const values = VENDORS.map(v => ({ v, n: usageFor(v.id)?.tokens ?? 0 }));
    const max = Math.max(1, ...values.map(x => x.n));
    for (const { v, n } of values) {
      bars.append(h('div', { class: 'bar-col', title: v.name + ': ' + (n ? t('settings.tokens', { value: n.toLocaleString() }) : t('settings.noData')) },
        h('i', { style: `--amount:${n ? Math.max(2, 100 * n / max).toFixed(1) : 1}%;--vendor:${VENDOR_COLOR[v.id]}` }), h('span', { text: v.name + (n ? ' · ' + compact(n) : '') })));
    }
    caption = t('settings.providerCaption');
  }
  bars.setAttribute('aria-label', caption);
  return h('div', { class: 'bars-24' }, bars, h('p', { class: 'field-hint', text: caption }));
}

function keyRows(act: Actions): HTMLElement {
  const rt = native();
  const wrap = h('div', { class: 'key-list', style: 'display:grid;gap:12px' });
  const apiProfiles: Profile[] = S.profiles.filter(p => p.kind === 'openai_compat' || p.kind === 'anthropic_compat');
  if (!rt) { wrap.append(h('p', { class: 'empty', text: t('settings.keysBrowser') })); return wrap; }
  if (!apiProfiles.length) { wrap.append(h('p', { class: 'empty', text: t('settings.keysEmpty') })); return wrap; }
  for (const p of apiProfiles) {
    const status = h('span', { class: 'key-status', text: t('settings.checkingKeychain') });
    const show = (s: KeyStatus) => { status.textContent = s.configured ? t('settings.configured', { tail: s.masked_tail ?? '' }) : t('settings.notConfigured'); status.dataset.ok = String(s.configured); };
    void rt.core.invoke<KeyStatus>('key_status', { profile: p.id }).then(show).catch(() => { status.textContent = t('settings.keychainUnavailable'); });
    const [fieldL, field] = textField(t('settings.replaceKey', { name: p.display_name }), { type: 'password', autocomplete: 'off', mono: true, placeholder: t('settings.pasteKey') });
    field.dataset.field = 'keys.' + p.id;
    const save = button([icon('key', 'ic--sm'), t('settings.saveKey')], () => {
      const value = field.value.trim();
      field.value = '';
      if (!value) { status.textContent = t('settings.enterKey'); return; }
      void rt.core.invoke<KeyStatus>('save_key', { profile: p.id, value }).then(s => { show(s); act.tell(t('settings.keySaved', { name: p.display_name }), 'info'); })
        .catch(e => { status.textContent = typeof e === 'string' ? e : t('settings.keyNotSaved'); });
    }, 'btn-primary');
    const remove = button(t('settings.remove'), () => {
      void rt.core.invoke<KeyStatus>('delete_key', { profile: p.id }).then(show)
        .catch(() => { status.textContent = t('settings.removeKeyUnavailable'); });
    }, 'btn-danger');
    wrap.append(h('div', { class: 'card key-row' }, h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: p.display_name }), status), fieldL, h('div', { class: 'row actions' }, save, remove)));
  }
  wrap.append(h('div', { class: 'card key-row' },
    h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: t('settings.githubTitle') }), h('span', { class: 'key-status', text: t('settings.systemKeychain') })),
    h('p', { class: 'field-hint', text: t('settings.githubHint') })));
  return wrap;
}

function remoteDevicesSection(api: Api, act: Actions): HTMLElement {
  const wrap = h('div', { style: 'display:grid;gap:12px' });
  const [labelL, labelInput] = textField(t('settings.deviceLabel'), { placeholder: t('settings.myIphone'), value: 'Mobile client' });
  labelInput.dataset.field = 'devices.label';
  let kind: ClientKind = 'ios';
  const kindSeg = segmented(t('settings.devicePlatform'), ['ios', 'android'] as const, kind, v => { kind = v; }, { ios: 'iOS', android: 'Android' });
  const qrSlot = h('div', { class: 'qr-slot' });
  const showQr = () => {
    qrSlot.replaceChildren();
    if (!S.lastPairing) return;
    const link = S.lastPairing.qr_uri;
    if (!link) {
      // Without a configured Tailscale HTTPS origin there is no address the phone
      // could open, so no link and no QR are handed out.
      qrSlot.append(h('div', { class: 'card qr-box', 'data-pairing': 'no-origin' },
        h('div', { style: 'display:grid;gap:6px;min-width:0' },
          h('span', { class: 'card-title', text: t('settings.pairingUnavailable') }),
          h('p', { class: 'field-hint', text: t('settings.pairingOrigin') }),
          h('p', { class: 'field-hint', text: t('settings.ticketExpires', { time: S.lastPairing.ticket.expires_at }) }))));
      return;
    }
    qrSlot.append(h('div', { class: 'card qr-box' },
      renderPairingMatrix(link),
      h('div', { style: 'display:grid;gap:6px;min-width:0' },
        h('span', { class: 'card-title', text: t('settings.pairingTicket') }),
        h('p', { class: 'field-hint mono', style: 'overflow-wrap:anywhere', text: link, 'data-pairing': 'link' }),
        h('p', { class: 'field-hint', text: t('settings.qrExpires', { time: S.lastPairing.ticket.expires_at }) }))));
  };
  showQr();
  const genBtn = button(t('settings.createQr'), () => {
    genBtn.disabled = true;
    void api.createPairingTicket(kind, labelInput.value.trim() || 'Mobile client', 600).then(res => {
      S.lastPairing = res;
      showQr();
      act.tell(t('settings.pairingCreated'), 'info');
    }).catch(act.problem).finally(() => { genBtn.disabled = false; });
  }, 'btn-primary', { 'data-focus-key': 'create-qr' });
  wrap.append(h('div', { class: 'card', style: 'display:grid;gap:10px' },
    kindSeg, labelL, h('div', { class: 'actions' }, genBtn), qrSlot));

  const devList = h('div', { style: 'display:grid;gap:8px' });
  if (!S.devices.length) {
    devList.append(h('p', { class: 'empty', text: t('settings.noDevices') }));
  } else {
    for (const d of S.devices) {
      devList.append(h('div', { class: 'card row' },
        h('div', { class: 'grow', style: 'min-width:0' },
          h('div', { class: 'card-title', text: d.label + ' (' + d.client_kind + ')' }),
          h('p', { class: 'field-hint', text: t(d.revoked_at ? 'settings.deviceRevoked' : 'settings.deviceActive', { peer: d.peer_identity ?? t('settings.loopback') }) })),
        !d.revoked_at ? button(t('settings.revoke'), () => {
          void api.revokeDevice(d.id).then(() => act.refresh()).catch(act.problem);
        }, 'btn-danger', { 'data-focus-key': 'rev-dev-' + d.id }) : null));
    }
  }
  wrap.append(devList);
  return wrap;
}

const MESH_CONCURRENCY_MAX = 16;
const MESH_CONCURRENCY_DEFAULT = 3;

/** Concurrent mesh Runs this node may have on this host: a − n + stepper that saves each step. */
function meshConcurrency(api: Api, act: Actions, nodeId: string): HTMLElement {
  const limit = S.meshLimits.find(l => l.node_id === nodeId);
  let value = limit?.max_concurrent_runs ?? MESH_CONCURRENCY_DEFAULT;
  let active = limit?.active_runs ?? 0;
  const out = h('output', { class: 'stepper-value mono', 'aria-live': 'polite' });
  const hint = h('p', { class: 'field-hint' });
  const show = () => {
    out.textContent = String(value);
    hint.textContent = t('settings.meshHint', { active, default: MESH_CONCURRENCY_DEFAULT, max: MESH_CONCURRENCY_MAX });
    dec.disabled = value <= 1;
    inc.disabled = value >= MESH_CONCURRENCY_MAX;
  };
  const save = (next: number) => {
    if (next < 1 || next > MESH_CONCURRENCY_MAX) return;
    dec.disabled = inc.disabled = true;
    void api.setMeshConcurrency(nodeId, next)
      .then(res => {
        value = res.max_concurrent_runs; active = res.active_runs;
        S.meshLimits = S.meshLimits.filter(l => l.node_id !== nodeId).concat(res);
        act.tell(t('settings.meshSaved', { value }), 'info');
      })
      .catch(act.problem)
      .finally(show);
  };
  const dec = button('\u2212', () => save(value - 1), 'stepper-btn', { 'aria-label': t('settings.fewerRuns'), 'data-focus-key': 'mesh-dec-' + nodeId });
  const inc = button('+', () => save(value + 1), 'stepper-btn', { 'aria-label': t('settings.moreRuns'), 'data-focus-key': 'mesh-inc-' + nodeId });
  show();
  return h('div', { class: 'mesh-cap' },
    h('div', { class: 'grow', style: 'min-width:0' }, h('div', { class: 'mesh-cap-label', text: t('settings.concurrentRuns') }), hint),
    h('div', { class: 'stepper', role: 'group', 'aria-label': t('settings.meshFrom', { node: nodeId }) }, dec, out, inc));
}

function meshSection(api: Api, act: Actions): HTMLElement {
  const wrap = h('div', { style: 'display:grid;gap:10px' });
  if (!S.meshNodes.length) {
    wrap.append(h('p', { class: 'empty', text: t('settings.noMesh') }));
    return wrap;
  }
  for (const n of S.meshNodes) {
    wrap.append(h('div', { class: 'card mesh-node' },
      h('div', { class: 'row' },
        h('div', { class: 'grow', style: 'min-width:0' },
          h('div', { class: 'card-title', text: n.name + ' · ' + n.os_family + ' (' + t(n.status === 'online' ? 'settings.meshOnline' : n.status === 'offline' ? 'settings.meshOffline' : 'settings.meshRevoked') + ')' }),
          h('p', { class: 'field-hint mono', style: 'overflow-wrap:anywhere', text: t('settings.meshRepos', { endpoint: n.endpoint, repos: n.allowed_repos.join(', ') || t('settings.none') }) })),
        n.status !== 'revoked' ? button(t('settings.revoke'), () => {
          void api.revokeMeshNode(n.id).then(() => act.refresh()).catch(act.problem);
        }, 'btn-danger', { 'data-focus-key': 'rev-mesh-' + n.id }) : null),
      n.status !== 'revoked' ? meshConcurrency(api, act, n.id) : null));
  }
  return wrap;
}

function notifySection(api: Api, act: Actions): HTMLElement {
  const wrap = h('div', { style: 'display:grid;gap:10px' });
  let kind: NotificationChannelKind = 'ntfy';
  const kindSeg = segmented(t('settings.channelType'), ['ntfy', 'unified_push'] as const, kind, v => { kind = v; }, { ntfy: t('settings.selfHostedNtfy'), unified_push: 'UnifiedPush' });
  const [epL, ep] = textField(t('settings.endpoint'), { placeholder: 'http://127.0.0.1:8090', mono: true });
  const [topL, top] = textField(t('settings.topic'), { placeholder: 'polyclave', value: 'polyclave', mono: true });
  ep.dataset.field = 'notify.endpoint';
  top.dataset.field = 'notify.topic';
  const addBtn = button(t('settings.saveChannel'), () => {
    const endpoint = ep.value.trim();
    if (!endpoint) { act.tell(t('settings.endpointRequired')); return; }
    addBtn.disabled = true;
    void api.upsertNotificationChannel({ kind, label: kind === 'ntfy' ? 'Private ntfy' : 'UnifiedPush', endpoint, topic: top.value.trim() || 'polyclave', enabled: true })
      .then(() => { ep.value = ''; act.tell(t('settings.channelSaved'), 'info'); return act.refresh(); })
      .catch(act.problem).finally(() => { addBtn.disabled = false; });
  }, 'btn-primary', { 'data-focus-key': 'save-notify' });
  const testBtn = button(t('settings.testWakeup'), () => {
    testBtn.disabled = true;
    void api.testNotifications().then(r => act.tell(t('settings.delivered', { count: r.delivered }), 'info')).catch(act.problem).finally(() => { testBtn.disabled = false; });
  }, 'btn-ghost', { 'data-focus-key': 'test-notify' });
  wrap.append(h('div', { class: 'card', style: 'display:grid;gap:10px' },
    h('p', { class: 'field-hint', text: t('settings.notifyHint') }),
    kindSeg, epL, topL, h('div', { class: 'actions' }, addBtn, testBtn)));
  for (const ch of S.notificationChannels) {
    wrap.append(h('div', { class: 'card row' },
      h('div', { class: 'grow', style: 'min-width:0' },
        h('div', { class: 'card-title', text: ch.label + ' (' + ch.kind + ')' }),
        h('p', { class: 'field-hint mono', text: ch.endpoint + ' · ' + ch.topic }))));
  }
  return wrap;
}

function evolutionAndSkillsSection(api: Api, act: Actions): HTMLElement {
  const wrap = h('div', { style: 'display:grid;gap:10px' });
  wrap.append(h('div', { class: 'card', style: 'display:grid;gap:8px' },
    h('p', { class: 'field-hint', text: t('settings.evolutionHint') }),
    h('div', { class: 'actions' },
      button(t('settings.distill'), () => {
        void api.distillEvolution().then(async () => { act.tell(t('settings.distilled'), 'info'); await act.refresh(); }).catch(act.problem);
      }, 'btn-primary', { 'data-focus-key': 'distill-evo' }))));
  for (const e of S.evolutionSuggestions.slice(0, 6)) {
    wrap.append(h('div', { class: 'card', style: 'display:grid;gap:6px' },
      h('div', { class: 'row' }, h('span', { class: 'card-title grow', text: e.title }), h('span', { class: 'pill-tag', text: t(e.status === 'proposed' ? 'settings.statusProposed' : e.status === 'applied' ? 'settings.statusApplied' : e.status === 'rolled_back' ? 'settings.statusRolledBack' : 'settings.statusRejected') })),
      h('p', { class: 'field-hint', text: e.rationale }),
      h('div', { class: 'actions' },
        e.status === 'proposed' ? button(t('settings.apply'), () => { void api.applyEvolution(e.id).then(() => act.refresh()).catch(act.problem); }, 'btn-ghost') : null,
        e.status === 'applied' ? button(t('settings.rollback'), () => { void api.rollbackEvolution(e.id).then(() => act.refresh()).catch(act.problem); }, 'btn-danger') : null)));
  }
  const [nameL, nameIn] = textField(t('settings.skillName'), { placeholder: 'fast-verify', mono: true });
  const [bodyL, bodyIn] = textField(t('settings.skillInstructions'), { placeholder: t('settings.skillPlaceholder') });
  nameIn.dataset.field = 'evolution.name';
  bodyIn.dataset.field = 'evolution.body';
  wrap.append(h('div', { class: 'card', style: 'display:grid;gap:8px' },
    nameL, bodyL,
    h('div', { class: 'actions' },
      button(t('settings.saveSkill'), () => {
        if (!nameIn.value.trim() || !bodyIn.value.trim()) { act.tell(t('settings.skillRequired')); return; }
        void api.saveLocalSkill({ name: nameIn.value.trim(), description: 'Teach-Once workflow skill', body_md: bodyIn.value.trim() })
          .then(async () => { nameIn.value = ''; bodyIn.value = ''; act.tell(t('settings.skillSaved'), 'info'); await act.refresh(); })
          .catch(act.problem);
      }, 'btn-primary', { 'data-focus-key': 'save-skill' }))));
  for (const sk of S.localSkills.slice(0, 4)) {
    wrap.append(h('div', { class: 'card row' },
      h('div', { class: 'grow' }, h('div', { class: 'card-title', text: sk.name + ' · v' + sk.version + (sk.enabled ? '' : t('settings.disabledSuffix')) }), h('p', { class: 'field-hint', text: sk.description })),
      sk.supersedes_id ? button(t('settings.rollback'), () => { void api.rollbackLocalSkill(sk.id).then(() => act.refresh()).catch(act.problem); }, 'btn-ghost') : null));
  }
  return wrap;
}

function communitySection(api: Api, act: Actions): HTMLElement {
  const wrap = h('div', { class: 'card', style: 'display:grid;gap:10px' });
  const preview = h('p', { class: 'field-hint mono', text: t('settings.communityDefault') });
  wrap.append(
    h('p', { class: 'field-hint', text: t('settings.communityHint') }),
    h('div', { class: 'actions' },
      button(t('settings.communityPreview'), () => {
        void api.setCommunityOptIn(true).then(() => api.communityDraft()).then(d => {
          preview.textContent = t('settings.communityResult', { title: d.title, count: d.stripped_items, body: d.redacted_markdown.slice(0, 140) });
        }).catch(act.problem);
      }, 'btn-ghost', { 'data-focus-key': 'preview-community' })),
    preview);
  return wrap;
}

const vendors = ['codex', 'claude', 'agy', 'dsh', 'mcode'] as const;
const vendorNames: Record<Vendor, string> = { codex: vendorLabel('codex'), claude: vendorLabel('claude'), agy: vendorLabel('agy'), dsh: vendorLabel('dsh'), mcode: vendorLabel('mcode') };
const efforts = ['default', 'low', 'medium', 'high', 'xhigh', 'max'] as const;

function presetFields(preset: RolePresetDto, prefix: string, key: string): { element: HTMLElement; read: () => RolePresetDto } {
  const [vendorL, vendor] = selectField(t('settings.fieldVendor', { role: prefix }), vendors, preset.vendor, vendorNames);
  const [modelL, model] = textField(t('settings.fieldModel', { role: prefix }), { value: preset.model ?? '', placeholder: t('settings.default') });
  const [effortL, effort] = selectField(t('settings.fieldEffort', { role: prefix }), efforts, preset.reasoning_effort ?? 'default', { default: t('settings.effortDefault'), low: t('settings.effortLow'), medium: t('settings.effortMedium'), high: t('settings.effortHigh'), xhigh: t('settings.effortXhigh'), max: t('settings.effortMax') });
  vendor.dataset.field = key + '.vendor';
  model.dataset.field = key + '.model';
  effort.dataset.field = key + '.effort';
  return { element: h('div', { style: 'display:grid;gap:10px;min-width:0' }, vendorL, modelL, effortL), read: () => ({ ...preset, vendor: vendor.value as Vendor, model: model.value.trim() || null, reasoning_effort: effort.value === 'default' ? null : effort.value as ReasoningEffort }) };
}

function rolePresetsSection(api: Api, act: Actions): HTMLElement {
  const wrap = h('div', { style: 'display:grid;gap:10px;min-width:0' });
  for (const role of ['hub', 'worker', 'reviewer'] as const) {
    const label = role === 'hub' ? t('settings.roleHub') : role === 'worker' ? t('settings.roleWorker') : t('settings.roleReviewer');
    const preset = S.rolePresets.find(p => p.role === role) ?? { role, vendor: 'codex' as const, model: null, reasoning_effort: null, updated_at: '' };
    const fields = presetFields(preset, label, 'role-presets.' + role);
    const save = button(t('settings.saveRole', { role: label }), () => {
      save.disabled = true;
      void api.saveRolePreset(fields.read()).then(saved => { S.rolePresets = S.rolePresets.filter(p => p.role !== role).concat(saved); act.tell(t('settings.roleSaved', { role: label }), 'info'); }).catch(act.problem).finally(() => { save.disabled = false; });
    }, 'btn-primary');
    wrap.append(h('div', { class: 'card', style: 'display:grid;gap:10px;min-width:0' }, h('div', { class: 'card-title', text: label }), fields.element, h('div', { class: 'actions' }, save)));
  }
  return wrap;
}

type SeatState = { id: string; preset: RolePresetDto };

function reviewPolicySection(api: Api, act: Actions, previousSeats?: SeatState[]): HTMLElement {
  const [modeL, mode] = selectField(t('settings.reviewMode'), ['off', 'daily_heterogeneous', 'token_saver_blind', 'milestone_cross_review'] as const, S.reviewPolicy.mode, { off: t('settings.modeOff'), daily_heterogeneous: t('settings.modeDaily'), token_saver_blind: t('settings.modeBlind'), milestone_cross_review: t('settings.modeMilestone') });
  const [roundsL, rounds] = textField(t('settings.maxRounds'), { value: String(S.reviewPolicy.max_revise_rounds || 3), placeholder: '3' });
  mode.dataset.field = 'review-mode.mode';
  rounds.dataset.field = 'review-mode.rounds';
  rounds.type = 'number';
  rounds.min = '1';
  rounds.max = '10';
  const list = h('div', { style: 'display:grid;gap:10px;min-width:0' });
  let seats = previousSeats ?? S.reviewPolicy.blind_seats.map(preset => ({ id: crypto.randomUUID(), preset: { ...preset } }));
  const draw = () => {
    list.replaceChildren();
    seats.forEach((seat, index) => {
      const fields = presetFields(seat.preset, t('settings.seat', { number: index + 1 }), 'review-mode.' + seat.id);
      const card = h('div', { class: 'card', 'data-seat': String(index), style: 'display:grid;gap:10px;min-width:0' }, fields.element, button(t('settings.removeSeat', { number: index + 1 }), () => { seats.splice(index, 1); draw(); }, 'btn-ghost', { 'data-remove-seat': '' }));
      card.dataset.seatState = JSON.stringify(seat);
      list.append(card);
      for (const el of fields.element.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>('input, select, textarea')) {
        el.dataset.pcInit = el.value;
        el.dataset.pcChange = 'true';
        el.addEventListener('change', () => { seat.preset = fields.read(); });
      }
    });
  };
  draw();
  const add = button(t('settings.addSeat'), () => {
    if (seats.length >= 5) { act.tell(t('settings.maxSeats')); return; }
    seats.push({ id: crypto.randomUUID(), preset: { role: 'council_seat', vendor: seats.length % 2 ? 'claude' : 'codex', model: null, reasoning_effort: null, updated_at: '' } });
    draw();
  }, 'btn-ghost', { 'data-add-seat': '' });
  const save = button(t('settings.saveReview'), () => {
    const maxRounds = Number.parseInt(rounds.value.trim(), 10);
    if (!Number.isFinite(maxRounds) || maxRounds < 1 || maxRounds > 10) {
      act.tell(t('settings.roundsRange'));
      return;
    }
    save.disabled = true;
    void api.saveReviewPolicy({ mode: mode.value as ReviewMode, blind_seats: seats.map(seat => seat.preset), max_revise_rounds: maxRounds }).then(saved => { S.reviewPolicy = saved; act.tell(t('settings.reviewSaved'), 'info'); }).catch(act.problem).finally(() => { save.disabled = false; });
  }, 'btn-primary');
  return h('div', { style: 'display:grid;gap:10px;min-width:0' }, modeL, roundsL, h('p', { class: 'field-hint', text: t('settings.reviewHint') }), list, h('div', { class: 'actions' }, add, save));
}

function repoMergeSection(api: Api): HTMLElement {
  const wrap = h('div', { style: 'display:grid;gap:10px;min-width:0' });
  const message = h('p', { class: 'field-hint', role: 'status' });
  const list = h('div', { style: 'display:grid;gap:10px;min-width:0' });
  wrap.append(message, list);
  let reviewer: boolean | null = null;
  let settingsUnavailable = false;
  const draw = (settings: RepoScmSettingDto[]) => {
    list.replaceChildren();
    const editor = (setting?: RepoScmSettingDto) => {
      const [slugL, slug] = textField(t('settings.repoSlug'), { value: setting?.repo_slug, placeholder: 'owner/repo', mono: true });
      if (setting) slug.readOnly = true;
      const toggle = h('input', { type: 'checkbox', style: 'width:auto;min-width:20px;height:20px;margin:0;flex:none' });
      toggle.checked = !!setting?.protected_mode;
      const toggleL = h('label', { class: 'field-label', style: 'display:flex;flex-direction:row;align-items:center;gap:10px;min-height:var(--touch)' }, toggle, h('span', { text: t('settings.protectedBranch') }));
      const choice = h('select', { class: 'field', 'aria-label': t('settings.mergeChoice') });
      choice.add(new Option(t('settings.chooseMode'), ''));
      const second = new Option(t('settings.secondAccount'), 'second_account');
      second.disabled = reviewer === false; choice.add(second);
      choice.add(new Option(t('settings.designatedMerger'), 'designated_merger'));
      choice.value = setting?.protected_mode ?? '';
      const [loginL, login] = textField(t('settings.mergerLogin'), { value: setting?.merger_login ?? '', mono: true });
      const [branchL, branch] = textField(t('settings.protectionBranch'), { value: 'main', mono: true });
      const hint = h('p', { class: 'field-hint', text: t('settings.reviewerFirst') });
      const merge = h('select', { class: 'field', 'aria-label': t('settings.automaticMerge') });
      merge.add(new Option(t('settings.mergeHuman'), 'human'));
      merge.add(new Option(t('settings.mergeDirect'), 'direct'));
      merge.add(new Option(t('settings.mergeByRisk'), 'by_risk'));
      merge.value = setting?.merge_mode ?? 'human';
      const mergeHint = h('p', { class: 'field-hint', text: t('settings.designatedMergeHint') });
      const [pathsL, paths] = textField(t('settings.sensitivePaths'), { value: (setting?.extra_sensitive_paths ?? []).join(', '), mono: true });
      const result = h('p', { class: 'field-hint', role: 'status' });
      const saveNow = () => {
        save.disabled = true;
        void api.saveRepoScmSetting({ repo_slug: slug.value.trim(), protected_mode: toggle.checked ? choice.value as 'second_account' | 'designated_merger' : null, merger_login: toggle.checked && choice.value === 'designated_merger' ? login.value.trim() : null, merge_mode: merge.value as 'human' | 'direct' | 'by_risk', extra_sensitive_paths: paths.value.split(',').map(p => p.trim()).filter(Boolean) }).then(() => {
          void api.repoScmSettings().then(settings => { settingsUnavailable = false; draw(settings); }).catch(() => { result.textContent = t('settings.savedReload'); save.disabled = true; });
        }).catch(e => { result.textContent = e instanceof Error ? e.message : String(e); sync(); });
      };
      const save = button(t('settings.saveRepoMerge'), () => {
        if (!settingsUnavailable) { saveNow(); return; }
        const restore = () => { saveSlot.replaceChildren(save); sync(); save.focus(); };
        const confirm = button(t('settings.confirm'), () => { restore(); saveNow(); }, 'btn-primary');
        const cancel = button(t('flows.cancel'), restore, 'btn-ghost');
        const row = h('div', { class: 'actions', role: 'group', 'aria-label': t('settings.overwriteWarning') }, h('span', { text: t('settings.overwriteWarning'), style: 'min-width:0;overflow-wrap:anywhere' }), confirm, cancel);
        row.addEventListener('keydown', e => { if (e.key === 'Escape') restore(); });
        saveSlot.replaceChildren(row); confirm.focus();
      }, 'btn-primary');
      const saveSlot = h('div', { class: 'actions' }, save);
      const applySlot = h('div');
      const apply = button(t('settings.applyProtection'), () => {
        const repo = slug.value.trim(), base = branch.value.trim();
        const label = t('settings.confirmProtection', { repo, branch: base });
        const restore = () => { applySlot.replaceChildren(apply); sync(); apply.focus(); };
        const confirm = button(t('settings.confirm'), () => {
          confirm.disabled = true; cancel.disabled = true;
          void api.applyProtection(repo, base).then(r => { result.textContent = t('settings.protectionResult', { count: r.required_approving_review_count }); }).catch(e => { result.textContent = e instanceof Error ? e.message : String(e); }).finally(restore);
        }, 'btn-primary');
        const cancel = button(t('flows.cancel'), restore, 'btn-ghost');
        const row = h('div', { class: 'actions', role: 'group', 'aria-label': label }, h('span', { text: label, style: 'min-width:0;overflow-wrap:anywhere' }), confirm, cancel);
        row.addEventListener('keydown', e => { if (e.key === 'Escape' && !confirm.disabled) { e.preventDefault(); restore(); } });
        applySlot.replaceChildren(row); confirm.focus();
      }, 'btn-ghost');
      applySlot.append(apply);
      const sync = () => {
        choice.disabled = !toggle.checked;
        loginL.hidden = !toggle.checked || choice.value !== 'designated_merger';
        hint.hidden = reviewer === null ? false : (!toggle.checked || reviewer);
        hint.textContent = t(reviewer === null ? 'settings.reviewerUnavailable' : 'settings.reviewerFirst');
        merge.disabled = toggle.checked && choice.value === 'designated_merger';
        mergeHint.hidden = !merge.disabled;
        branchL.hidden = !setting?.protected_mode || !toggle.checked;
        applySlot.hidden = !setting?.protected_mode || !toggle.checked;
        const validLogin = /^(?=.{1,39}$)[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$/.test(login.value.trim());
        save.disabled = !/^[^/\s]+\/[^/\s]+$/.test(slug.value.trim()) || (toggle.checked && (!choice.value || (choice.value === 'second_account' && reviewer === false) || (choice.value === 'designated_merger' && !validLogin)));
        apply.disabled = !setting?.protected_mode || !toggle.checked || !branch.value.trim();
      };
      for (const el of [slug, toggle, choice, login, branch]) { el.addEventListener('input', sync); el.addEventListener('change', sync); }
      sync();
      return h('div', { class: 'card', style: 'display:grid;gap:10px;min-width:0' }, slugL, toggleL, choice, hint, loginL, merge, mergeHint, pathsL, saveSlot, branchL, applySlot, result);
    };
    for (const setting of settings) list.append(editor(setting));
    list.append(editor());
  };
  void Promise.allSettled([api.repoScmSettings(), api.scmAccounts()]).then(([settings, accounts]) => {
    if (accounts.status === 'fulfilled') reviewer = accounts.value.reviewer_account;
    settingsUnavailable = settings.status === 'rejected';
    const failures = [settings, accounts].filter(r => r.status === 'rejected');
    message.textContent = failures.map(r => r.status === 'rejected' ? (r.reason instanceof Error ? r.reason.message : String(r.reason)) : '').join(' · ');
    draw(settings.status === 'fulfilled' ? settings.value : []);
  });
  return wrap;
}

function projectsSection(_api: Api, act: Actions): HTMLElement {
  const wrap = h('div');
  const draw = () => {
    const sessionRepos = [...new Set(hubSessions().map(s => s.repo_cwd))];
    const repos = [...sessionRepos, ...S.hiddenProjects.filter(repo => !sessionRepos.includes(repo)).sort()];
    const labels = uniqueProjectLabels(repos);
    wrap.replaceChildren(h('p', { class: 'field-hint', text: t('settings.projectsHint') }));
    for (const repo of repos) {
      const hidden = hiddenProject(repo);
      const error = h('p', { class: 'field-hint', role: 'alert' });
      const toggle = button(t(hidden ? 'settings.showProject' : 'settings.hideProject'), () => {
        toggle.disabled = true;
        void act.hideProject(repo, !hidden).then(draw).catch(e => { error.textContent = e instanceof Error ? e.message : String(e); toggle.disabled = false; });
      }, 'btn-ghost', { 'data-project-toggle': '' });
      const remove = button(t('settings.deleteProject'), () => {
        const dialog = h('dialog', { 'aria-labelledby': 'delete-project-title', 'data-project-delete-dialog': '' });
        const error = h('p', { role: 'alert' });
        const cancel = button(t('settings.deleteCancel'), () => dialog.close(), 'btn-ghost');
        const confirm = button(t('settings.deleteConfirm'), () => {
          confirm.disabled = true; cancel.disabled = true;
          void act.deleteProject(repo).then(() => { dialog.close(); draw(); }).catch(e => {
            error.textContent = e instanceof Error ? e.message : String(e);
            confirm.disabled = false; cancel.disabled = false;
          });
        }, 'btn-danger', { 'data-delete-confirm': '' });
        dialog.append(h('header', { class: 'dlg-head' }, h('h2', { id: 'delete-project-title', text: t('settings.deleteTitle') })),
          h('div', { class: 'dlg-body' }, h('strong', { text: labels.get(repo) ?? repo }),
            h('div', { class: 'mono project-setting-path', text: repo }), h('p', { text: t('settings.deleteWarning') }), error),
          h('footer', { class: 'dlg-foot' }, cancel, confirm));
        dialog.addEventListener('close', () => dialog.remove(), { once: true });
        dialog.addEventListener('cancel', event => { if (confirm.disabled) event.preventDefault(); });
        document.body.append(dialog); dialog.showModal();
      }, 'btn-danger', { 'data-project-delete': '' });
      wrap.append(h('div', { class: 'project-setting', 'data-repo': repo },
        h('div', { class: 'card-title', text: labels.get(repo) ?? repo }),
        h('div', { class: 'mono project-setting-path', title: t('settings.projectPath'), text: repo }),
        h('span', { text: t(hidden ? 'settings.projectHiddenState' : 'settings.projectVisible') }), toggle, remove, error));
    }
  };
  draw(); return wrap;
}

export function openSettings(api: Api, act: Actions, setTheme: (light: boolean) => void): void {
  const old = document.querySelector<HTMLElement>('.settings-main');
  const previous = old ? Array.from(old.querySelectorAll<HTMLElement>('section')).map(section => ({
    id: section.id,
    values: new Map<string, { value: string; change: boolean }>(Array.from(section.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>('input, select, textarea'))
      .filter(input => input.dataset.field && input.value !== input.dataset.pcInit)
      .map(input => [input.dataset.field!, { value: input.value, change: input.dataset.pcChange === 'true' }] as const)),
    radios: Array.from(section.querySelectorAll<HTMLButtonElement>('[role="radio"][aria-checked="true"]')).map(input => input.dataset.value ?? ''),
    seats: Array.from(section.querySelectorAll<HTMLElement>('[data-seat-state]')).map(seat => JSON.parse(seat.dataset.seatState!) as SeatState),
  })) : [];
  const sections: [string, string, () => Node[]][] = [
    ['language', t('settings.language.title'), () => [segmented(t('settings.language.title'), ['en', 'zh-CN', 'auto'] as const, getLangPref(), setLangPref, { auto: t('settings.language.followSystem'), en: t('settings.language.english'), 'zh-CN': t('settings.language.chinese') })]],
    ['role-presets', t('settings.rolePresets'), () => [rolePresetsSection(api, act)]],
    ['review-mode', t('settings.reviewMode'), () => [reviewPolicySection(api, act, previous.find(state => state.id === 'set-review-mode')?.seats)]],
    ['repo-merge', t('settings.repoMerge'), () => [repoMergeSection(api)]],
    ['projects', t('settings.projects'), () => [projectsSection(api, act)]],
    ['usage', t('settings.usage'), () => [vendorCards()]],
    ['devices', t('settings.devices'), () => [remoteDevicesSection(api, act)]],
    ['mesh', t('settings.mesh'), () => [meshSection(api, act)]],
    ['notify', t('settings.notifications'), () => [notifySection(api, act)]],
    ['evolution', t('settings.evolution'), () => [evolutionAndSkillsSection(api, act)]],
    ['community', t('settings.community'), () => [communitySection(api, act)]],
    ['context', t('settings.context'), () => {
      const ctx = S.usage.reduce((n, u) => Math.max(n, u.context ?? 0), 0);
      const canvas = h('canvas', { id: 'settings-vial', 'aria-hidden': 'true' });
      return [h('div', { class: 'card context-card' }, canvas, h('div', null,
        h('div', { class: 'big', text: ctx ? compact(ctx) + ' / 512K' : '— / 512K' }),
        h('p', { class: 'card-sub', text: ctx ? t('settings.largestPrompt', { percent: (100 * ctx / 512000).toFixed(1) }) : t('settings.noPrompt') })))];
    }],
    ['activity', t('settings.activity'), () => [usageBars()]],
    ['motion', t('settings.motion'), () => {
      let saved: string | null = null;
      try { saved = localStorage.getItem('pc-motion'); } catch { /* ignore */ }
      const current = (saved === 'off' || saved === 'subtle' || saved === 'ultra' ? saved : 'standard') as Intensity;
      return [segmented(t('settings.motionIntensity'), ['off', 'subtle', 'standard', 'ultra'] as const, current, v => {
        try { localStorage.setItem('pc-motion', v); } catch { /* ignore */ }
        document.dispatchEvent(new CustomEvent('pc-intensity', { detail: v }));
      }, { off: t('settings.offFps'), subtle: t('settings.subtle'), standard: t('settings.standard'), ultra: t('settings.ultra') }),
      h('p', { class: 'field-hint', text: t('settings.motionHint') })];
    }],
    ['appearance', t('settings.appearance'), () => [segmented(t('settings.theme'), ['dark', 'light'] as const, document.documentElement.dataset.theme === 'light' ? 'light' : 'dark', v => setTheme(v === 'light'), { dark: 'Deep Obsidian', light: 'Daylight Crystal' })]],
    ['keys', t('settings.providerKeys'), () => [keyRows(act)]],
  ];
  const main = h('div', { class: 'settings-main' });
  const nav = h('nav', { class: 'settings-nav', 'aria-label': t('settings.sections') });
  for (const [id, title, build] of sections) {
    main.append(h('section', { class: 'settings-section', id: 'set-' + id, 'aria-labelledby': 'set-h-' + id }, h('h3', { id: 'set-h-' + id, text: title }), ...build()));
    nav.append(button(title, () => {
      for (const b of nav.querySelectorAll('button')) b.removeAttribute('aria-current');
      nav.querySelector(`[data-target="${id}"]`)?.setAttribute('aria-current', 'true');
      document.getElementById('set-' + id)?.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    }, undefined, { 'data-target': id }));
  }
  for (const input of main.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>('input, select, textarea')) input.dataset.pcInit = input.value;
  nav.querySelector('button')?.setAttribute('aria-current', 'true');
  openDialog(t('settings.usageAndLimits'), [h('div', { class: 'settings' }, nav, main)], { wide: true });
  for (const state of previous) {
    const section = main.querySelector<HTMLElement>('#' + state.id);
    if (!section || state.id === 'set-language') continue;
    section.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>('input, select, textarea').forEach(input => {
      const saved = input.dataset.field ? state.values.get(input.dataset.field) : undefined;
      if (saved) { input.value = saved.value; if (saved.change) input.dispatchEvent(new Event('change')); }
    });
    if (state.id === 'set-devices' || state.id === 'set-notify') {
      section.querySelectorAll<HTMLElement>('[role="radiogroup"]').forEach((group, index) => {
        Array.from(group.querySelectorAll<HTMLButtonElement>('[role="radio"]')).find(b => b.dataset.value === state.radios[index])?.click();
      });
    }
  }
  document.dispatchEvent(new Event('pc-settings'));
  const ctx = S.usage.reduce((n, u) => Math.max(n, u.context ?? 0), 0);
  document.dispatchEvent(new CustomEvent('pc-context', { detail: ctx / 512000 }));
}
