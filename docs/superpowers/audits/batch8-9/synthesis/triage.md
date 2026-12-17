# 八片联合复核 · 作者裁决草案

基线 `b33f4cd`，输入为 `344f391` 的 [8 份切片汇总](README.md)。[机器索引](triage.json) 可用原编号查询主组、证据差异和待验证要求。本文供[审计方案 §7.3](../../../plans/2026-12-09-batch8-9-full-audit.md#L252) 的作者裁决使用，不改变产品策略，不授权删减或启动 Batch 9。

**建议先看 15 组已确认的 P0 机制和 6 组证据尚不完整的 P0 风险。** 534 条记录中，90 条并为 41 组，444 条单列。485 组中有 259 组属于确认的 P0–P2，包含文档和流程问题。其余确认项为 37 组精简评估。确认的是各条限定事实，不能推断已经发生泄露、丢失或越权。

| 主类 | 原记录 | 归组后 | 确认 | 部分确认 | 待真机 | 未核实 | 驳回 |
|---|---|---|---|---|---|---|---|
| P0 | 22 | 21 | 15 | 3 | 3 | 0 | 0 |
| P1 | 177 | 156 | 111 | 33 | 11 | 0 | 1 |
| P2 | 231 | 211 | 133 | 65 | 5 | 8 | 0 |
| Cut | 104 | 97 | 37 | 55 | 1 | 0 | 4 |
| 合计 | 534 | 485 | 296 | 156 | 20 | 8 | 5 |

同一机制和触发路径优先使用现有编号作为主记录，保留所有切片证据。主记录的状态只适用于共同结论，原文的额外主张仍按各自证据处理。跨片模型名单按名称去重，代表提及范围，不按票数裁决。原始复合条目按主问题归档，次要关系在下方列出，所以 485 是复核组数，不能当作精确的独立缺陷数。计数保留驳回项以便对账。

## 需要作者决定的方向

| 议题 | 建议 | 另一选择及代价 | 来源 |
|---|---|---|---|
| 人工接受 | 保留人工终结，单列来源与操作者。历史 done/user 不能计入 R1。 | 新增独立终态更清楚，但涉及数据库迁移、协议和旧客户端。 | [S6-C01](slice-6-ui-tauri.json#L14)、[S1-C43](slice-1-docs-autonomy.json#L1342)、[S5a-C28](slice-5a-core-store-proto.json#L1162) |
| 额度与换厂商 | 默认停止并保存交接。重新授权前不增加费用或转移上下文。 | 允许预授权名单内限额切换能减少等待，需要规定数据边界和费用上限。 | [S1-C06](slice-1-docs-autonomy.json#L178)、[S7-C09](slice-7-benchmarks-ai.json#L318) |
| 常驻只读 manager | 仅复用公共资料和只读咨询。独立评审席位各自隔离，写入型 Worker 保持每次 Attempt 独立。 | 全部新建会话便于保持盲审，重复读取成本较高。 | [S7-C21](slice-7-benchmarks-ai.json#L742)、[S5a-C65](slice-5a-core-store-proto.json#L2588)、[S3-C19](slice-3-hub-providers.json#L825) |
| 暂停功能 | 先停新入口，保留历史、撤销、回滚与未决事项处理。 | 完整退役需先确定迁移、兼容与恢复策略。 | [S4-C83](slice-4-daemon-auth-mesh.json#L3581)、[S3-C48](slice-3-hub-providers.json#L2066)、[S3-C49](slice-3-hub-providers.json#L2141)、[S5a-C78](slice-5a-core-store-proto.json#L3114) |
| 门禁与复审 | 延续逐 SHA 复核和人工授权，补齐托管路径、跳过检查的接手者和拒绝入口。 | 收窄到本地工作流会影响已有托管配置和在途 Gate。 | [S2-C11](slice-2-hub-gate-scm.json#L438)、[S2-C12](slice-2-hub-gate-scm.json#L491)、[S2-C07](slice-2-hub-gate-scm.json#L237)、[S7-C17](slice-7-benchmarks-ai.json#L562) |

## P0 复核顺序

先核对已确认机制，再看部分确认与待真机风险。来源链接定位到切片 JSON 的原始记录，其中保留完整代码位置和修复建议。

| 主记录及同组来源 | 状态 | 问题 | 证据边界 | 建议验收 |
|---|---|---|---|---|
| [S2-C01](slice-2-hub-gate-scm.json#L14) | 确认 | 清理可能丢失合并提交独有内容 | R1 校验祖先与提交说明，没有保证线性。临时 Git 样本中 cherry 为空但合并树仍含独有文件。风险限于按补丁等价清理的路径。 | 对未被目标包含的合并提交保留引用。用独有合并结果覆盖项目与镜像清理，同时保留线性等价和 CAS 校验。 |
| [S3-C01](slice-3-hub-providers.json#L14) | 确认 | Council 提案获得用户来源 | 自动排队的模型提案经 hub_enqueue 写成 user，可成为建票授权依据。确认的是来源混淆，未证明能绕过 R1 合并。 | 改存带来源的 host observation，复查历史自动项。HTTP、MCP 都应拒绝提案单独授权，保留真实用户确认。 |
| [S3-C02](slice-3-hub-providers.json#L56) | 确认 | 恢复 Council 未绑定原项目和票据 | 入口校验当前项目和可选票据，按 ID 读取旧记录后未比对归属。终态可提前返回，运行态可混用新参数。 | 按项目、票据和 ID 联合加载。双项目交叉恢复分别验证终态无返回、运行态无调用。 |
| [S3-C03](slice-3-hub-providers.json#L87)、[S4-C03](slice-4-daemon-auth-mesh.json#L98) | 确认 | 流式错误可能携带凭据进入记录 | HTTP 错误显式过滤密钥，SSE 摘要传 None。与 M4 的下游判断相反，错误可经 Display 进入 host 消息和 change_log。是否实际回显取决于上游。 | 在解码后统一脱敏，错误持久化只允许安全字段。用合成标记覆盖分片、转义、消息、事件和数据库。 |
| [S4-C01](slice-4-daemon-auth-mesh.json#L14) | 确认 | 设备可扩大项目读取范围 | 注册只做路径规范化等检查，文件读取信任已登记根。已有相对路径限制无法替代根目录授权。 | 新增根须由所有者批准。验证设备只读获授权项目，注册失败不留会话。 |
| [S4-C02](slice-4-daemon-auth-mesh.json#L67)、[S5a-C16](slice-5a-core-store-proto.json#L581) | 确认 | 设备撤销与 SSE 订阅存在空档 | 认证先于订阅，撤销依赖瞬时事件，订阅后未再次核实设备。已有滞后断流保护。 | 订阅后复核有效性并绑定撤销版本，用屏障覆盖订阅前后撤销。 |
| [S4-C04](slice-4-daemon-auth-mesh.json#L129) | 确认 | 一次性审查继承守护进程环境 | 非 AGY 分支直接启动，部分环境覆盖未实现默认隔离。确认继承机制，未见真实凭据外传证据。 | 最小环境加独立工作目录与监督，假厂商只见允许项，实际权限接 S3-C27。 |
| [S5a-C01](slice-5a-core-store-proto.json#L14) | 确认 | 缓存清扫缺所有权证明 | 现有检查保护工作树边界及活动任务，仍按目录名认定缓存。失败、中断或超时闲置的工作树可能含唯一未提交成果。 | 只清扫由宿主登记的可再生产物。混合受跟踪、未跟踪及待裁决内容，验证跨重启均保留。 |
| [S5a-C02](slice-5a-core-store-proto.json#L43) | 确认 | 终结失败后过早排除旧写入者 | 异常收尾先删放行标记，再把写入者记为已排除和 Attempt 记为中断，聊天可能复用旧代。 | 先持久化不确定状态，只有明确排除写入者才可复用。分别在放行、收尾和重启间注入失败。 |
| [S5a-C03](slice-5a-core-store-proto.json#L72) | 确认 | 旧库重建丢失只读标志 | 先补 review_only 再重建 runs，重建遗漏该列。内存 SQLite 复跑实际 SQL 后字段消失，重新补列将 1 变为 0。涉及旧厂商表定义。 | 显式复制该列并校验迁移后结构。旧库含两种标志，首次及二次打开都要保值。 |
| [S5a-C04](slice-5a-core-store-proto.json#L137) | 确认 | 替换记忆未复核被替换项 | 确认要求只检查新候选，旧记录仅校验范围、类型和状态。Hub 可调用替换，存在绕过原确认边界的风险。 | 同事务校验新旧双方的来源与授权。受保护项由用户确认，普通同项目替换仍可用。 |
| [S5a-C05](slice-5a-core-store-proto.json#L166) | 确认 | 路径规则未严格按组件匹配 | 双星目录分支可在组件中途结束，宿主暂存与审查依赖该匹配结果。按票据范围授权风险定级，未证明错误完成。 | 按路径段处理目录通配，覆盖根、嵌套、相似文件名和多字节名，暂存与复核共用用例。 |
| [S5b-C01](slice-5b-os-adapters.json#L14) | 确认 | 宿主复制会话记录时信任可写目录 | 源和目标位于 Worker 可写项目树，检查与复制分开，未见完整的链接及目录归属约束。确认边界缺口，未验证实际越界读写。 | 仅从受信清单复制，拒绝链接及不明归属，使用私有原子写入，异常时保留源与目标。 |
| [S5b-C02](slice-5b-os-adapters.json#L43) | 确认 | 厂商凭据根与隔离规则不一致 | 初始化支持自定义来源，隔离规则主要按默认路径表生成。确认配置不一致，不推断凭据已外泄。 | 从同一规范化来源生成权限清单，未知根拒绝启动。合成文件验证四厂商默认与自定义配置。 |
| [S6-C01](slice-6-ui-tauri.json#L14) | 确认 | 人工接受被标为已验证 | 人工核对镜像 tip 后写入 done/user，通用标签和统计把所有 done 算作 Verified。证据卡能区分来源，开 Gate 仍要求 agent。 | 与 S5a-C28 一起处理。统一按 R1 来源展示和计数，单列人工处置及历史记录，回归无回执接受。 |
| [S4-C05](slice-4-daemon-auth-mesh.json#L182) | 部分确认 | Mesh 身份和传输不能独立证明对端 | 每机默认生成密钥，可配置共享根，使用自定义认证链并允许明文传输。保留潜在令牌暴露等级，未证明实际联邦或密钥泄露。 | 未满足身份与加密通道要求前默认停用，保留历史和拒绝策略。隔离双节点验证身份不符时拒绝。 |
| [S5a-C06](slice-5a-core-store-proto.json#L207) | 部分确认 | 独立 Git 辅助路径缺少隔离配置 | 部分静态辅助函数新建管理器，钩子目录为空，未继承常规隔离配置。报告所述外部执行效果未在本轮重放。 | 复用受控管理器，隔离目录有效性作为前置条件。只读检查所有路径的配置一致性。 |
| [S5b-C05](slice-5b-os-adapters.json#L162) | 部分确认 | 同厂商配置豁免范围过大 | 同厂商配置可能混存 Lead 设置和登录材料。配置共存不等于 Worker 已取得有效授权。 | 将登录所需材料与管理配置分开，只挂载最小集合。用虚构配置核对管理字段不可见。 |
| [S2-C02](slice-2-hub-gate-scm.json#L78) | 待真机 | 宿主准备 UI 依赖时未证明路径全程在工作树内 | 宿主先读取锁文件、准备依赖链接，再构造沙箱命令。末级检查不足以证明所有父目录均受控。按潜在隔离越界保留 P0，未证实真实越界写入。 | 将准备动作纳入隔离边界，逐级验证目录并拒绝不确定路径。用临时目录验证外部内容不变及正常离线复用。 |
| [S5b-C03](slice-5b-os-adapters.json#L84) | 待真机 | 进程环境中的敏感材料 | 存在通过环境提供认证材料的路径。原报告标注测试证据，本轮未独立验证实际设备上其他进程的可见范围。 | macOS 专用测试账户仅用合成标记，核对受监督进程及无关子任务的凭据隔离，诊断不得含原值。 |
| [S5b-C04](slice-5b-os-adapters.json#L117) | 待真机 | 系统凭据服务授权边界 | 特定厂商豁免与系统授权共同决定可见范围。已有测试验证必要能力，不能证明其他凭据可读。 | 隔离账户和临时凭据库中验证仅本厂商授权成功，其他服务拒绝，无真实密钥参与。 |

## 七组等级分歧

建议等级遵循实际影响。来源顺序以主记录在前。

| 来源和原等级 | 建议 | 裁决依据 |
|---|---|---|
| [S1-C09](slice-1-docs-autonomy.json#L275) P1 确认、[S5a-C41](slice-5a-core-store-proto.json#L1659) P2 部分确认、[S7-C15](slice-7-benchmarks-ai.json#L492) P2 确认 | P1 | 宿主将调用者文字赋予验证来源，后续检索会继承错误来源。未证实权限提升。 |
| [S2-C24](slice-2-hub-gate-scm.json#L1017) P1 确认、[S1-C22](slice-1-docs-autonomy.json#L707) P2 部分确认 | P1 | 实际批准记录可能缺执行者，影响审批追踪，范围限于复核分支。 |
| [S2-C25](slice-2-hub-gate-scm.json#L1048) P1 确认、[S1-C27](slice-1-docs-autonomy.json#L863) P2 确认 | P1 | 失败项会因完成标记失去重试机会，已影响恢复行为。 |
| [S3-C12](slice-3-hub-providers.json#L509) P1 确认、[S4-C72](slice-4-daemon-auth-mesh.json#L3141) P2 确认 | P1 | 数据库成功后文件更新可失败，用户看到的生效状态可能错误。 |
| [S4-C02](slice-4-daemon-auth-mesh.json#L67) P0 确认、[S5a-C16](slice-5a-core-store-proto.json#L581) P1 确认 | P0 | 设备撤销可能未能切断受保护事件流。按完整授权路径定级。 |
| [S7-C06](slice-7-benchmarks-ai.json#L195) P1 确认、[S1-C36](slice-1-docs-autonomy.json#L1111) P2 确认 | P1 | 已有任务因环境限制进入人工处置，属于已发生的流程中断。 |
| [S7-C08](slice-7-benchmarks-ai.json#L289) P1 部分确认、[S5a-C68](slice-5a-core-store-proto.json#L2692) P2 确认 | P1 | 挂起占用执行槽，保留 P1 风险。静默的判据未定，维持部分确认。 |

## Batch 9 前的依赖关系

- **交付与恢复**。核实旧库只读标志、写入者终结和路径边界后，才能依靠新一代 Attempt 继续工作。自动续办需要独立待办和精确目标，不能拿已写通知作为启动凭证。
- **评审**。先把报告传输、只读 Run 完成、评审裁决和人工批准分开。更换解析器或复用常驻线程之前，要能独立验证文件覆盖、来源和提交身份。
- **记忆与权限**。压缩前保留消息确认位置、项目、角色、来源、未决决策及授权有效期。恢复后重新验证权限，不能把摘要作为授权依据。删除项目时也要覆盖活动 manager。
- **宿主检查**。可复用依赖必须先证明路径受控，验证结果必须带平台、执行者和提交。现有脚本仍承接部分跳过项，不宜先删。
- **精简边界**。97 组精简评估含 4 组已驳回。按同一生产基线扣除新增适配代码再估算净减，依赖替代仍需证明净删至少 300 行。暂停功能涉及多层时只按实际差异计一次。

## 所有合并组

每组第一项为主记录。状态各自保留，未列出的原编号在机器索引中映射到自身。

| 原编号与状态 | 共同问题 | 归组依据与限定 |
|---|---|---|
| [S1-C09](slice-1-docs-autonomy.json#L275) P1 确认、[S5a-C41](slice-5a-core-store-proto.json#L1659) P2 部分确认、[S7-C15](slice-7-benchmarks-ai.json#L492) P2 确认 | 人工备注按宿主验证记忆写入 | 相同 record_run_memory 写入。按来源失真保留 P1，未证明提权。 |
| [S2-C07](slice-2-hub-gate-scm.json#L237) P1 确认、[S6-C10](slice-6-ui-tauri.json#L359) P1 确认 | 没有放弃待批门禁的路径 | 界面和宿主缺同一动作，终态判定另列。 |
| [S2-C11](slice-2-hub-gate-scm.json#L438) P1 确认、[S1-C01](slice-1-docs-autonomy.json#L13) P1 确认 | 作业分支缺托管发布闭环 | 相同的非本地作业分支拒绝路径，保留本地模式差异。 |
| [S2-C12](slice-2-hub-gate-scm.json#L491) P1 确认、[S1-C02](slice-1-docs-autonomy.json#L50) P1 确认 | 完整测试跳过后无人接手 | 同一 CI 专属检查分支，脚本是否可删另议。 |
| [S2-C23](slice-2-hub-gate-scm.json#L964) P1 确认、[S7-C01](slice-7-benchmarks-ai.json#L14) P1 确认 | 结构化批准与正文冲突 | 同一解析与章节校验路径，S7 的隔离复核补强了 S2。 |
| [S2-C24](slice-2-hub-gate-scm.json#L1017) P1 确认、[S1-C22](slice-1-docs-autonomy.json#L707) P2 部分确认 | 人工批准缺执行者记录 | 同一批准写入，按 S2 已核对的具体分支定 P1，不外推所有日志。 |
| [S2-C25](slice-2-hub-gate-scm.json#L1048) P1 确认、[S1-C27](slice-1-docs-autonomy.json#L863) P2 确认 | 部分清理失败仍登记完成 | 同一混合成功与错误分支。 |
| [S2-C54](slice-2-hub-gate-scm.json#L2208) P2 确认、[S7-C31](slice-7-benchmarks-ai.json#L1092) P2 部分确认 | 作业和单 Run 门禁重复组织评审 | 同一组分叉入口，仅确认重复组织，不推断可删比例。 |
| [S3-C03](slice-3-hub-providers.json#L87) P0 确认、[S4-C03](slice-4-daemon-auth-mesh.json#L98) P0 确认 | 流式错误可能携带凭据进入记录 | 同一错误从上游到消息持久化。确认过滤不一致，未验证真实泄露。 |
| [S3-C10](slice-3-hub-providers.json#L436) P1 部分确认、[S5a-C24](slice-5a-core-store-proto.json#L1017) P1 部分确认 | 恢复过早确认输入 | 均以线程存在推断已消费，缺本条输入确认，维持部分确认。 |
| [S3-C12](slice-3-hub-providers.json#L509) P1 确认、[S4-C72](slice-4-daemon-auth-mesh.json#L3141) P2 确认 | 技能数据库与文件写入分离 | 同一更新顺序，版本链另列。 |
| [S3-C32](slice-3-hub-providers.json#L1412) P2 确认、[S4-C55](slice-4-daemon-auth-mesh.json#L2466) P2 确认 | API 工具错误丢失类别 | 同一错误映射，不能与派工拒绝笼统合并。 |
| [S3-C33](slice-3-hub-providers.json#L1465) P2 确认、[S4-C54](slice-4-daemon-auth-mesh.json#L2424) P2 确认 | API 工具轮次耗尽缺诊断 | 同一八轮上限，保留上限。 |
| [S3-C48](slice-3-hub-providers.json#L2066) Cut 确认、[S7-C35](slice-7-benchmarks-ai.json#L1256) Cut 部分确认 | 暂停议会新执行 | 仍有可达入口，保留待决事项和历史。界面单列。 |
| [S3-C49](slice-3-hub-providers.json#L2141) Cut 确认、[S7-C36](slice-7-benchmarks-ai.json#L1321) Cut 部分确认 | 暂停演进与社区入口 | 同一后端停用建议，保留回滚和撤销。界面单列。 |
| [S4-C02](slice-4-daemon-auth-mesh.json#L67) P0 确认、[S5a-C16](slice-5a-core-store-proto.json#L581) P1 确认 | 设备撤销与 SSE 订阅存在空档 | Store 和端点描述同一窗口。保留端到端撤销风险 P0，未将局部存储问题另计。 |
| [S4-C19](slice-4-daemon-auth-mesh.json#L903) P1 待真机、[S5b-C07](slice-5b-os-adapters.json#L292) P1 待真机、[S1-C08](slice-1-docs-autonomy.json#L252) P1 待真机 | Windows 首启共享冲突待复现 | 同一并发启动用例及私有文件创建窗口。历史故障原因未确定，保留各自复验要求。 |
| [S4-C24](slice-4-daemon-auth-mesh.json#L1176) P1 确认、[S5a-C20](slice-5a-core-store-proto.json#L781) P1 确认 | 重复安装发出额外有效凭证 | 同一 setup 发证操作与存储结果。 |
| [S4-C26](slice-4-daemon-auth-mesh.json#L1319) P1 确认、[S5a-C19](slice-5a-core-store-proto.json#L728) P1 确认 | 门禁终态与项目删除资格不一致 | 具体是范围违规等状态的判断差异，独立于放弃入口。 |
| [S4-C27](slice-4-daemon-auth-mesh.json#L1350) P1 确认、[S5a-C18](slice-5a-core-store-proto.json#L675) P1 确认 | 项目删除未覆盖活动 manager | 同一删除检查遗漏角色。 |
| [S4-C28](slice-4-daemon-auth-mesh.json#L1381) P1 确认、[S5a-C17](slice-5a-core-store-proto.json#L610) P1 确认 | 项目删除后清理任务丢失 | 同一提交后失败窗口，不与门禁清理合并。 |
| [S4-C45](slice-4-daemon-auth-mesh.json#L2064) P2 确认、[S5a-C44](slice-5a-core-store-proto.json#L1806) P2 确认 | 回合凭证原值持久化 | 同一原值字段，日志过滤范围另见来源。 |
| [S4-C83](slice-4-daemon-auth-mesh.json#L3581) Cut 确认、[S7-C34](slice-7-benchmarks-ai.json#L1191) Cut 部分确认 | 暂停 Mesh 新执行 | 同一功能范围，保留撤销和旧数据访问。只合并停用提议，不按整模块可删估算。 |
| [S4-C86](slice-4-daemon-auth-mesh.json#L3718) Cut 部分确认、[S7-C32](slice-7-benchmarks-ai.json#L1121) Cut 部分确认 | Lead HTTP 客户端替换评估 | 同一手写客户端，保留取消、期限及体积上限，净删未证。 |
| [S4-C88](slice-4-daemon-auth-mesh.json#L3824) Cut 确认、[S1-C40](slice-1-docs-autonomy.json#L1271) Cut 确认 | 旧等待脚本 | 同一路径，按实际调用方决定退役。 |
| [S4-C98](slice-4-daemon-auth-mesh.json#L4241) Cut 确认、[S2-C65](slice-2-hub-gate-scm.json#L2738) Cut 部分确认 | 本地 SCM 拒绝式占位 | 同一客户端，保留防误调用边界，不直接删除。 |
| [S5a-C07](slice-5a-core-store-proto.json#L272) P1 确认、[S4-C31](slice-4-daemon-auth-mesh.json#L1526) P1 确认 | 重新激活未统一校验并发上限 | 同一旧 Run 准入路径。 |
| [S5a-C08](slice-5a-core-store-proto.json#L301) P1 部分确认、[S4-C32](slice-4-daemon-auth-mesh.json#L1557) P1 部分确认 | 持久化准入后调度失败缺补偿 | 同一先写后调度的窗口，影响取决于失败阶段。 |
| [S5a-C14](slice-5a-core-store-proto.json#L523) P1 确认、[S5b-C13](slice-5b-os-adapters.json#L623) P1 确认 | 失败收尾可能卡在诊断管道 | 同一 stderr 线程等待，区别桌面未消费的管道。 |
| [S5a-C21](slice-5a-core-store-proto.json#L846) P1 确认、[S1-C10](slice-1-docs-autonomy.json#L302) P1 确认 | Worker 指令未区分来源 | 同一 preamble，读审与普通任务均需区分不可信正文，未证明权限变化。 |
| [S5a-C55](slice-5a-core-store-proto.json#L2233) P2 部分确认、[S1-C28](slice-1-docs-autonomy.json#L890) P2 确认 | 自动关票遗留待处置 Run | 同一自动结算谓词及遗留注意项。 |
| [S5b-C06](slice-5b-os-adapters.json#L215) P1 确认、[S3-C18](slice-3-hub-providers.json#L794) P1 确认、[S7-C02](slice-7-benchmarks-ai.json#L43) P1 确认 | 请求信封小于合法报告上限 | 同一 Worker 入口，计一次。存储值与预览长度另列。 |
| [S6-C71](slice-6-ui-tauri.json#L2955) Cut 部分确认、[S7-C39](slice-7-benchmarks-ai.json#L1480) Cut 部分确认 | 宠物舞台停载评估 | 同一挂载点，当前可达。不得重复计算行数。 |
| [S7-C06](slice-7-benchmarks-ai.json#L195) P1 确认、[S1-C36](slice-1-docs-autonomy.json#L1111) P2 确认 | 环境受限与工作未完成混淆 | 同一提示缺口，已有 8.2 两例回合受影响，按 P1 处理。 |
| [S7-C07](slice-7-benchmarks-ai.json#L248) P1 确认、[S1-C05](slice-1-docs-autonomy.json#L141) P1 确认 | 代理缺少受控取消入口 | 相同工具表缺项，人的停止权独立，静默监测另列。 |
| [S7-C08](slice-7-benchmarks-ai.json#L289) P1 部分确认、[S5a-C68](slice-5a-core-store-proto.json#L2692) P2 确认 | Worker 缺静默进展判定 | 相同的 Worker 生命周期。按挂起影响暂列 P1，不能凭静默判死，实际误停率待测。 |
| [S7-C09](slice-7-benchmarks-ai.json#L318) P1 确认、[S1-C06](slice-1-docs-autonomy.json#L178) P1 确认、[S3-C09](slice-3-hub-providers.json#L361) P1 部分确认 | 额度耗尽缺结构化交接 | 共同落点为交接记录缺失。主动切换厂商的权限仍需裁决。 |
| [S7-C12](slice-7-benchmarks-ai.json#L405) P2 确认、[S1-C17](slice-1-docs-autonomy.json#L548) P2 确认 | Lead 详情不返回审查报告 | 同一 get_run 读取路径，Hub 截断与权限非本项结论。 |
| [S7-C21](slice-7-benchmarks-ai.json#L742) P2 部分确认、[S1-C24](slice-1-docs-autonomy.json#L782) P2 未核实 | 常驻上下文可能影响盲审独立性 | 同一议程设计风险，保留部分确认，尚无在用常驻方案可验。 |
| [S7-C22](slice-7-benchmarks-ai.json#L783) P2 确认、[S1-C25](slice-1-docs-autonomy.json#L809) P2 确认、[S3-C29](slice-3-hub-providers.json#L1297) P2 确认 | Batch 9 工具文件引用已过时 | 共同项为 tools.rs 移位。S3 的超时常量与 S1 的其他计划差异仍见来源。 |
| [S7-C28](slice-7-benchmarks-ai.json#L981) P2 确认、[S2-C52](slice-2-hub-gate-scm.json#L2109) P2 确认、[S3-C47](slice-3-hub-providers.json#L2035) P2 确认、[S4-C75](slice-4-daemon-auth-mesh.json#L3300) P2 确认、[S5a-C66](slice-5a-core-store-proto.json#L2629) P2 确认 | 事实包误分生产与测试行数 | 同一统计方法在不同文件的反例。额外的工具、表和路由漏计保留在来源，不拿修正估算作分母。 |

## 有关联但不能整体合并

| 主题 | 关联来源 | 独立处理的理由 |
|---|---|---|
| 暂停与存活 | [S1-C05](slice-1-docs-autonomy.json#L141)、[S7-C07](slice-7-benchmarks-ai.json#L248)、[S7-C08](slice-7-benchmarks-ai.json#L289)、[S4-C39](slice-4-daemon-auth-mesh.json#L1841)、[S5b-C24](slice-5b-os-adapters.json#L1186) | 人工停止、代理授权、静默判断和 ACP 截止各自验收。S1-C05 的静默部分由 S7-C08 跟踪。 |
| 事实包 | [S1-C31](slice-1-docs-autonomy.json#L981)、[S7-C29](slice-7-benchmarks-ai.json#L1022)、[S7-C30](slice-7-benchmarks-ai.json#L1063)、[S7-C28](slice-7-benchmarks-ai.json#L981)、[S4-C75](slice-4-daemon-auth-mesh.json#L3300)、[S3-C47](slice-3-hub-providers.json#L2035) | S1-C31 同时涉及工具与干预统计。路由、表与行数也要分开修正，原始索引保留。 |
| 人工接收 | [S6-C01](slice-6-ui-tauri.json#L14)、[S1-C11](slice-1-docs-autonomy.json#L336)、[S1-C43](slice-1-docs-autonomy.json#L1342)、[S1-C48](slice-1-docs-autonomy.json#L1457)、[S5a-C28](slice-5a-core-store-proto.json#L1162)、[S1-C09](slice-1-docs-autonomy.json#L275) | 展示来源、产品文案、操作者、命令参数、结构性检查与备注可信度分别核验，未推断自动合并。 |
| 放弃与删除 | [S2-C07](slice-2-hub-gate-scm.json#L237)、[S4-C26](slice-4-daemon-auth-mesh.json#L1319)、[S5a-C55](slice-5a-core-store-proto.json#L2233)、[S4-C27](slice-4-daemon-auth-mesh.json#L1350)、[S4-C28](slice-4-daemon-auth-mesh.json#L1381) | 缺放弃动作和终态不一致分别验证，不能以删除数据代替安全终止。 |
| 报告全程 | [S2-C23](slice-2-hub-gate-scm.json#L964)、[S7-C04](slice-7-benchmarks-ai.json#L101)、[S7-C26](slice-7-benchmarks-ai.json#L923)、[S4-C80](slice-4-daemon-auth-mesh.json#L3488)、[S1-C30](slice-1-docs-autonomy.json#L959)、[S5b-C06](slice-5b-os-adapters.json#L215)、[S3-C35](slice-3-hub-providers.json#L1538) | 判定冲突、格式、纠错、大小和预览是不同问题。只读任务完成不等于 Gate 批准。 |
| 宿主验证 | [S7-C05](slice-7-benchmarks-ai.json#L154)、[S2-C02](slice-2-hub-gate-scm.json#L78)、[S2-C49](slice-2-hub-gate-scm.json#L2016)、[S6-C57](slice-6-ui-tauri.json#L2268)、[S7-C06](slice-7-benchmarks-ai.json#L195)、[S2-C12](slice-2-hub-gate-scm.json#L491)、[S7-C18](slice-7-benchmarks-ai.json#L591)、[S1-C41](slice-1-docs-autonomy.json#L1293)、[S4-C89](slice-4-daemon-auth-mesh.json#L3903) | 依赖边界先于复用，开发环境与交付证据分开。检查未被接管前保留宿主脚本。 |
| Windows | [S4-C19](slice-4-daemon-auth-mesh.json#L903)、[S7-C19](slice-7-benchmarks-ai.json#L644)、[S4-C30](slice-4-daemon-auth-mesh.json#L1480)、[S5a-C58](slice-5a-core-store-proto.json#L2325)、[S4-C29](slice-4-daemon-auth-mesh.json#L1434)、[S5b-C22](slice-5b-os-adapters.json#L1124) | S7-C19 汇集两个故障类别，锁冲突与路径表示不能互证。S4-C29 还含独立的只读清理问题。 |
| 安装 | [S4-C23](slice-4-daemon-auth-mesh.json#L1123)、[S7-C11](slice-7-benchmarks-ai.json#L376)、[S4-C24](slice-4-daemon-auth-mesh.json#L1176)、[S4-C92](slice-4-daemon-auth-mesh.json#L4044) | 配置覆盖的多个形状中，S7-C11 只验证 TOML 数组表。另测重复发证和迁移。 |
| 远端准入 | [S4-C15](slice-4-daemon-auth-mesh.json#L691)、[S5a-C25](slice-5a-core-store-proto.json#L1051)、[S5a-C26](slice-5a-core-store-proto.json#L1080)、[S5a-C27](slice-5a-core-store-proto.json#L1121)、[S4-C16](slice-4-daemon-auth-mesh.json#L744) | S4-C15 同时涉及 Ticket 绑定和事务内复核，分开校验范围、容量、撤销与重派。 |
| 策略 | [S4-C12](slice-4-daemon-auth-mesh.json#L587)、[S5a-C62](slice-5a-core-store-proto.json#L2455)、[S4-C11](slice-4-daemon-auth-mesh.json#L545)、[S2-C46](slice-2-hub-gate-scm.json#L1912) | 更新丢字段、表约束、评审模式及风险计算并非同一判断。 |
| 暂停功能 | [S3-C48](slice-3-hub-providers.json#L2066)、[S3-C49](slice-3-hub-providers.json#L2141)、[S4-C104](slice-4-daemon-auth-mesh.json#L4438)、[S5a-C78](slice-5a-core-store-proto.json#L3114)、[S6-C66](slice-6-ui-tauri.json#L2654)、[S6-C69](slice-6-ui-tauri.json#L2825)、[S6-C70](slice-6-ui-tauri.json#L2890)、[S7-C37](slice-7-benchmarks-ai.json#L1386)、[S4-C83](slice-4-daemon-auth-mesh.json#L3581)、[S6-C67](slice-6-ui-tauri.json#L2719) | 运行入口、界面、持久数据、权限和历史恢复分层处理。跨层行数不能累加。 |
| 恢复 | [S5a-C02](slice-5a-core-store-proto.json#L43)、[S5a-C13](slice-5a-core-store-proto.json#L482)、[S5b-C15](slice-5b-os-adapters.json#L741)、[S5b-C09](slice-5b-os-adapters.json#L438)、[S3-C10](slice-3-hub-providers.json#L436)、[S7-C13](slice-7-benchmarks-ai.json#L434) | 写者存活、退出证明、输入确认与是否可续问需要独立依据。 |
| 派发 | [S1-C03](slice-1-docs-autonomy.json#L82)、[S3-C13](slice-3-hub-providers.json#L540)、[S4-C14](slice-4-daemon-auth-mesh.json#L660)、[S1-C42](slice-1-docs-autonomy.json#L1320)、[S7-C16](slice-7-benchmarks-ai.json#L533) | 缺本地基线、错误降级、派发后告警和跨层预检各有触发条件。 |
| 常驻 manager | [S7-C21](slice-7-benchmarks-ai.json#L742)、[S5a-C65](slice-5a-core-store-proto.json#L2588)、[S3-C19](slice-3-hub-providers.json#L825)、[S4-C27](slice-4-daemon-auth-mesh.json#L1350)、[S7-C20](slice-7-benchmarks-ai.json#L701)、[S7-C09](slice-7-benchmarks-ai.json#L318) | 身份、可见工具、删除互斥、压缩与额度交接分别约束。 |
| 发布 | [S2-C54](slice-2-hub-gate-scm.json#L2208)、[S2-C13](slice-2-hub-gate-scm.json#L555)、[S6-C09](slice-6-ui-tauri.json#L330)、[S7-C38](slice-7-benchmarks-ai.json#L1427)、[S2-C11](slice-2-hub-gate-scm.json#L438) | 重复实现、评审前发布、授权文案和评审模式互相关联，不能据此删除路径。 |
| 暂存 | [S5a-C70](slice-5a-core-store-proto.json#L2798)、[S5b-C44](slice-5b-os-adapters.json#L2027)、[S5a-C25](slice-5a-core-store-proto.json#L1051) | 可精简旧提示，不可顺带移除能力校验或远端作用域检查。 |
| 凭据 | [S3-C27](slice-3-hub-providers.json#L1198)、[S4-C04](slice-4-daemon-auth-mesh.json#L129)、[S5b-C03](slice-5b-os-adapters.json#L84)、[S5b-C04](slice-5b-os-adapters.json#L117)、[S5b-C05](slice-5b-os-adapters.json#L162)、[S6-C22](slice-6-ui-tauri.json#L899) | 原生工具、子进程环境、配置目录、系统授权与删除后状态需分别核验。 |
| 门禁恢复 | [S4-C34](slice-4-daemon-auth-mesh.json#L1630)、[S7-C03](slice-7-benchmarks-ai.json#L72)、[S2-C10](slice-2-hub-gate-scm.json#L407)、[S2-C26](slice-2-hub-gate-scm.json#L1101) | 启动互斥、通知后未启动、批准后未布防及合并后收尾分属不同中断点。 |
| 预算 | [S1-C04](slice-1-docs-autonomy.json#L109)、[S1-C29](slice-1-docs-autonomy.json#L917)、[S5a-C52](slice-5a-core-store-proto.json#L2134)、[S6-C40](slice-6-ui-tauri.json#L1605) | 工具权限、议程中的旧上限、累计额度和表单解析独立核验。 |
| 清理 | [S2-C01](slice-2-hub-gate-scm.json#L14)、[S5a-C34](slice-5a-core-store-proto.json#L1384)、[S5a-C01](slice-5a-core-store-proto.json#L14)、[S2-C25](slice-2-hub-gate-scm.json#L1048) | 合并树独有内容、提交拓扑、缓存所有权和清理登记分别处理。 |
| 咨询 | [S5a-C72](slice-5a-core-store-proto.json#L2856)、[S7-C14](slice-7-benchmarks-ai.json#L463) | 说明与返回不符是行为问题，删除接口涉及兼容性裁决。 |
| 网络 | [S5b-C32](slice-5b-os-adapters.json#L1554)、[S7-C25](slice-7-benchmarks-ai.json#L882) | 实际配置与历史文档口径分开核验，不能凭静态配置判定真实联网。 |
| 复审 | [S1-C07](slice-1-docs-autonomy.json#L220)、[S7-C17](slice-7-benchmarks-ai.json#L562) | 评审人直接写代码与修复提交没有独立复审是两个统计维度。 |

## 待真机与覆盖缺口

22 条待真机记录归入 20 组。以下按主记录列出，原始命令和验收条件均在机器索引保留。Windows 并发启动用例的历史建议有 20 和 30 次两种，建议按 30 次独立目录执行并记录每次结果。macOS 通过不能排除 Windows 竞争。

| 来源 | 问题 | 环境 | 已有基线 | 须补的证据 |
|---|---|---|---|---|
| [S2-C02](slice-2-hub-gate-scm.json#L78) | 宿主准备 UI 依赖时未证明路径全程在工作树内 | 5a/5b · macOS、Windows | `cargo test --offline --locked -p polyclave-hub ui_host_checks_reuse_matching_node_modules_and_fail_when_missing_or_stale` | 将准备动作纳入隔离边界，逐级验证目录并拒绝不确定路径。用临时目录验证外部内容不变及正常离线复用。 |
| [S2-C34](slice-2-hub-gate-scm.json#L1382) | 发布凭据隔离需宿主验证 | 5b · 发布凭据 | `cargo test --offline --locked -p polyclave-hub publish_token_never_reaches_argv_stderr_errors_events_or_the_database` | 限制凭据作用域与存续期，统一受控 Git 配置。在离线假凭据环境验证发布结束后无残留及日志无敏感信息。 |
| [S2-C62](slice-2-hub-gate-scm.json#L2618) | 历史镜像清理回填尚不能删除 | 5a · 迁移样本 | `cargo test --offline --locked -p polyclave-hub error_only_cleanup_retries_and_clean_project_is_recorded_once` | 只读检查旧版本迁移样本和支持范围。单机零行不足以批准删除。 |
| [S2-C69](slice-2-hub-gate-scm.json#L2862) | 发布 Git 配置边界有待验证 | 5b · Git 配置 | `cargo test --offline --locked -p polyclave-hub publish_credential_helper_answers_with_the_token_and_drops_other_helpers` | 在隔离夹具内验证发布配置固定、非授权进程不能变更配置。仅使用合成凭据。 |
| [S3-C21](slice-3-hub-providers.json#L920) | 续接时提示是否仍生效 | Hub · 原生续接 | `cargo test --offline --locked -p polyclave-hub switch_provider_replays_only_the_gap_and_missing_thread_rebuilds_without_new_input` | macOS 与 Windows 的各厂商隔离会话中比较首轮、续接、修改指令及重建后的有效提示，确认最新策略生效且不重复注入。 |
| [S3-C27](slice-3-hub-providers.json#L1198) | 原生工具隔离需要真机验收 | 5b · 厂商隔离 | `cargo test --offline --locked -p polyclaved one_shot_cli_args_passes_reasoning_effort_for_codex_and_claude` | 在隔离测试项目逐厂商记录实际可见工具和可读范围，检查盲审不共享 manager 历史、写入受拒且不遗留会话。 |
| [S3-C46](slice-3-hub-providers.json#L1967) | 额度命令能力和账户归属 | Hub · 用量探测 | `cargo test --offline --locked -p polyclave-hub timeout_is_fail_soft` | 授权测试环境按厂商版本核对支持性、账号和时间戳，使用最小环境，失败显示未知并保留有效探测。 |
| [S4-C19](slice-4-daemon-auth-mesh.json#L903)、[S5b-C07](slice-5b-os-adapters.json#L292)、[S1-C08](slice-1-docs-autonomy.json#L252) | Windows 首启共享冲突待复现 | 5b · Windows | `cargo test --offline --locked -p polyclaved concurrent_mcp_leads_share_one_daemon` | Windows 新状态目录并发启动多个 Lead，核对共享单个 PID、退出与重启，无共享冲突。 |
| [S4-C29](slice-4-daemon-auth-mesh.json#L1434) | 隔离目录和只读文件清理 | Daemon · 清理 | `cargo test --offline --locked -p polyclaved deletes_one_project_without_touching_the_other_or_repository` | 在临时双项目夹具核对含空格的实际目录、只读对象和链接，保留相邻项目及原仓库。 |
| [S4-C30](slice-4-daemon-auth-mesh.json#L1480) | Windows 项目路径键不统一 | 5a · 存储 | `cargo test --offline --locked -p polyclave-store deletes_a_registered_project_and_keeps_the_other` | Windows 用等价路径注册、改设置、读取并清理临时项目，核对只命中同一身份。 |
| [S4-C38](slice-4-daemon-auth-mesh.json#L1795) | 打包验收与真实产物不一致 | CLI · 发行 | `cargo test --offline --locked -p polyclaved packaged_setup_clean_home_dispatches_over_stdio` | Windows 从正式归档解压并用干净 HOME 完成 setup 和离线启动，macOS 对照公式核实目录。 |
| [S5a-C58](slice-5a-core-store-proto.json#L2325) | Windows 网络路径变体 | 5a · Windows | `cargo test --offline --locked -p polyclave-store sandbox_probe_and_default_host_checks_setting_agree` | 在 Windows 临时共享目录用普通与扩展路径读写设置、重开和删除，确认同一项目身份。 |
| [S5b-C03](slice-5b-os-adapters.json#L84) | 进程环境中的敏感材料 | 5b · 进程环境 | `cargo test --offline --locked -p polyclave-adapters each_vendor_reads_only_its_own_credential_and_keeps_package_configs_readable` | macOS 专用测试账户仅用合成标记，核对受监督进程及无关子任务的凭据隔离，诊断不得含原值。 |
| [S5b-C04](slice-5b-os-adapters.json#L117) | 系统凭据服务授权边界 | 5b · macOS | `cargo test --offline --locked -p polyclave-adapters macos_seatbelt_lets_confined_workers_stat_state_ancestors_and_agy_use_loopback_and_keychain` | 隔离账户和临时凭据库中验证仅本厂商授权成功，其他服务拒绝，无真实密钥参与。 |
| [S5b-C09](slice-5b-os-adapters.json#L438) | Windows Worker 回收完成性 | OS · Windows | `cargo test --offline --locked -p polyclave-os closing_the_control_handle_stops_a_released_worker` | Windows 通过真实监督入口运行包装器和长寿命帮助进程，取消及自然结束均须证明回收，不确定时隔离旧代。 |
| [S5b-C22](slice-5b-os-adapters.json#L1124) | Claude 项目目录命名兼容性 | Adapters · Claude | `cargo test --offline --locked -p polyclave-adapters hub_home_migration_copies_only_hub_claude_project_and_skips_worker_projects` | 授权的干净测试账户中核对真实目录命名、重试续接和清理，覆盖空格、Unicode 及 Windows 盘符。 |
| [S5b-C26](slice-5b-os-adapters.json#L1268) | 主机工具身份判定分叉 | Adapters · AGY | `cargo test --offline --locked -p polyclave-adapters permission_policies_enforce_host_tools_only_and_deny_all` | 统一解析后校验所有权，冲突信息拒绝。保留派生夹具，真实脱敏样本验证后再收窄。 |
| [S6-C22](slice-6-ui-tauri.json#L899) | 清空凭据后的原生状态 | 6 · 原生凭据 | `cargo test --offline --locked -p polyclave-app masked_from_result_distinguishes_unconfigured_from_real_errors` | 在隔离的 macOS 与 Windows 测试账户写入、读取、移除临时条目，确认运行中和重启后均失效，区分拒绝与不存在。 |
| [S6-C48](slice-6-ui-tauri.json#L1885) | 原生桥与导航边界 | 6 · 桌面桥 | `cd apps/polyclave-app/ui && POLYCLAVE_BROWSER_CHANNEL=chrome node tests/markdown-safety.mjs` | 分别在 WKWebView 和 WebView2 用隔离配置验证外链交给系统、非主窗口不可调用特权命令，记录允许范围。 |
| [S7-C19](slice-7-benchmarks-ai.json#L644) | Windows 路径和共享锁反复出错 | 7 · Windows 守护进程与 Store | `cargo test --offline --locked -p polyclaved concurrent_mcp_leads_share_one_daemon` | 在 Windows 独立目录循环运行并发启动测试 20 次，记录失败调用和文件归属，另跑 Store 路径测试覆盖扩展前缀。 |

另外，[S1-C01](slice-1-docs-autonomy.json#L13)、[S1-C06](slice-1-docs-autonomy.json#L178)、[S1-C22](slice-1-docs-autonomy.json#L707)、[S1-C23](slice-1-docs-autonomy.json#L740) 含补充验收。切片 1 还保留独立环境清单。所有切片的未读范围、只读无发现及沙箱限制按原口径列在机器索引 coverage，不将未列出视作无问题。

原先未核实的 P2 共九项，[S1-C14](slice-1-docs-autonomy.json#L452)、[S1-C16](slice-1-docs-autonomy.json#L516)、[S1-C18](slice-1-docs-autonomy.json#L575)、[S1-C23](slice-1-docs-autonomy.json#L740)、[S1-C24](slice-1-docs-autonomy.json#L782)、[S1-C33](slice-1-docs-autonomy.json#L1035)、[S1-C34](slice-1-docs-autonomy.json#L1057)、[S1-C35](slice-1-docs-autonomy.json#L1084)、[S1-C37](slice-1-docs-autonomy.json#L1143)。其中常驻评审风险与 S7-C21 归组，仍待设计裁决。

## 驳回项留档

| 来源 | 原提议 | 驳回原因 |
|---|---|---|
| [S2-C68](slice-2-hub-gate-scm.json#L2831) | ScopeViolation 并非未写入状态 | 门禁调用 record_scope_violations，存储层在非空时写入该状态，既有测试明确断言。 |
| [S3-C11](slice-3-hub-providers.json#L478) | 成功重建后仍永久保留旧 ID | 临时记录冲突时确实忽略插入，但完成事务会更新句柄和确认位置，推翻成功后永久丢失的结论。 |
| [S4-C95](slice-4-daemon-auth-mesh.json#L4148) | 测试字段带来生产运行负担 | 所举 claim_fault、api_provider、测试 setter 和读取钩子已有条件编译，驳回其计入生产布局的说法。 |
| [S6-C61](slice-6-ui-tauri.json#L2437) | 删除设置草稿恢复 | 语言切换会重建表单，现存恢复逻辑保护未提交修改。 |
| [S6-C72](slice-6-ui-tauri.json#L3008) | 删除手机面板切换 | 手机隐藏记忆快捷按钮，但审批跳转和记忆流程仍调用 setPanel。 |
