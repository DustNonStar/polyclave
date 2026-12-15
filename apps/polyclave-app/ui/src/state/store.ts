// Single client-side state object. Views read it; app.ts owns every mutation.
import { t } from '../i18n.js';
import type { Connection } from '../api/sse.js';
import type { HubMessage, Profile, ProviderUsage, RunDetail, TicketIntent } from '../api/client.js';
import type {
  CouncilDto, EvolutionSuggestionDto, LocalSkillDto, MemoryItemDto, MeshNodeDto, MeshNodeLimitDto,
  NotificationChannelDto, PairedDeviceDto, PairingTicketDto, PauseStateDto, PrGateDiffDto, PrGateDto, RunDto,
  SessionDto, Vendor, RolePresetDto, ReviewPolicyDto,
} from '../generated/proto.js';

export type Panel = 'Topology' | 'Review' | 'Files' | 'Memory';
export type ReviewView = 'runs' | 'council' | 'pr_gates';
export type Pane = 'work' | 'chat' | 'inspect';

export interface LiveTurn { text: string; reasoning: string }

export const S = {
  connection: null as Connection | null,
  online: false,
  sessions: [] as SessionDto[],
  hiddenProjects: [] as string[],
  runs: [] as RunDto[],
  tickets: [] as TicketIntent[],
  profiles: [] as Profile[],
  rolePresets: [] as RolePresetDto[],
  reviewPolicy: { auto_gate_on_done: false, scm_policy: 'single_account', mode: 'daily_heterogeneous', blind_seats: [], max_revise_rounds: 3, updated_at: '' } as ReviewPolicyDto,
  usage: [] as ProviderUsage[],
  memory: [] as MemoryItemDto[],
  messages: [] as HubMessage[],
  councils: [] as CouncilDto[],
  prGates: [] as PrGateDto[],
  pause: { paused: false, reason: null, updated_at: '' } as PauseStateDto,
  devices: [] as PairedDeviceDto[],
  meshNodes: [] as MeshNodeDto[],
  meshLimits: [] as MeshNodeLimitDto[],
  notificationChannels: [] as NotificationChannelDto[],
  lastPairing: null as { ticket: PairingTicketDto; secret: string; origin: string | null; qr_uri: string | null } | null,
  evolutionSuggestions: [] as EvolutionSuggestionDto[],
  localSkills: [] as LocalSkillDto[],
  /** Selected Hub session; null with global=true shows the cross-project Global Hub. */
  selected: null as string | null,
  global: false,
  activeRun: null as string | null,
  activeCouncil: null as string | null,
  activePrGate: null as string | null,
  reviewView: 'runs' as ReviewView,
  panel: 'Topology' as Panel,
  pane: 'chat' as Pane,
  /** Streaming text by session or run id (memory only, never persisted). */
  live: new Map<string, LiveTurn>(),
  details: new Map<string, RunDetail>(),
  prGateDiffs: new Map<string, PrGateDiffDto>(),
  collapsed: new Set<string>(),
  memFilter: 'all',
  filePath: '',
  fileText: null as string | null,
  fileError: '',
};

export const selectedSession = (): SessionDto | undefined => S.sessions.find(s => s.id === S.selected);
export const hubSessions = (): SessionDto[] => S.sessions.filter(s => s.role !== 'worker');
/** Enough trailing segments to distinguish colliding basenames. */
export function uniqueProjectLabels(paths: string[]): Map<string, string> {
  const unique = [...new Set(paths)];
  const parts = new Map(unique.map(path => [path, path.split(/[\\/]+/).filter(Boolean)]));
  const result = new Map<string, string>();
  for (const path of unique) {
    const segments = parts.get(path)!;
    const base = segments.at(-1) ?? path;
    const group = unique.filter(other => (parts.get(other)!.at(-1) ?? other) === base);
    if (group.length === 1) { result.set(path, base); continue; }
    let depth = 1;
    while (depth <= segments.length) {
      const label = segments.slice(-depth).join('/');
      if (group.every(other => other === path || parts.get(other)!.slice(-depth).join('/') !== label)) {
        result.set(path, label); break;
      }
      depth++;
    }
    if (!result.has(path)) result.set(path, path);
  }
  return result;
}
export const hiddenProject = (repo: string): boolean => S.hiddenProjects.includes(repo);
export const visibleHubSessions = (): SessionDto[] => hubSessions().filter(s => !hiddenProject(s.repo_cwd));
export const isSessionVisible = (id: string | null): boolean => Boolean(id && visibleHubSessions().some(s => s.id === id));
export const sessionRuns = (id: string | null = S.selected): RunDto[] => S.runs.filter(r => (id ? r.hub_session_id === id : true));
export const visibleRuns = (): RunDto[] => (S.global ? S.runs.filter(r => !hiddenProject(r.repo_cwd)) : sessionRuns());
export const needsReview = (): RunDto[] => S.runs.filter(r =>
  !hiddenProject(r.repo_cwd) && (r.status === 'needs_review' || (r.status === 'failed' && !r.resolution)),
);
export const awaitingCouncils = (): CouncilDto[] => S.councils.filter(c =>
  !hiddenProject(c.repo_cwd) && c.status === 'awaiting_user',
);
export const attentionPrGates = (): PrGateDto[] => S.prGates.filter(
  g => {
    const run = S.runs.find(r => r.id === g.run_id);
    if (run && hiddenProject(run.repo_cwd)) return false;
    return g.status === 'awaiting_human_approval' || g.status === 'scope_violation' || g.status === 'escalated' ||
      (g.status === 'failed' && !S.prGates.some(other => other.run_id === g.run_id && other.status === 'merged' &&
        Date.parse(other.updated_at) > Date.parse(g.updated_at)));
  },
);
export const totalNeedsCount = (): number => needsReview().length + awaitingCouncils().length + attentionPrGates().length;
export const activeRunDto = (): RunDto | undefined =>
  S.runs.find(r => r.id === S.activeRun && !hiddenProject(r.repo_cwd)) ?? visibleRuns().find(r => r.status === 'needs_review') ?? visibleRuns().slice(-1)[0];

export function vendorLabel(v: Vendor | string): string {
  switch (v) {
    case 'codex': return 'Codex';
    case 'claude': return 'Claude';
    case 'agy': return 'Antigravity';
    case 'dsh': return 'DeepSeek';
    case 'mcode': return 'MiniMax';
    default: return v;
  }
}

export type Tone = 'run' | 'review' | 'done' | 'fail' | 'think' | 'archive' | 'idle';
export function runTone(status: string): Tone {
  switch (status) {
    case 'running': case 'pending': return 'run';
    case 'needs_review': case 'interrupted': return 'review';
    case 'done': return 'done';
    case 'failed': return 'fail';
    default: return 'idle';
  }
}
export function runLabel(status: string): string {
  switch (status) {
    case 'pending': case 'running': case 'needs_review': case 'interrupted': case 'done': case 'failed':
      return t(`runStatus.${status}`);
    default: return status.replaceAll('_', ' ');
  }
}

/** Map a profile or provider label onto one of the four quota vendors. */
export function vendorOf(text: string | null | undefined): 'claude' | 'codex' | 'gemini' | 'deepseek' {
  const t = (text ?? '').toLowerCase();
  if (t.includes('deepseek') || t === 'dsh' || t.includes('dsh')) return 'deepseek';
  if (t.includes('claude') || t.includes('anthropic')) return 'claude';
  if (t.includes('gemini') || t === 'agy' || t.includes('antigravity')) return 'gemini';
  return 'codex';
}

export interface Actions {
  selectSession(id: string): void;
  selectGlobal(): void;
  openRun(id: string, focusPanel?: boolean): void;
  setPanel(p: Panel): void;
  setPane(p: Pane): void;
  rerender(): void;
  tell(message: string, tone?: 'error' | 'info'): void;
  problem(e: unknown): void;
  refresh(): Promise<void>;
  hideProject(repo_cwd: string, hidden: boolean): Promise<void>;
  deleteProject(repo_cwd: string): Promise<void>;
}
