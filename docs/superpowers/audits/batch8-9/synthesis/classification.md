# 八片审计 · 问题性质与决策权限

**485 组中，125 组按已确认的代码缺陷处理，其中 15 组为 P0。** 另有 76 组需要设计行为或接口、27 组属于架构优化。代码缺陷与设计问题都可能需要改代码。区分依据是既有约定是否足以判断正确行为。

[逐项分类与建议](classification-details.md) · [JSON 及反查表](classification.json) · [去重依据](triage.md) · [切片索引](README.md)

基线 `b33f4cd`，依据 `7efb46d` 的 485 个主组和 534 条来源。保留原严重度和证据状态。按当前最需要的处理步骤单选一类，同时保留潜在性质、建议负责人和相关方向议题。本文是审计建议，未改变现行授权、设计或排期。

| 处理类别 | 组数 | P0 | P1 | P2 | Cut | 建议负责人 |
|---|---|---|---|---|---|---|
| [A · 代码缺陷](classification-details.md#L7) | 125 | 15 | 75 | 35 | 0 | 实现负责人 |
| [B · 设计缺陷与能力缺口](classification-details.md#L139) | 76 | 0 | 30 | 46 | 0 | 技术负责人 |
| [C · 架构优化](classification-details.md#L222) | 27 | 0 | 0 | 27 | 0 | 技术负责人 |
| [D · 产品方向决策](classification-details.md#L256) | 5 | 0 | 4 | 1 | 0 | 项目所有者 |
| [E · 文档与流程](classification-details.md#L268) | 26 | 0 | 2 | 24 | 0 | 文档或流程负责人 |
| [F · 待验证](classification-details.md#L301) | 184 | 6 | 44 | 78 | 56 | 验证负责人 |
| [G · 精简与删除](classification-details.md#L492) | 37 | 0 | 0 | 0 | 37 | 技术负责人 |
| 已驳回留档 | 5 | 0 | 1 | 0 | 4 | 不分派 |
| 合计 | 485 | 21 | 156 | 211 | 97 | — |

### 如何解读

- **A 与 B**。S6-C03 的服务端已有必填规则，界面漏检可直接对照。S2-C07 缺少终止待批门禁的动作，需要先定义谁能操作、如何与执行中任务互斥、何时能删除项目。B 类包含尚未实现的能力，不能全算成设计错误。
- **C、E 与 G**。C 以保持现有行为为前提。E 包含手册、统计与审查流程。G 只确认候选现状，仍需检查调用方和回滚路径。原 97 组 Cut 中，37 组归 G，56 组先归 F，4 组已驳回。
- **F 优先于推断**。156 组部分确认、20 组待真机、8 组未核实，共 184 组。其候选去向为 A 81、B 21、C 7、D 6、E 13、G 56。不得把其中 81 组直接加到已确认代码缺陷中。部分确认项已有独立证据的子问题仍可单独评估。
- **D 与决策议题分别计数**。D 是已有事实但下一步取决于产品政策的主组。一个议题可以跨多个类别。A 类可以先修正不符合现有约定的行为，扩大功能、权限、费用或自动化范围才需另行决定。技术负责人和实现负责人是职责建议，不改变项目中对文件和合并权限的规定。

## 需要优先明确的五组政策边界

这里按主组计数，上一轮按议题计数，两者范围不同。建议在确实要改变行为时再选择，维持现状可采用下表的保守处理。

| 主记录 | 政策边界 | 维持现状时可做的工作 |
|---|---|---|
| [S1-C04](slice-1-docs-autonomy.json#L109) | T06 内部 Hub 无续额入口 | 澄清 Hub 与外部 Lead 的现有权限。 |
| [S4-C06](slice-4-daemon-auth-mesh.json#L254) | T08 配对和设备管理未区分授权层级 | 核对设备和所有者操作矩阵，防止自行扩大权限。 |
| [S7-C07](slice-7-benchmarks-ai.json#L248) | T07 代理缺少受控取消入口 | 保留人工停止并核对实际运行代际。 |
| [S7-C09](slice-7-benchmarks-ai.json#L318) | T02 额度耗尽缺结构化交接 | 保存交接，不自动换厂商或追加费用。 |
| [S5b-C32](slice-5b-os-adapters.json#L1554) | T09 联网策略缺少每次运行的显式选择 | 标注厂商实际网络范围，保留现行隔离。 |

## 方向议题索引

前五项沿用上一轮，后八项是额外提取的条件性选择。表中来源包括相关代码和证据缺口，**不代表所有关联项都要等人决定**。尤其是 T10–T13，应在相关改动进入范围且证据充分时再决定。

现有依据包括[决策 22](../../../specs/2026-11-26-polyclave-v5-rust-design.md#L113)、[决策 43](../../../specs/2026-11-26-polyclave-v5-rust-design.md#L226)和[决策 45](../../../specs/2026-11-26-polyclave-v5-rust-design.md#L235)。两轮返工上限及自动合并须显式授权均沿用。两版升级流程的差异暂按较新的决策 43 处理，未替作者恢复额外修正轮次。

| 议题 | 需要选择的边界 | 建议 | 替代方案或限制 | 相关主组 |
|---|---|---|---|---|
| T01 人工接受 | 是否为人工接受新增独立终态？ | 先按来源区分，修正标签、统计和审计记录，不动历史状态。 | 独立终态语义更明确，需迁移旧库与客户端。无论选择哪项，人工接受都不能成为 R1 证据。 | [S6-C01](slice-6-ui-tauri.json#L14)、[S1-C43](slice-1-docs-autonomy.json#L1342)、[S5a-C28](slice-5a-core-store-proto.json#L1162)、[S1-C11](slice-1-docs-autonomy.json#L336)、[S1-C09](slice-1-docs-autonomy.json#L275) |
| T02 额度与换厂商 | 耗尽后是否允许自动换厂商？ | 可先保存交接、显示原因，默认停下。 | 仅在预授权名单、费用上限及上下文传输范围内自动切换，否则维持人工批准。 | [S7-C09](slice-7-benchmarks-ai.json#L318)、[S3-C46](slice-3-hub-providers.json#L1967) |
| T03 常驻 manager | 哪些上下文可跨审查复用？ | 复用公共事实，隔离独立盲审。按较新的决策 43 将超轮次事项交主控。 | 如恢复 manager 修正机会，需明确与主控的分工和额外预算，不能沿用旧批准。 | [S7-C21](slice-7-benchmarks-ai.json#L742)、[S5a-C65](slice-5a-core-store-proto.json#L2588)、[S3-C19](slice-3-hub-providers.json#L825)、[S7-C20](slice-7-benchmarks-ai.json#L701)、[S2-C47](slice-2-hub-gate-scm.json#L1943) |
| T04 暂停功能 | 暂停新执行还是永久退役？ | 先限制新入口，保留历史、撤销、回滚及待决事项。 | 永久删除前另定迁移和恢复方案。通知渠道和记忆治理有独立用途，不随模块打包删除。 | [S3-C48](slice-3-hub-providers.json#L2066)、[S3-C49](slice-3-hub-providers.json#L2141)、[S4-C83](slice-4-daemon-auth-mesh.json#L3581)、[S4-C104](slice-4-daemon-auth-mesh.json#L4438)、[S5a-C78](slice-5a-core-store-proto.json#L3114)、[S6-C66](slice-6-ui-tauri.json#L2654)、[S6-C67](slice-6-ui-tauri.json#L2719)、[S6-C68](slice-6-ui-tauri.json#L2784)、[S6-C69](slice-6-ui-tauri.json#L2825)、[S6-C70](slice-6-ui-tauri.json#L2890)、[S7-C37](slice-7-benchmarks-ai.json#L1386) |
| T05 门禁与复审 | 何时允许调整人工终审或收窄托管支持？ | 沿用决策 43，保留本地与托管两种工作流。先补提交级证据、检查接手和拒绝路径。 | 自动合并或退役人工终审必须另获授权。现有程序偏离顺序可按既定规则纠正。 | [S1-C23](slice-1-docs-autonomy.json#L740)、[S2-C11](slice-2-hub-gate-scm.json#L438)、[S2-C12](slice-2-hub-gate-scm.json#L491)、[S2-C07](slice-2-hub-gate-scm.json#L237)、[S2-C13](slice-2-hub-gate-scm.json#L555)、[S7-C17](slice-7-benchmarks-ai.json#L562)、[S7-C38](slice-7-benchmarks-ai.json#L1427)、[S6-C56](slice-6-ui-tauri.json#L2215) |
| T06 Ticket 预算 | 内部 Hub 能否在总额内自行续额？ | 保留现行外部 Lead 和人工入口，先对齐界面、文档与宿主上限。 | 授权内部工具须限定逐任务总额、审批与审计。Gate 两轮返工上限单独遵循决策 22、43。 | [S1-C04](slice-1-docs-autonomy.json#L109)、[S1-C29](slice-1-docs-autonomy.json#L917)、[S2-C45](slice-2-hub-gate-scm.json#L1870)、[S5a-C52](slice-5a-core-store-proto.json#L2134)、[S6-C40](slice-6-ui-tauri.json#L1605) |
| T07 代理干预运行 | 允许哪些代理取消或续问正在执行的 Run？ | 保留人工紧急停止，先显示活动和可恢复状态。 | 新增工具必须绑定授权、当前 Attempt 和串行保护。决策 45 规定保护要求，不代表自动授予权限。 | [S7-C07](slice-7-benchmarks-ai.json#L248)、[S7-C13](slice-7-benchmarks-ai.json#L434)、[S7-C08](slice-7-benchmarks-ai.json#L289)、[S4-C39](slice-4-daemon-auth-mesh.json#L1841)、[S5a-C11](slice-5a-core-store-proto.json#L412) |
| T08 设备管理权限 | 配对设备能否再配对、改策略或扩大项目范围？ | 默认不转授权，先修复已确认的越界与身份混用。 | 如允许远程管理，按能力单独授权并支持撤销，不能只靠界面隐藏。 | [S4-C06](slice-4-daemon-auth-mesh.json#L254)、[S4-C08](slice-4-daemon-auth-mesh.json#L404)、[S4-C01](slice-4-daemon-auth-mesh.json#L14)、[S4-C07](slice-4-daemon-auth-mesh.json#L329)、[S6-C54](slice-6-ui-tauri.json#L2121) |
| T09 Worker 联网 | 是否启用按任务授权的联网策略？ | 先标明当前允许范围与实际验证结果，保留已有隔离。 | 增加任务级开关须明确必要厂商连接、离线任务及各平台执行能力。 | [S5b-C32](slice-5b-os-adapters.json#L1554)、[S5b-C30](slice-5b-os-adapters.json#L1448)、[S5b-C31](slice-5b-os-adapters.json#L1501)、[S7-C25](slice-7-benchmarks-ai.json#L882) |
| T10 历史和清理 | 是否限制多父提交并设自动清理期限？ | 未经证明可恢复的成果继续保留，先纠正误删条件。 | 改变支持的提交历史或引入自动过期需要先核对历史库与恢复方案。 | [S5a-C34](slice-5a-core-store-proto.json#L1384)、[S5a-C45](slice-5a-core-store-proto.json#L1847)、[S5a-C35](slice-5a-core-store-proto.json#L1437)、[S2-C01](slice-2-hub-gate-scm.json#L14)、[S5a-C01](slice-5a-core-store-proto.json#L14)、[S5a-C48](slice-5a-core-store-proto.json#L1982) |
| T11 社区外发 | 保留社区功能时，默认发送目标和同意范围如何定义？ | 预览与授权分开，缺明确目标不外发。 | 允许配置目标前要能核实接收方、撤回同意并限制凭据范围。若退役则无需新增外发路径。 | [S4-C44](slice-4-daemon-auth-mesh.json#L2029)、[S6-C18](slice-6-ui-tauri.json#L723)、[S6-C70](slice-6-ui-tauri.json#L2890) |
| T12 停服语义 | 重启时是否要改变取消在途 Run 的现行约定？ | 保留现有取消行为及测试，先告知影响。 | 如支持暂停后续跑，需要重新规定进程归属和恢复边界。仅修复关机等待无需改变语义。 | [S4-C58](slice-4-daemon-auth-mesh.json#L2592)、[S4-C21](slice-4-daemon-auth-mesh.json#L1039)、[S4-C60](slice-4-daemon-auth-mesh.json#L2698) |
| T13 支持范围 | 哪些既有工作流、平台入口和可见功能可以退役？ | 按现有支持范围修正文案，保留兼容入口。每项分别核实使用情况。 | 只有实际缩小支持范围时才逐项决定。代码合并、删除已证实无调用的内部包装由技术负责人处理。 | [S1-C38](slice-1-docs-autonomy.json#L1185)、[S1-C39](slice-1-docs-autonomy.json#L1229)、[S1-C37](slice-1-docs-autonomy.json#L1143)、[S6-C74](slice-6-ui-tauri.json#L3066)、[S5b-C41](slice-5b-os-adapters.json#L1916)、[S6-C71](slice-6-ui-tauri.json#L2955)、[S6-C59](slice-6-ui-tauri.json#L2379)、[S6-C65](slice-6-ui-tauri.json#L2625)、[S6-C62](slice-6-ui-tauri.json#L2466)、[S7-C14](slice-7-benchmarks-ai.json#L463)、[S5a-C72](slice-5a-core-store-proto.json#L2856) |

## P0 分流

已确认的 15 组分到 A，另 6 组分到 F。确认指观察到失效机制，不推断已发生实际损失。优先复核以下边界，保留每条来源的验收限制。

| 主记录 | 处理 | 事项 | 现有证据与限制 |
|---|---|---|---|
| [S2-C01](slice-2-hub-gate-scm.json#L14) | A · 确认 | 清理可能丢失合并提交独有内容 | R1 校验祖先与提交说明，没有保证线性。临时 Git 样本中 cherry 为空但合并树仍含独有文件。风险限于按补丁等价清理的路径。 |
| [S3-C01](slice-3-hub-providers.json#L14) | A · 确认 | Council 提案获得用户来源 | 自动排队的模型提案经 hub_enqueue 写成 user，可成为建票授权依据。确认的是来源混淆，未证明能绕过 R1 合并。 |
| [S3-C02](slice-3-hub-providers.json#L56) | A · 确认 | 恢复 Council 未绑定原项目和票据 | 入口校验当前项目和可选票据，按 ID 读取旧记录后未比对归属。终态可提前返回，运行态可混用新参数。 |
| [S3-C03](slice-3-hub-providers.json#L87) | A · 确认 | 流式错误可能携带凭据进入记录 | HTTP 错误显式过滤密钥，SSE 摘要传 None。与 M4 的下游判断相反，错误可经 Display 进入 host 消息和 change_log。是否实际回显取决于上游。 |
| [S4-C01](slice-4-daemon-auth-mesh.json#L14) | A · 确认 | 设备可扩大项目读取范围 | 注册只做路径规范化等检查，文件读取信任已登记根。已有相对路径限制无法替代根目录授权。 |
| [S4-C02](slice-4-daemon-auth-mesh.json#L67) | A · 确认 | 设备撤销与 SSE 订阅存在空档 | 认证先于订阅，撤销依赖瞬时事件，订阅后未再次核实设备。已有滞后断流保护。 |
| [S4-C04](slice-4-daemon-auth-mesh.json#L129) | A · 确认 | 一次性审查继承守护进程环境 | 非 AGY 分支直接启动，部分环境覆盖未实现默认隔离。确认继承机制，未见真实凭据外传证据。 |
| [S5a-C01](slice-5a-core-store-proto.json#L14) | A · 确认 | 缓存清扫缺所有权证明 | 现有检查保护工作树边界及活动任务，仍按目录名认定缓存。失败、中断或超时闲置的工作树可能含唯一未提交成果。 |
| [S5a-C02](slice-5a-core-store-proto.json#L43) | A · 确认 | 终结失败后过早排除旧写入者 | 异常收尾先删放行标记，再把写入者记为已排除和 Attempt 记为中断，聊天可能复用旧代。 |
| [S5a-C03](slice-5a-core-store-proto.json#L72) | A · 确认 | 旧库重建丢失只读标志 | 先补 review_only 再重建 runs，重建遗漏该列。内存 SQLite 复跑实际 SQL 后字段消失，重新补列将 1 变为 0。涉及旧厂商表定义。 |
| [S5a-C04](slice-5a-core-store-proto.json#L137) | A · 确认 | 替换记忆未复核被替换项 | 确认要求只检查新候选，旧记录仅校验范围、类型和状态。Hub 可调用替换，存在绕过原确认边界的风险。 |
| [S5a-C05](slice-5a-core-store-proto.json#L166) | A · 确认 | 路径规则未严格按组件匹配 | 双星目录分支可在组件中途结束，宿主暂存与审查依赖该匹配结果。按票据范围授权风险定级，未证明错误完成。 |
| [S5b-C01](slice-5b-os-adapters.json#L14) | A · 确认 | 宿主复制会话记录时信任可写目录 | 源和目标位于 Worker 可写项目树，检查与复制分开，未见完整的链接及目录归属约束。确认边界缺口，未验证实际越界读写。 |
| [S5b-C02](slice-5b-os-adapters.json#L43) | A · 确认 | 厂商凭据根与隔离规则不一致 | 初始化支持自定义来源，隔离规则主要按默认路径表生成。确认配置不一致，不推断凭据已外泄。 |
| [S6-C01](slice-6-ui-tauri.json#L14) | A · 确认 | 人工接受被标为已验证 | 人工核对镜像 tip 后写入 done/user，通用标签和统计把所有 done 算作 Verified。证据卡能区分来源，开 Gate 仍要求 agent。 |
| [S2-C02](slice-2-hub-gate-scm.json#L78) | F · 待真机 | 宿主准备 UI 依赖时未证明路径全程在工作树内 | 宿主先读取锁文件、准备依赖链接，再构造沙箱命令。末级检查不足以证明所有父目录均受控。按潜在隔离越界保留 P0，未证实真实越界写入。 |
| [S4-C05](slice-4-daemon-auth-mesh.json#L182) | F · 部分确认 | Mesh 身份和传输不能独立证明对端 | 每机默认生成密钥，可配置共享根，使用自定义认证链并允许明文传输。保留潜在令牌暴露等级，未证明实际联邦或密钥泄露。 |
| [S5a-C06](slice-5a-core-store-proto.json#L207) | F · 部分确认 | 独立 Git 辅助路径缺少隔离配置 | 部分静态辅助函数新建管理器，钩子目录为空，未继承常规隔离配置。报告所述外部执行效果未在本轮重放。 |
| [S5b-C03](slice-5b-os-adapters.json#L84) | F · 待真机 | 进程环境中的敏感材料 | 存在通过环境提供认证材料的路径。原报告标注测试证据，本轮未独立验证实际设备上其他进程的可见范围。 |
| [S5b-C04](slice-5b-os-adapters.json#L117) | F · 待真机 | 系统凭据服务授权边界 | 特定厂商豁免与系统授权共同决定可见范围。已有测试验证必要能力，不能证明其他凭据可读。 |
| [S5b-C05](slice-5b-os-adapters.json#L162) | F · 部分确认 | 同厂商配置豁免范围过大 | 同厂商配置可能混存 Lead 设置和登录材料。配置共存不等于 Worker 已取得有效授权。 |

## 逐项归类口径

| 分类 | 判定与处理 |
|---|---|
| [A · 代码缺陷](classification-details.md#L7) | 已有行为约定或一致性要求，当前实现违反它。保留原权限和行为边界，验证回归。 |
| [B · 设计缺陷与能力缺口](classification-details.md#L139) | 需先定义状态、恢复条件、数据来源或接口行为。含缺失的产品能力，不等于现有实现出错。 |
| [C · 架构优化](classification-details.md#L222) | 优先处理重复、耦合、性能与维护成本，保持外部行为和安全约束。 |
| [D · 产品方向决策](classification-details.md#L256) | 事实已经明确，但是否新增权限、成本或自动行为须由所有者选择。 |
| [E · 文档与流程](classification-details.md#L268) | 校正文档、统计、验收或协作流程，遵循原文件维护权限。 |
| [F · 待验证](classification-details.md#L301) | 证据尚不完整，先补证。括号内为证实后建议去向，不代表已确认。 |
| [G · 精简与删除](classification-details.md#L492) | 已确认候选的现状，仍须核对调用、迁移与回滚。确认可达性不表示允许删除。 |

原始编号查询可先在 classification.json 的 source_to_group 查得主编号，再查 records。涉及多项机制的来源仍按原跨片归组保留，不把关联项额外计数。未采纳的五项保留驳回原因，无后续任务。
