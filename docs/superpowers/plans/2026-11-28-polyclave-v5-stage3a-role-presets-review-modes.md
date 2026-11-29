# Polyclave v5 Stage 3A 实施计划：角色级模型/推理等级预设 + 三级审查模式

- **基线提交**：`main@fe7ce26`（Stage 2 真机端到端验收 `V1`–`V5` 已通过，macOS / Windows 双平台 CI 全绿）
- **经验依据**：`docs/LESSONS.md` #15（三级成本阶梯与按角色预设）、#16（真实系统原语校验）、#18（五问对抗自检模板）
- **目标**：
  1. 在 Settings 与 SQLite 中为不同角色（`hub`、`worker`、`reviewer`、`council_seat`）持久化绑定默认厂商（`Vendor`）、模型（`model`）与推理等级（`ReasoningEffort`），派工、PR Gate 评审与盲审自动生效（显式传参可覆盖）。
  2. 将异构审查与盲审固化为三级成本阶梯模式（`ReviewMode`）：
     - `daily_heterogeneous`（日常单异构）：1 个异构 Reviewer；
     - `token_saver_blind`（省 Token 单轮多模型盲审）：N 个席位各跑 1 轮独立盲审，仅由宿主/主控汇总裁决，不再二次互评；
     - `milestone_cross_review`（里程碑多轮交叉互评）：N 个席位各自独立盲审 → 宿主匿名汇总 → 各席位二次交叉互评与纠偏 → 终裁。

---

## 硬性约束与不变量（开工前必读）

1. **禁止提升 SQLite `user_version`**：现有测试 `run_origin_snapshot_migrates_from_v9_keeps_the_first_snapshot_and_survives_reopen` 断言 `user_version == 10`。新增表/列必须采用 `crates/polyclave-store/src/mesh_limits.rs` 的**运行时幂等增量升级**模式（`CREATE TABLE IF NOT EXISTS` / `pragma_table_info` 检查），并在 `Store::open` 中调用。
2. **禁止修改现有测试**：除非本计划明确授权，否则不得修改、删减或跳过任何已有测试；所有新行为用新增测试覆盖。
3. **CLI 推理等级参数只使用已核验的真实 flag**：
   - **Claude**：实测 `claude --help` 支持 `--effort <low|medium|high|xhigh|max>`；
   - **Codex**：实测 `codex exec --help` 支持 `-c model_reasoning_effort="<level>"`（Codex 支持 `low|medium|high|xhigh`，当预设为 `max` 时映射为 `"xhigh"`）；
   - **`dsh` 与 `agy`**：保持不传未知推理等级 flag；继续保留 `dsh` 拒绝非默认 `model` 的既有安全约束（`Error::DshModelUnsupported`）。
4. **保持既有安全与门禁不变量**：不削弱 `I1`（同 Run 至多一个活 Gate 且武装后 SHA 不可变）、`R1` 核证、异构 Reviewer 强制校验（`reviewer.vendor != run.vendor`）、以及匿名盲审标签隔离（`Scheme A/B/C` 在 `Decided` 前不泄露厂商/模型名）。
5. **不跑真实 `codex` / `claude` CLI**：本工作清单全部采用离线确定性单测、HTTP/MCP 集成测试与 Playwright 浏览器测试验证。
6. **分支与提交纪律**：在独立工作分支（如 `codex/stage3a-role-presets`）上按 Task 逐项提交（一个 Task 一个 commit，使用本清单指定的提交信息）；每次提交后向 `HANDOFF.md` 追加进度行。

---

## 任务清单（共 5 个 Task，按顺序一 Task 一提交）

### Task 1：Proto 类型定义与 SQLite 角色预设/审查策略存储
- **提交信息**：`feat(store): add role presets and tiered review mode settings`
- **涉及文件**：
  - `crates/polyclave-proto/src/dto.rs` & `crates/polyclave-proto/src/lib.rs`
  - `apps/polyclave-app/ui/src/generated/proto.ts`（通过 `POLYCLAVE_UPDATE_PROTO=1 cargo test -p polyclave-proto` 生成）
  - `crates/polyclave-store/src/role_presets.rs`（新建）
  - `crates/polyclave-store/src/lib.rs`（导出并在 `Store::open` 接入 `role_presets::upgrade`）
- **实现要求**：
  1. 在 `polyclave-proto` 新增：
     - `AgentRole`：`Hub`、`Worker`、`Reviewer`、`CouncilSeat`（`#[serde(rename_all = "snake_case")]`）
     - `ReasoningEffort`：`Low`、`Medium`、`High`、`Xhigh`、`Max`（`#[serde(rename_all = "snake_case")]`）
     - `ReviewMode`：`DailyHeterogeneous`、`TokenSaverBlind`、`MilestoneCrossReview`（`#[serde(rename_all = "snake_case")]`）
     - `RolePresetDto`：`{ role: AgentRole, vendor: Vendor, model: Option<String>, reasoning_effort: Option<ReasoningEffort>, updated_at: String }`
     - `ReviewPolicyDto`：`{ mode: ReviewMode, blind_seats: Vec<RolePresetDto>, updated_at: String }`
     - 确保以上类型全部导出到 `TS`（`proto.ts`）。
  2. 在 `crates/polyclave-store/src/role_presets.rs` 实现：
     - 表 `role_presets(role TEXT PRIMARY KEY, vendor TEXT NOT NULL, model TEXT, reasoning_effort TEXT, updated_at TEXT NOT NULL)`；
     - 表 `review_policy(id INTEGER PRIMARY KEY CHECK (id = 1), mode TEXT NOT NULL, blind_seats_json TEXT NOT NULL, updated_at TEXT NOT NULL)`；
     - 提供默认读取（未配置时返回安全默认：`ReviewMode::DailyHeterogeneous`、`blind_seats: []`；且 `AgentRole::Worker` 默认 `reasoning_effort: Some(ReasoningEffort::Medium)`）、按角色读写预设（`get_role_presets`、`upsert_role_preset`、`delete_role_preset`）、以及读写审查策略（`get_review_policy`、`set_review_policy`）；
     - `set_review_policy` 校验：当 `mode` 为 `TokenSaverBlind` 或 `MilestoneCrossReview` 且传入 `blind_seats` 时，若存在非法/空列表需按约定校验（允许空列表时回退默认异构席位，或显式拒绝无效厂商）。
- **必跑单测**：
  - 在已有数据库上 `Store::open` 幂等升级（不改变 `user_version == 10`）；
  - `role_presets` 与 `review_policy` 读写往返与覆盖更新测试；
  - `POLYCLAVE_UPDATE_PROTO=1 cargo test -p polyclave-proto` 后 `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` 变更已纳入本 commit。

---

### Task 2：Adapter 与 Runner 传递 `ReasoningEffort` 参数
- **提交信息**：`feat(adapters): pass reasoning effort to codex and claude cli runners`
- **涉及文件**：
  - `crates/polyclave-adapters/src/lib.rs`、`crates/polyclave-adapters/src/claude.rs`
  - `crates/polyclave-adapters/tests/worker.rs`
  - `crates/polyclave-hub/src/cli_provider.rs`
  - `crates/polyclave-core/src/runs.rs`、`crates/polyclave-core/src/runner.rs`
- **实现要求**：
  1. `WorkerContext` 增加 `pub reasoning_effort: Option<ReasoningEffort>`（并在现有构造处默认 `None`，保持向后兼容）。
  2. `codex_worker`：当 `reasoning_effort` 为 `Some(effort)` 时，附加 `-c` + `model_reasoning_effort="<low|medium|high|xhigh>"`（`Max` 映射为 `"xhigh"`）。
  3. `claude_worker`：当 `reasoning_effort` 为 `Some(effort)` 时，附加 `--effort` + `<low|medium|high|xhigh|max>`。
  4. `dsh_worker` 与 `agy_worker`：忽略/不传不被支持的 `--effort` 参数；`dsh_worker` 保持对非默认 `model` 的拒绝逻辑不变。
  5. `crates/polyclave-hub/src/cli_provider.rs`（CLI Hub 路径）同步支持可选 `reasoning_effort` 透传给 Codex/Claude CLI 参数构造器。
  6. `RunRequest`（`crates/polyclave-core/src/runs.rs`）与 `TurnRunner`（`crates/polyclave-core/src/runner.rs`）支持携带并在构造 `WorkerContext` 时传入 `reasoning_effort`；当 `RunRequest.reasoning_effort` 为 `None` 时，对支持 `--effort` / `model_reasoning_effort` 的 Worker（`codex` / `claude`）默认回退为 `ReasoningEffort::Medium`（若显式传入则优先用显式值）。
- **必跑单测**：
  - 在 `crates/polyclave-adapters/tests/worker.rs` 新增参数断言测试：验证 Codex 生成 `-c model_reasoning_effort="xhigh"`（`Max -> xhigh`）、Claude 生成 `--effort max`、`dsh`/`agy` 不生成未知 flag，且均保留既有 MCP 与沙箱参数。

---

### Task 3：PR Gate 与 Council 接入角色预设与三级审查模式
- **提交信息**：`feat(hub): wire role presets and 3-tier review modes into pr gate and council`
- **涉及文件**：
  - `crates/polyclave-hub/src/pr_gate.rs`
  - `crates/polyclave-hub/src/council.rs`
- **实现要求**：
  1. `ReviewerSpec` 与 `ReviewWorktreeRequest`（`pr_gate.rs`）增加 `pub reasoning_effort: Option<ReasoningEffort>`（默认 `None`），并随工作树评审请求传给 `ReviewerExecutor`（CLI Reviewer 路径透传到 Task 2 的 CLI 参数）。
  2. 在 `pr_gate.rs` 接入 `ReviewMode`：
     - **`DailyHeterogeneous`**：保持当前 1 个异构 Reviewer（优先使用调用方显式传入的 `reviewers`，未传时读取 `AgentRole::Reviewer` 预设，且仍强制异构校验 `reviewer.vendor != run.vendor`）。
     - **`TokenSaverBlind`**：对配置的多个盲审席位（至少 2 个不同厂商或显式席位，必须包含至少 1 个与 Worker 异构的席位）各发起**恰好 1 轮**独立评审（隔离其他席位结论），任一席位 `REQUEST_CHANGES` 即汇总未决意见（含匿名标签如 `Reviewer A/B`）交由 Worker 返工或转人工，**不发起第二轮席位间交叉互评**。
     - **`MilestoneCrossReview`**：第一轮所有席位独立盲审；宿主将第一轮各席位结论匿名汇总（脱敏厂商/模型名）后，对各席位发起**恰好 1 次**第二轮交叉互评/纠偏（`cross_review`），再综合终裁（任一席位维持 `REQUEST_CHANGES` 则进入返工/人工，全数 `APPROVE` 方可通过）。
     - 确保 `I1` 与 `R1` 在三种模式下完全一致（同一时刻至多 1 个活跃 Gate，批准严格绑定精确 `head_sha`）。
  3. 在 `council.rs` 接入 `ReviewMode` / `blind_seats` 默认配置：当调用方未显式传参时，可由调用层按 `ReviewPolicyDto` 填充席位与 `reasoning_effort`；同时验证 `MilestoneCrossReview` 下的第二轮交叉互评保持盲签隔离，直至 `Decided` 才揭晓 `vendor`/`model`。
- **必跑单测**：
  - 在 `crates/polyclave-hub/src/pr_gate.rs` 用确定性 `MockReviewer` 验证：
    - `DailyHeterogeneous` 调用 1 次 `run_review`；
    - `TokenSaverBlind`（2 席位）共调用 2 次 `run_review`（无第二轮），且其中 1 席位 `RequestChanges` 时正确触发返工/记录；
    - `MilestoneCrossReview`（2 席位）第一轮 2 次 + 第二轮交叉互评 2 次共 4 次，且第二轮 prompt 中不包含真实厂商/模型名；
    - 同厂商非法配置依然 fail-closed 拒绝。

---

### Task 4：Daemon HTTP / MCP API 暴露与默认预设自动生效
- **提交信息**：`feat(daemon): expose role preset and review mode api and hub defaults`
- **涉及文件**：
  - `bins/polyclaved/src/hub_api/http.rs`
  - `bins/polyclaved/src/hub_api.rs`
  - `bins/polyclaved/src/hub_api/tools.rs`
  - `bins/polyclaved/src/hub_api/tests.rs`
- **实现要求**：
  1. HTTP API（均挂在现有 `auth::require` 鉴权层下）：
     - `GET /api/settings/role-presets` -> 返回全部已配置 `Vec<RolePresetDto>`；
     - `PUT /api/settings/role-presets` -> 保存/更新单个角色预设（校验字段合法性，返回更新后列表或对象）；
     - `GET /api/settings/review-policy` -> 返回当前 `ReviewPolicyDto`；
     - `PUT /api/settings/review-policy` -> 更新 `ReviewMode` 与 `blind_seats`（校验模式与席位合法性）。
  2. Hub 派工与门禁默认回退（显式参数优先，未指定时自动读预设）：
     - `dispatch_task`（`tools.rs`）：若未显式指定 `vendor`/`model`/`reasoning_effort`，回退读取 `AgentRole::Worker` 预设（其中 `reasoning_effort` 未配置时再回退 `ReasoningEffort::Medium`）；
     - `run_pr_gate`（`tools.rs` 与 `http.rs`）：若未显式指定 `reviewers` / `review_mode`，按当前 `review_policy` 与 `AgentRole::Reviewer` / `blind_seats` 组装（仍保持对暂停 Gate / 无有效异构 Reviewer 的 409/400 明确拒绝）；
     - `start_council`（`tools.rs` 与 `http.rs`）：未显式指定席位时从 `review_policy.blind_seats` 组装。
  3. 同步检查 `model_surface` 测试，确保 `tools.rs` 声明的 Hub 工具与 CLI Hub 白名单保持一致。
- **必跑单测**：
  - 在 `bins/polyclaved/src/hub_api/tests.rs` 新增集成测试：
    - `GET/PUT` `/api/settings/role-presets` 与 `/api/settings/review-policy` 鉴权与持久化往返；
    - 配置 `Worker` 与 `Reviewer` 预设后，不传可选参数调用 `dispatch_task` / `run_pr_gate` 自动命中预设；显式传参时覆盖预设。

---

### Task 5：UI Settings 面板、弹窗联动与 Playwright 浏览器验收
- **提交信息**：`feat(ui): add role presets and 3-tier review mode controls in settings`
- **涉及文件**：
  - `apps/polyclave-app/ui/src/api/client.ts`
  - `apps/polyclave-app/ui/src/state/store.ts`
  - `apps/polyclave-app/ui/src/views/settings.ts`
  - `apps/polyclave-app/ui/src/views/flows.ts`
  - `apps/polyclave-app/ui/tests/role-presets-review-modes.mjs`（新建）
  - `apps/polyclave-app/ui/package.json`（将新测试加入 `test:browser`）
  - `DESIGN.md`（若新增了新的表单/卡片模式，按 `AGENTS.md` 同步记录）
- **实现要求**：
  1. `client.ts` & `store.ts`：接入 `rolePresets()`、`saveRolePreset(...)`、`reviewPolicy()`、`saveReviewPolicy(...)`，并在 `sync()` 中拉取。
  2. `settings.ts`：在 Settings 面板新增两个清晰分组（桌面端 1440px 与手机端 375px 均不横向溢出）：
     - **Role presets（角色预设）**：支持为 `Hub`、`Worker`、`Reviewer` 选择默认 `Vendor`、`Model` 与 `Reasoning effort`（`low` / `medium` / `high` / `xhigh` / `max` / `default`）并保存；
     - **Review mode（三级审查模式）**：提供 `Daily heterogeneous` / `Token-saver blind` / `Milestone cross-review` 切换，以及盲审席位（`blind_seats`）配置与保存。
  3. `flows.ts`（`openPrGateDialog`）：弹窗打开时优先用 `AgentRole::Reviewer` 预设预填 `reviewerVendor` 与 `model`（若预设厂商与 `run.vendor` 同厂商则回退异构默认），并在界面提示当前生效的审查模式（如 `Daily` / `Token-saver` / `Milestone`）。
- **必跑浏览器测试**：
  - 新建 `apps/polyclave-app/ui/tests/role-presets-review-modes.mjs`，覆盖：
    - 1440×900 与 375×812 视口；
    - 在 Settings 保存角色预设与切换三级审查模式（断言 `PUT` 请求体准确、刷新后回显一致）；
    - 打开 `Open PR Gate` 对话框确认预设预填生效；
    - 断言 `document.documentElement.scrollWidth <= innerWidth`，无任何控制台报错。

---

## 最终验证门禁与五问对抗自检（提交收尾必做）

1. **Rust 全量检查**：
   ```sh
   cargo fmt --all -- --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo test --locked --workspace
   ```
2. **协议与前端检查**：
   ```sh
   git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts
   cd apps/polyclave-app/ui && npx tsc --noEmit && npm run build && POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser
   ```
3. **五问对抗自检（必须按 `docs/LESSONS.md #18` 逐条核查并在 `HANDOFF.md` 如实记录）**：
   - 找反例（并发修改预设、同厂商 Reviewer 预设碰撞、`dsh` 遇到 `reasoning_effort` 或非默认模型、旧 SQLite 库升级）；
   - 查兜底与静默失败（`Max -> xhigh` 映射、未配置预设时的默认行为）；
   - 查存量状态与收尾（已开启 PR Gate 不被后续 Settings 修改破坏 `I1`）；
   - 查真实环境假设（标注真实 `codex` / `claude` CLI `--effort` / `-c model_reasoning_effort` 实跑留待真机验证）；
   - 如实分层汇报（区分「已用命令/测试实证」与「未覆盖、需真机验证」）。
4. **隐私扫描与交接**：
   - 运行 `bash scripts/privacy-scan.sh`，确认输出 `privacy-scan: clean`；
   - 按 `AGENTS.md` 报告格式追加结果至 `HANDOFF.md`（若在独立分支 `codex/stage3a-role-presets` 开发，保留分支供审查合并，勿强推或直接改写其他分支）。
