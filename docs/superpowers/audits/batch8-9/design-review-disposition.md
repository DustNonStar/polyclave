# v5 设计复核处置与实施边界

2026-12-14 · 对照 [Claude 原始复核](design-review-2026-12-14.md)、[主规范](../../specs/2026-11-26-polyclave-v5-rust-design.md)与[用户确认的六项决定](../../specs/v5/11-decisions.md#设计复核后的六项决定)。原报告保留当时的行号和状态。表内为文档处置，不能据此关闭代码缺陷、假定运行权限已经变更或宣称通过实测。

H、M、L 是本报告的局部编号，M01–M19 在正文和路线中指责任模块。原有 414 条追踪不重新分类。项目自身工作流的历史方向问题见 [PLAN-ISSUES](../../../../PLAN-ISSUES.md)。

| 复核项 | 依据 | 处置及验收重点 |
|---|---|---|
| H1 | [D06](../../specs/v5/06-fast-track.md) · [D12](../../specs/v5/12-review.md) | 直改验收独立于 R1，授权限次限时，核对累计变化与最终候选。 |
| H2 | [D33](../../specs/v5/33-native-capabilities.md) | 远端执行项目授权，写仓凭据隔离。 |
| H3 | [D33](../../specs/v5/33-native-capabilities.md) | 主模型与主要执行者异构，重要任务可严格核对。 |
| H4 | [D13](../../specs/v5/13-storage.md) | 排除整批待删对象后仍有可靠恢复来源。 |
| H5 | [D24](../../specs/v5/24-verification.md) · [D26](../../specs/v5/26-manager-task-access.md) | Manager 只能建议派发，Hub 决定。 |
| H6 | [路线](../../plans/v5/58-roadmap.md) | S3-C02、S5a-C04 纳入早期保护。 |
| M1 | [D06](../../specs/v5/06-fast-track.md) · [D08](../../specs/v5/08-merge.md) · [D22](../../specs/v5/22-worker-network.md) · [D31](../../specs/v5/31-minimax.md) | 主规范同步联网、模型顺序、关单、直改、记忆和项目识别。 |
| M2 | [D26](../../specs/v5/26-manager-task-access.md) | 决策 28 排除运行工作区与未交付引用，明确直改例外。 |
| M3 | [D33](../../specs/v5/33-native-capabilities.md) | 原生默认，用户硬限制无法执行时回退。 |
| M4 | [D19](../../specs/v5/19-budget.md) | 预留、消耗、补偿和返工分别记账。 |
| M5 | [D20](../../specs/v5/20-handoff.md) | 未知不冒充充足，按既有授权和已知约束启动。 |
| M6 | [D33](../../specs/v5/33-native-capabilities.md) · [D13](../../specs/v5/13-storage.md) | 隔离终态、后台对账与停写条件。 |
| M7 | [D01](../../specs/v5/01-project.md) · [D30](../../specs/v5/30-project-identity.md) | 一仓多项目，项目独立绑定。 |
| M8 | [D16](../../specs/v5/16-memory-retrieval.md) | 盲审检索允许清单覆盖原生入口。 |
| M9 | [D15](../../specs/v5/15-memory-curation.md) | 结构化主题键，新增与替换共用冲突检查。 |
| M10 | [D15](../../specs/v5/15-memory-curation.md) · [D30](../../specs/v5/30-project-identity.md) | 五个作用域的审核权及默认导入归属。 |
| M11 | [D18](../../specs/v5/18-acceptance.md) · [D24](../../specs/v5/24-verification.md) · [D25](../../specs/v5/25-verification-contract.md) | 自述不计覆盖，验证独立统计，人工接受后关联续验。 |
| M12 | [D17](../../specs/v5/17-authorization.md) · [D21](../../specs/v5/21-tailcat.md) | 按决策 48 与 2026-12-14 用户澄清，合并审查者转达的指令视为已取得用户授权，授权限于该条指令并单独记录来源；管理设备只调配总额内预算。 |
| M13 | [D08](../../specs/v5/08-merge.md) | 交付组与依赖组、版本组合及重新批准。 |
| M14 | [D07](../../specs/v5/07-scheduling.md) | 可控重任务排队，未托管负载以观测和降载验收。 |
| M15 | [D02](../../specs/v5/02-roundtable.md) | 默认三轮、计数重置、额度巡检与暂停恢复。 |
| M16 | [D22](../../specs/v5/22-worker-network.md) · [D13](../../specs/v5/13-storage.md) · [D29](../../specs/v5/29-orchestration.md) | R23 环境、R26 副本、R31 输出的实施与测试边界。 |
| M17 | [路线](../../plans/v5/58-roadmap.md) | M00 仅以基线作为公共前置，盲评限定模型任职。 |
| M18 | [收尾](closeout.md) | 按审阅篇号与追踪键分别定位。 |
| M19 | [角色](../../../../scripts/lead/README.md) | 主控分支与可选远程流程分开。 |
| M20 | [D19](../../specs/v5/19-budget.md) · [路线](../../plans/v5/58-roadmap.md) | 拒绝扣次方向已定，M16 待实现。项目自身是否全面经 Hub 开发的两项历史方向仍按原状态保留。 |
| L1 | [D26](../../specs/v5/26-manager-task-access.md) | 方案负责人规则适用于各模型。 |
| L2 | [D31](../../specs/v5/31-minimax.md) | 本机帮助、模拟服务和真实账号验证分开。 |
| L3 | [D28](../../specs/v5/28-review-sampling.md) | 改用实施者规则条号。 |
| L4 | [D20](../../specs/v5/20-handoff.md) | 启动区间明确排除已用 95% 的交接线。 |
| L5 | [D24](../../specs/v5/24-verification.md) | 验证策略追溯 S5b-C25。 |
| L6 | [D13](../../specs/v5/13-storage.md) · [D24](../../specs/v5/24-verification.md) | 待确认投递用户并通知 Hub。 |
| L7 | [D12](../../specs/v5/12-review.md) | 存储页面上线前使用待确认卡片。 |
| L8 | [D03](../../specs/v5/03-tools.md) | 未知外部副作用不自动重试。 |
| L9 | [D30](../../specs/v5/30-project-identity.md) | 仅根提交命中需要确认。 |
| L10 | [D32](../../specs/v5/32-task-workflows.md) · [D33](../../specs/v5/33-native-capabilities.md) | 确认标志、复查周期与入口次序。 |
| L11 | [当前](../../../../NEXT.md) | NEXT 标注基线与新设计。 |
| L12 | [D09](../../specs/v5/09-mobile.md) | 手机证据不完整时转桌面，M18 验收。 |
| L13 | [路线](../../plans/v5/58-roadmap.md) | 联邦开启前先关闭 R08、R09，条件验证成员仍需各自证据。 |
| L14 | [角色](../../../../scripts/lead/README.md) | 在主控手册澄清交接文件与权限，保留 AGENTS 原文及既有授权。 |
| L15 | [D30](../../specs/v5/30-project-identity.md) | 拆分混合记忆需重新归属和确认。 |
