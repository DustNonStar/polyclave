# 当前交接 · 阶段 2.5 待整改 · 2026-12-24 UTC

[路线与验收](docs/superpowers/plans/v5/58-roadmap.md) · [Owner 六项决定](docs/superpowers/specs/v5/11-decisions.md) · [七票对账](HANDOFF.md#stage-25-closeout) · [仓库规则](AGENTS.md)

**仅限阶段 2.5 收尾。** Owner 发送接管指令后由 DeepSeek Flash Max 作为唯一内部 Hub 推进，Neon 外部监督。核对现场 internal_hub、epoch 5、s51f53f46、无在途任务及实际暂停状态。对话停下不证明宿主已暂停。若现场变化先对账，不自行切换主控。文档提交将前移 main；从实际最新干净基线开始，不固定从代码头 7fea0d19 派发。

1. 先复核现有检查、权限、预算和控制权。第一张收尾票从 S25-01/04 的重放续做结算与来源保护开始，按功能拆单。旧门禁取代、组合身份与基线同步参照 [D40](docs/superpowers/specs/v5/40-delivery-recovery.md)。不重派原七票。
2. 再按路线 B、C、D 处理重复失败、审查隔离、必要 CI 和稳定部署。在有效授权内串行交付，现有本机并发上限 3。优先由宿主准备 JobBranch、走 PR 门禁，核对独立审查、宿主检查、精确 head 的原生 CI、隐私扫描、批准、合入、读回和结算。阻塞时报告具体证据，不能绕过。
3. 仅已有权限的 Owner 操作可执行正式结算、旧门禁处置或配置变更。无法操作时列出最小待办，不写库。不要动未授权历史票或 wip 分支。阶段 2.5 无需再次合入旧设计冻结分支。
4. 全新只读独立增量复审 → 必要返工与复核 → D15 经验候选及核验 → 阶段报告与交接 → 停止。按 [D52 §14](docs/superpowers/specs/v5/52-evidence-and-efficiency.md) 分类记录干预。未经另批禁止阶段 3、无人监督推进、前端选型与改造。

沿用已授权模型、思考档和预算，不凭历史配置切换或自动降档。外部交接和用户报告中文。Polyclave 内部给美国模型用英文，给中国模型用中文。每次下发附带以下仓库限制。

Never use RunPod by any means. Use GitHub MCP only for assigned work in DustNonStar/polyclave. Read only unless the role and job both authorize the specific write under AGENTS.md. No live writes in tests or probes.
## 后续保留项（未授权启动）

阶段 2 的组合验证、阶段控制等已集成，实机边界见 [HANDOFF](HANDOFF.md)。阶段 3 再核对报告、盲审视图、通知、惰性封存、压缩和 F10 前端确认。Claude 交互 CLI 与 sdk-cli 的同条件对照仍为候选，不预设倍率。旧版完整交接见 Git 8529fd8b 的 NEXT.md。
