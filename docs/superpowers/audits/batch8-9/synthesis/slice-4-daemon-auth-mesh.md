# 切片 4 · 守护进程、设备授权与 Mesh

**五份报告均为 REQUEST CHANGES。** 建议先处理项目根目录授权、设备撤销和一次性审查隔离。另有一项跨片重复风险，以及一项仍需确认部署条件的 Mesh 风险。

按[方案 §7](../../../plans/2026-12-09-batch8-9-full-audit.md#L237) 对照 `b33f4cd` 和[五份报告](../slice-4-daemon-auth-mesh/)。[JSON](slice-4-daemon-auth-mesh.json) 提供全部源码位置、原始等级、反查表和验收命令。文中 Cxx 指 S4-Cxx。

| 原始编号 | 汇总记录 | P0 | P1 | P2 | Cut 评估 | 驳回 |
|---:|---:|---:|---:|---:|---:|---:|
| 173 | 104 | 5 | 33 | 44 | 21 | 1 |

65 项确认、34 项部分确认、4 项待真机、1 项驳回。等级统计排除驳回项。按机制和位置合并，同一模型只计一次。票数表示相关报告数量，可能包含相反意见。确认限于证据列所列事实，不能推定已发生泄漏或越权。Cut 记录含建议保留项，涉及行数不等于净删行数。

## 优先级与分歧

- **C01、C02 先划清设备边界。** 登记项目根与读取其内容需要串起来审核。撤销问题仅 Codex 提出，现有设备验证与事件断流分别有效，两者之间仍有订阅空档。保留远端凭证与身份双重验证，不能把本机 CLI、配对设备和所有者视为同一角色。
- **C03、C04 分别处理流式错误和进程环境。** C03 与 S3-C03 共用修复。C04 已核对非 AGY 一次性审查的启动路径。原生工具最终权限仍交 S3-C27 实测。
- **C05 暂列 P0，部分确认。** 默认各自生成密钥，显式共享配置也存在。按允许的传输方式与信任范围定级，未以真实节点复现。建议先冻结新执行，是否退役交作者决定。现有本地配对与撤销不能随 Mesh 一并删除。
- **C09、C11 保留原报告 P0，综合定为 P1。** 混合回合仍有用户来源判断。单 Run 关闭独立审查仍受 R1 和批准条件约束，作业分支直接拒绝关闭。未据此判定错误完成。
- **C95 驳回部分测试字段计入生产布局的说法。** 条件编译已生效，测试辅助代码位置仍可整理。

## 跨片验证与 Batch 9

**S1-C19 建票重试。** [Lead 工具](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L594) 的真实 stdio 客户端以禁用自动启动的方式连接临时回环 HTTP 替身。真实 mcp-lead 连接临时回环 HTTP 替身，首次依据消息成功、建票返回 503。同参重试产生不同 request_id，第二次引用消息 3 而非 1。未验证真实数据库重复建票。使用贯穿两次写入的稳定意图 ID，或合并为原子建票操作，验证响应丢失后的重试。 此补证不增加本片原始编号。

- 统一设备身份与操作能力校验，工具和 HTTP 共用票据状态迁移。C01、C02、C06–14。
- 分开管理常驻会话、一次性审查和进程监督，议程 #22 不复用盲审的身份或历史。C04、C27、C35–36，接 S2-C39、S3-C27。
- 把任务准入、关机排空、门禁互斥与中断恢复作为独立生命周期处理。C21、C31–34。
- 将 Mesh 的启动与存储迁移解耦，冻结期间不改变本地设备配对和撤销。C05、C15–18、C83。

- C54、C55、C72 分别复用 S3-C33、S3-C32、S3-C12。切片 5a 接手事务、幂等与路径迁移，5b 接手 Windows 启动及进程监督，6 核对设备页面与实际操作权限。

## P0

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C01](../../../../../bins/polyclaved/src/routes.rs#L468) | **设备可扩大项目读取范围** · 确认 | agreed-3/5<br>codex F01、agy F1、minimax F22 | 注册只做路径规范化等检查，文件读取信任已登记根。已有相对路径限制无法替代根目录授权。 | 新增根须由所有者批准。验证设备只读获授权项目，注册失败不留会话。  |
| [C02](../../../../../bins/polyclaved/src/auth.rs#L119) | **撤销与事件订阅存在空档** · 确认 | agreed-1/5 · single-source<br>codex F02 | 认证先于订阅，撤销依赖瞬时事件，订阅后未再次核实设备。已有滞后断流保护。 | 订阅后复核有效性并绑定撤销版本，用屏障覆盖订阅前后撤销。  |
| [C03](../../../../../crates/polyclave-hub/src/api_provider.rs#L239) | **上游错误可能进入会话记录** · 确认 | agreed-1/5 · single-source<br>codex F04 | 流式错误缺少与普通 HTTP 错误一致的凭据过滤，持久化和事件为潜在下游。复用 S3-C03。 | 合成标记覆盖消息、日志与事件，不重复计入总账。  |
| [C04](../../../../../bins/polyclaved/src/hub_api.rs#L449) | **一次性审查继承守护进程环境** · 确认 | agreed-3/5<br>agy F5、claude F3、minimax F47 | 非 AGY 分支直接启动，部分环境覆盖未实现默认隔离。确认继承机制，未见真实凭据外传证据。 | 最小环境加独立工作目录与监督，假厂商只见允许项，实际权限接 S3-C27。  |
| [C05](../../../../../bins/polyclaved/src/hub_api.rs#L1234) | **Mesh 身份和传输不能独立证明对端** · 部分确认 | agreed-4/5<br>codex F15、agy F4、dsh F7、minimax F6 + F7 + F36 | 每机默认生成密钥，可配置共享根，使用自定义认证链并允许明文传输。保留潜在令牌暴露等级，未证明实际联邦或密钥泄露。 | 未满足身份与加密通道要求前默认停用，保留历史和拒绝策略。隔离双节点验证身份不符时拒绝。  |

## P1

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C06](../../../../../bins/polyclaved/src/auth.rs#L144) | **配对和设备管理未区分授权层级** · 确认 | agreed-5/5<br>agy F1、codex F03、claude F1、dsh F3、minimax F2 | 配对签发与关机、删除项目采用不同身份判断，设备凭证和所有者能力未集中定义。 | 制定按操作划分的授权矩阵，覆盖所有者、CLI、配对设备、撤销态，防止设备自行扩权。  |
| [C07](../../../../../bins/polyclaved/src/auth.rs#L119) | **远端标记与设备身份混用** · 确认 | agreed-5/5<br>agy F1、codex F03、claude F8、dsh F3、minimax F3 | 关票与扩预算按连接来源判断，审核者身份按是否为设备判断。拒绝提示与实际规则不一致。 | 显式声明各操作所需能力，分别验证本地 CLI 和绑定远端身份的设备，不假定凭证可跨入口使用。  |
| [C08](../../../../../bins/polyclaved/src/hub_api/http.rs#L432) | **控制面设置的授权边界不清** · 部分确认 | agreed-4/5<br>agy F1、claude F1、minimax F49 + F77、codex F03 | 设备认证后可到达策略写入，Lead 暴露相关工具。未见所有设置均须所有者的统一规定。 | 把改变审批、合并及全局配置的能力独立授权，工具元数据反映副作用，保留授权 CLI。  |
| [C09](../../../../../crates/polyclave-store/src/hub.rs#L281) | **混合回合中的建票依据过宽** · 部分确认 | agreed-2/5<br>agy F2、codex F28 | 同一回合可合并多条来源，查询仍要求 user，只有 host 时不能单独授权。混合输入未绑定具体意图。 | 强制绑定明确用户消息并校验范围。覆盖仅 host、多用户、混合来源，与 S3-C01 分开。  |
| [C10](../../../../../bins/polyclaved/src/hub_api/tools.rs#L657) | **工具关票未使用统一约束** · 确认 | agreed-1/5 · single-source<br>codex F28 | 直接改状态绕开常规关闭对运行中和远端预留的检查。Ticket 完成与 Run 核验是不同状态。 | 共用事务内关闭逻辑，验证进行中和预留工作均拒绝。  |
| [C11](../../../../../bins/polyclaved/src/hub_api/tools.rs#L766) | **单 Run 审查模式可偏离策略** · 确认 | agreed-2/5<br>agy F3、minimax F43 | 工具声明与运行时取值不一致。单 Run 可不选审查者，JobBranch 明拒，仍有人工批准和 SHA 检查，未证明错误 done。 | 由宿主决定可降级范围，验证两类门禁和各入口均遵守已存策略。  |
| [C12](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L1175) | **更新部分策略重置其他字段** · 确认 | agreed-1/5 · single-source<br>dsh F2 | auto_gate_on_done 缺省沿用旧值，SCM 策略与返工次数却回到默认值及 2。 | 事务内合并显式字段，预置非默认策略后仅更新 mode 并核对余项。  |
| [C13](../../../../../bins/polyclaved/src/hub_api/tools.rs#L159) | **归属拒绝泄露其他项目详情** · 确认 | agreed-2/5<br>agy F12、minimax F58 | 准备请求先构造含路径、票据的错误，再检查调用会话。未见成功跨项目启动。 | 先限定会话与项目，越界和不存在返回同样的安全摘要。  |
| [C14](../../../../../bins/polyclaved/src/hub_api/http.rs#L61) | **工具取消与参数处理分叉** · 部分确认 | agreed-1/5 · single-source<br>agy F12 | HTTP MCP 直接调用工具，未与带 stop 的执行器共用取消检查。空参数行为也需统一。 | 共用入口，验证取消后不再准入新工作，空参数按 schema 处理。  |
| [C15](../../../../../bins/polyclaved/src/hub_api/http.rs#L2034) | **Mesh 校验与准入分离** · 确认 | agreed-3/5<br>codex F16、minimax F11、agy F4 | 接收方请求未绑定本地 Ticket，最初查询节点与暂停状态，串行准入侧只重核容量等局部条件。 | 将授权版本纳入同一准入事务，撤销和暂停与准入并发时保持拒绝。  |
| [C16](../../../../../crates/polyclave-mesh/src/lib.rs#L230) | **仓库授权与重试作用域不一致** · 部分确认 | agreed-2/5<br>codex F16、minimax F8 | 策略使用字符串，执行时规范化路径。状态读取按仓库判断，已有请求去重，未证明跨节点身份与载荷均绑定。 | 绑定节点、规范仓库、动作与请求摘要，验证同一请求重放和同号异参。  |
| [C17](../../../../../crates/polyclave-mesh/src/lib.rs#L130) | **令牌有效期与重复使用约束不完整** · 确认 | agreed-4/5<br>agy F4、minimax F7、dsh F7、codex F16 | 有过期与逐层收窄检查，接收侧未统一限定最长期限及一次性语义。 | 定义各动作的重试规则与有效期上限，保证已完成动作不重复生效。  |
| [C18](../../../../../bins/polyclaved/src/hub_api.rs#L1234) | **无效 Mesh 状态阻塞启动** · 确认 | agreed-3/5<br>claude F4、minimax F19、agy F10 | 短密钥未被采用，原路径仍存在，排他创建可失败。显式有效配置为另一分支。 | 停用时避免依赖联邦初始化，启用时报告可恢复错误，不自动覆盖旧身份。  |
| [C19](../../../../../bins/polyclaved/src/main.rs#L301) | **Windows 首次启动锁竞争** · 待真机 | agreed-5/5<br>codex F05、agy F6、claude F2、dsh F1、minimax F1 | 首次私有创建与再次打开分离，独占写句柄存在竞争窗口。尚不能据此确定历史错误唯一根因。 | Windows 新状态目录并发启动多个 Lead，核对共享单个 PID、退出与重启，无共享冲突。  |
| [C20](../../../../../bins/polyclaved/src/main.rs#L219) | **认证材料发布与客户端就绪判定不同步** · 部分确认 | agreed-3/5<br>codex F06、dsh F1 + F8、minimax F27 | 直接替换文件与分次检查可能看到不同状态。首次连接失败有按需启动分支，不能概括为从不重试。 | 原子发布并联合核对启动标识、端口与就绪状态。区分轮换、停止和真实撤销。  |
| [C21](../../../../../bins/polyclaved/src/main.rs#L183) | **关闭期间仍有等待与准入窗口** · 确认 | agreed-2/5<br>codex F07、agy F7 | 先等待 Hub 关闭，长轮询只识别通道关闭，Shutdown 事件未使其立即返回。 | 先封闭准入、唤醒等待再排空，验证关机期间拒绝新增且长轮询及时结束。  |
| [C22](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L853) | **多 Run 等待可能遗漏后续批次** · 确认 | agreed-2/5<br>codex F21、dsh F6 | 服务端任一结束即返回，Lead 再循环，首批最多 64 个可耗尽总期限。 | 轮转批次并注明任一与全部语义，验证第 65 个已结束或缺失时可见。  |
| [C23](../../../../../bins/polyclaved/src/setup.rs#L71) | **客户端配置覆盖与格式冲突** · 确认 | agreed-3/5<br>codex F08、minimax F5、agy F10 | Claude 同名配置被替换，Codex 仅识别部分 TOML 结构。逐文件 rename 不能保证链接和其他表示形式保留。 | 写前解析并核对目标身份、展示脱敏差异，测试已有条目、点键和链接，冲突时原样保留。  |
| [C24](../../../../../bins/polyclaved/src/setup.rs#L266) | **重复安装累积有效凭证** · 确认 | agreed-5/5<br>codex F09、agy F10、claude F6、dsh F5、minimax F4 + F39 | 两个入口均可新发设备凭证。多客户端写入非原子，卸载服务不等于撤销客户端。 | 按安装归属记录凭证，失败补偿，验证部分更新不会撤销其他客户端仍用的凭证。  |
| [C25](../../../../../bins/polyclaved/src/service.rs#L58) | **服务安装不能可靠刷新** · 确认 | agreed-4/5<br>agy F10、claude F7、dsh F4、minimax F28 | 保存当前可执行路径，私有文件排他创建，版本变动后再次安装不能直接修复。 | 稳定路径、原子更新与加载失败回滚，测试重复安装、升级和卸载。  |
| [C26](../../../../../crates/polyclave-store/src/project_delete.rs#L21) | **停滞门禁长期阻止项目删除** · 确认 | agreed-1/5 · single-source<br>codex F10 | 删除与自动关票对范围违规等状态的终态判断不一致，未见通用放弃流程。 | 统一终态，显式放弃需核实无在途合并，禁止略过活跃门禁。  |
| [C27](../../../../../crates/polyclave-store/src/project_delete.rs#L21) | **删除检查遗漏 manager 回合** · 确认 | agreed-1/5 · single-source<br>codex F11 | 检查只覆盖 hub 角色的活动回合，manager 同样可以领取输入。 | 原子停止新领取并等所有角色退出，活动 manager 时拒删且文件不变。  |
| [C28](../../../../../bins/polyclaved/src/hub_api/http.rs#L346) | **清理失败缺持久重试清单** · 确认 | agreed-3/5<br>codex F12、minimax F20、agy F11 | 先提交删除再清磁盘，进程中断可能丢失清单。 | 事务内保存受限待办，逐项确认并可重启恢复，不扩大删除范围。  |
| [C29](../../../../../bins/polyclaved/src/hub_api/project_cleanup.rs#L7) | **隔离目录和只读文件清理** · 待真机 | agreed-2/5<br>agy F11、claude F5 | Claude 路径只替换部分字符。真实目录命名与 Windows 只读对象清理结果未复现。 | 在临时双项目夹具核对含空格的实际目录、只读对象和链接，保留相邻项目及原仓库。  |
| [C30](../../../../../crates/polyclave-store/src/stage2.rs#L1449) | **Windows 项目路径键不统一** · 待真机 | agreed-2/5<br>codex F25、minimax F26 | 设置查询考虑多种表示，其他路径按单值比对，遗留行影响需迁移样本。 | Windows 用等价路径注册、改设置、读取并清理临时项目，核对只命中同一身份。  |
| [C31](../../../../../bins/polyclaved/src/routes.rs#L387) | **既有 Run 重新激活未统一检查上限** · 确认 | agreed-1/5 · single-source<br>codex F13 | 新建有容量检查，重试、聊天或修订的非活动转活动路径缺少同等限制。 | 把容量约束放到状态迁移事务，满额时不创建额外 Attempt，保留原有重放。  |
| [C32](../../../../../bins/polyclaved/src/routes.rs#L362) | **准入成功后调度失败缺补偿** · 部分确认 | agreed-2/5<br>codex F14、agy F9 | 先持久化后调度，入口直接传播失败。作业返工也未统一预检。是否长期卡住取决于失败阶段。 | 注入调度失败，核对可恢复状态、资源预检和同号重试只启动一次。  |
| [C33](../../../../../bins/polyclaved/src/hub_api.rs#L2035) | **本地快进与门禁记录分两步** · 确认 | agreed-1/5 · single-source<br>minimax F44 | Git 成功后再记录合并，中断会留下不一致窗口。未证实永久不可恢复。 | 写入合并意图，恢复时核对已审核 SHA 和现有引用；只补账，不盲目再合并。  |
| [C34](../../../../../bins/polyclaved/src/hub_api.rs#L2138) | **门禁自动、手动与恢复互斥不一致** · 部分确认 | agreed-2/5<br>agy F9、minimax F67 + F55 | 自动按 Run 锁，手动按作业分支锁，启动恢复先查任务。替换句柄不终止旧任务，未证实一定重复合并。 | 按项目和门禁身份统一准入，三路并发验证只有一个执行者。  |
| [C35](../../../../../bins/polyclaved/src/hub_api.rs#L314) | **一次性进程等待与取消不完整** · 确认 | agreed-3/5<br>codex F18、agy F8、minimax F45 + F46 | 非 AGY 路径先写后读，等待时取走子进程句柄，取消不能确保回收整棵进程树。 | 受监督并发读写，覆盖包装器、繁忙子进程、静默及 stdout 先关，取消后均回收。  |
| [C36](../../../../../bins/polyclaved/src/hub_api.rs#L3491) | **会话驱动异常退出后缺少恢复** · 部分确认 | agreed-1/5 · single-source<br>minimax F48 | 正常退出清表，panic 可跳过。claim 失败有并发 kick 保护，不能断言所有失败均失驱。 | 作用域清理加受限重试，验证并发唤醒、终结写失败及异常退出后无双驱动。  |
| [C37](../../../../../scripts/privacy-scan.sh#L10) | **隐私扫描不能识别无效基线** · 确认 | agreed-1/5 · single-source<br>codex F19 | 多个 Git 命令位于管道或命令替换内，失败可能当作无匹配。 | 先校验基线和取数结果，缺失基线、读取失败必须非零退出。  |
| [C38](../../../../../scripts/package-cli.sh#L30) | **打包验收与真实产物不一致** · 待真机 | agreed-2/5<br>codex F20、minimax F29 | Windows 测试直接复制程序，公式仍为占位，未验证发布包实际布局。 | Windows 从正式归档解压并用干净 HOME 完成 setup 和离线启动，macOS 对照公式核实目录。  |

## P2

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C39](../../../../../bins/polyclaved/src/routes.rs#L387) | **取消操作有独立语义** · 确认 | agreed-1/5 · single-source<br>minimax F21 | 代码明确要求用户停止不受 Lead 校验限制，不能据此认定缺陷。 | 文档区分人工与代理能力，保留紧急停止并检查审计记录。  |
| [C40](../../../../../bins/polyclaved/src/routes.rs#L66) | **健康接口暴露实例信息** · 部分确认 | agreed-3/5<br>agy F4、dsh F7、minimax F9 | 健康路由独立于 API 认证，返回实例标识。未证明可从公网访问或授权执行动作。 | 最小化健康响应，另行认证身份与就绪度。  |
| [C41](../../../../../bins/polyclaved/src/hub_api.rs#L1533) | **心跳不能证明对端身份** · 确认 | agreed-2/5<br>codex F17、minimax F10 | 成功响应即更新状态，未见与初始节点快照做版本核对。 | 校验身份与记录版本，撤销后迟到的响应不得恢复在线。  |
| [C42](../../../../../bins/polyclaved/src/hub_api/http.rs#L1714) | **节点动作配置缺少类型约束** · 确认 | agreed-1/5 · single-source<br>dsh F17 | 配置接受字符串列表，执行仍有动作分派。 | 保存时核对已知集合，未知动作继续拒绝。  |
| [C43](../../../../../crates/polyclave-mesh/src/lib.rs#L91) | **自定义认证链维护负担** · 部分确认 | agreed-1/5 · single-source<br>minimax F36 | 实现使用自定义摘要组合，仅凭实现形式不能推断可伪造。 | 若恢复联邦，采用经评审的标准协议，保留衰减与撤销测试。  |
| [C44](../../../../../bins/polyclaved/src/hub_api/http.rs#L1996) | **社区提交目的地依赖默认值** · 部分确认 | agreed-1/5 · single-source<br>minimax F13 + F14 | 服务地址可由环境指定，缺省仓库固定。实际外发需要功能启用及凭据。 | 配置可信目标并在提交前确认，缺省拒绝外发。用替身核对目标与凭据范围。  |
| [C45](../../../../../crates/polyclave-store/src/schema.sql#L129) | **回合凭证以原值持久化** · 确认 | agreed-1/5 · single-source<br>minimax F15 | 存储有原值字段，认证仍检查回合状态，未验证时序风险。 | 只保存可校验摘要，保留失效、重启及历史迁移验证。  |
| [C46](../../../../../bins/polyclaved/src/hub_api.rs#L376) | **审查上下文边界不一致** · 确认 | agreed-3/5<br>claude F11、minimax F17、agy F5 | 一次性 CLI 展平角色，升级请求有不可信提示但多段输入仍靠文本分隔。 | 统一结构化分段与长度预算，测试伪角色文本作为数据处理。  |
| [C47](../../../../../bins/polyclaved/src/hub_api.rs#L4105) | **演进建议提升为系统提示** · 确认 | agreed-4/5<br>agy F5、claude F12、dsh F13、minimax F16 | 仅已应用建议进入系统角色，不能推断任意原始输入自动生效。 | 保留显式采纳，记录出处并将资料从高权限指令中分离。  |
| [C48](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L29) | **Lead 工具说明与参数约束不齐** · 部分确认 | agreed-1/5 · single-source<br>minimax F18 + F75 | 部分参数检查只约束格式，工具描述缺少统一的不可信数据提示。 | 复用结构校验，补齐未知字段、模型和标识边界测试。  |
| [C49](../../../../../bins/polyclaved/src/hub_api.rs#L3245) | **通知会话来源** · 确认 | agreed-1/5 · single-source<br>minimax F74 | 通知会话优先采用请求值，未证明其他会话能读取 Run 内容。 | 绑定 Run 所属会话，验证异项目不能接收通知。  |
| [C50](../../../../../bins/polyclaved/src/hub_api.rs#L3996) | **工作清单缺少读取上限** · 部分确认 | agreed-2/5<br>minimax F68、agy F8 | 计划文件全文进入审查提示，可能放大输入和进程压力。 | 读入时限定大小，标注内容来源，超出时提供分段与完整性提示。  |
| [C51](../../../../../bins/polyclaved/src/hub_api.rs#L855) | **授权说明读取错误变成审查材料** · 确认 | agreed-1/5 · single-source<br>minimax F70 | 读取失败时可继续审查并附带宿主错误。 | 缺少必需依据时停止并可恢复，诊断仅保留安全原因。  |
| [C52](../../../../../bins/polyclaved/src/hub_api.rs#L728) | **评审厂商依赖推断** · 确认 | agreed-1/5 · single-source<br>minimax F83 | API 厂商存在字符串推断兜底。 | 使用显式席位标识，未知厂商拒绝自动补位。  |
| [C53](../../../../../bins/polyclaved/src/hub_api.rs#L453) | **审查错误缺少阶段信息** · 确认 | agreed-2/5<br>minimax F62、agy F8 | 多个故障归为 NotStarted，标准错误丢弃。 | 记录脱敏分类，区分启动、执行、解析和取消。  |
| [C54](../../../../../bins/polyclaved/src/hub_api.rs#L3789) | **API 工具轮次耗尽信息不足** · 确认 | agreed-2/5<br>minimax F50、dsh F14 | 八轮后返回 Limit，上限本身是资源保护。复用 S3-C33，未确认需要与 CLI 等值。 | 保留上限，区分耗尽与输入限制，验证恢复建议。  |
| [C55](../../../../../bins/polyclaved/src/hub_api.rs#L3838) | **工具失败统一为拒绝** · 确认 | agreed-2/5<br>claude F17、minimax F71 | API 模型不能区分策略与暂时错误。复用 S3-C32。 | 提供安全错误类别，工具结果保留数据角色。  |
| [C56](../../../../../bins/polyclaved/src/hub_api/http.rs#L1185) | **HTTP 错误映射不一致** · 确认 | agreed-2/5<br>minimax F12、claude F9 | 错误映射按入口分叉，部分失败归为通用内部错误。 | 统一安全错误类别，内部日志使用关联号。  |
| [C57](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L746) | **等待附加信息可能静默缺失或阻塞** · 确认 | agreed-2/5<br>codex F21、minimax F76 | 门禁读取失败退化为空，系统通知同步执行。 | 分别呈现不可用与无提醒，通知可取消且不延长总期限。  |
| [C58](../../../../../bins/polyclaved/src/hub_api.rs#L3441) | **正常关机会取消活动 Run** · 确认 | agreed-2/5<br>claude F10、minimax F34 | Pending 与 Running 均发出取消，现有测试明确覆盖该行为。 | 展示影响并区分重启与永久停止，保留已有取消保证，变更语义先确认。  |
| [C59](../../../../../bins/polyclaved/src/daemon.rs#L53) | **日志增长与健康诊断** · 确认 | agreed-4/5<br>codex F26、dsh F8、minimax F23、claude F9 | 按需启动追加日志，健康与状态信息难区分恢复阶段。 | 限制轮转大小，报告安全的启动、就绪、排空状态。  |
| [C60](../../../../../bins/polyclaved/src/daemon.rs#L230) | **已停服务的退出码不直观** · 确认 | agreed-1/5 · single-source<br>minimax F37 | 停止操作对已停状态也返回 1，文本仅表述已停止。 | 分开约定 status 与 stop 语义，验证命令行与 JSON 一致。  |
| [C61](../../../../../bins/polyclaved/src/routes.rs#L95) | **静态页查找依赖工作目录** · 部分确认 | agreed-2/5<br>claude F13、dsh F12 | 显式指定目录优先，随后检查相对 dist，实际是否生效取决于启动目录。 | 发行模式限定到可信安装目录，开发路径显式启用。  |
| [C62](../../../../../crates/polyclave-store/src/stage3.rs#L306) | **高频写入与阻塞操作** · 确认 | agreed-3/5<br>agy F14、claude F16、minimax F11 + F51 | 设备认证涉及写操作，轮询、Mesh 和恢复在异步路径同步读库或运行 Git。未量化负载。 | 合并非关键时间戳、隔离阻塞工作，测空闲写入和并发延迟，撤销仍立即生效。  |
| [C63](../../../../../bins/polyclaved/src/hub_api.rs#L1331) | **后台任务归属不一致** · 确认 | agreed-1/5 · single-source<br>minimax F60 + F61 | 完成回调派生任务，替换观察器和通知器时持锁等待。 | 登记任务并在锁外收尾，关机验收无遗留任务。  |
| [C64](../../../../../bins/polyclaved/src/hub_api.rs#L2397) | **门禁错误被当作缺省结果** · 确认 | agreed-2/5<br>minimax F52 + F56 + F57、claude F9 | 部分恢复错误直接跳过，查询失败可变成空门禁或默认评审席位。 | 单列未配置、缺记录、存储故障。查询失败时不放宽评审。  |
| [C65](../../../../../bins/polyclaved/src/hub_api.rs#L2256) | **恢复时基线与 head 校验不对称** · 部分确认 | agreed-1/5 · single-source<br>minimax F53 | 手动路径重算区间并明确比较 head，启动恢复另有已存基线检查。未证明可跳过审查。 | 固定两个端点，基线漂移时记录差异并重新核验。  |
| [C66](../../../../../bins/polyclaved/src/hub_api.rs#L1861) | **本地批准的暂停语义** · 部分确认 | agreed-1/5 · single-source<br>minimax F54 | 本地路径缺同等暂停检查。是否允许显式人工例外需定策。 | 统一暂停规则与冲突提示，保留 SHA 比对和人工批准。  |
| [C67](../../../../../bins/polyclaved/src/hub_api.rs#L1455) | **观察器凭据刷新不明确** · 部分确认 | agreed-1/5 · single-source<br>minimax F59 | 启动时读取并构建客户端，未确认运行中所有凭据更新入口均能刷新。 | 模拟轮换并确认旧客户端停用，保留恢复对账。  |
| [C68](../../../../../bins/polyclaved/src/hub_api.rs#L1217) | **配对来源只做字符串检查** · 确认 | agreed-1/5 · single-source<br>minimax F64 | 协议和部分字符受限，主机与端口语义未完整解析。 | 使用结构化 URL 校验，覆盖缺少主机和无效端口。  |
| [C69](../../../../../bins/polyclaved/src/hub_api.rs#L4130) | **线程迁移按厂商汇集** · 部分确认 | agreed-1/5 · single-source<br>minimax F65 | 查询粒度为厂商，无法仅据此判断会发生跨账户复用。 | 绑定账户、配置与会话，测试同厂商多账户隔离。  |
| [C70](../../../../../bins/polyclaved/src/hub_api.rs#L3917) | **已有私有目录只检查类型** · 部分确认 | agreed-1/5 · single-source<br>minimax F72 | 局部函数接受已存在目录，父目录和平台保护仍需纳入评估。 | 验证所有权与权限，不合规时拒绝继续并提示修复。  |
| [C71](../../../../../bins/polyclaved/src/hub_api/http.rs#L1013) | **模型发现无共享缓存** · 确认 | agreed-2/5<br>codex F29、claude F25 | 配置读取可触发外部探测，失败静默使用后备值。 | 按安装版本缓存，显示来源和过期时间，保留手动刷新。  |
| [C72](../../../../../bins/polyclaved/src/hub_api/http.rs#L1907) | **技能状态与磁盘更新非原子** · 确认 | agreed-1/5 · single-source<br>codex F30 | 端点确认了 S3-C12 的先后顺序。 | 沿用待同步清单和重启收敛验证。  |
| [C73](../../../../../scripts/privacy-scan.sh#L10) | **隐私扫描覆盖不足** · 确认 | agreed-4/5<br>agy F13、claude F14、dsh F10、minimax F30 | 主要匹配新增文本，文件名按空白切分，提交说明、合并和二进制缺少独立检查。 | 文件列表使用安全分隔，提交元数据与非文本单列验证，用合成样本验收。  |
| [C74](../../../../../.github/workflows/privacy-scan.yml#L1) | **CI 触发与资源预算** · 确认 | agreed-4/5<br>agy F13、claude F15、dsh F16、minimax F31 | 隐私任务未显式监听 PR，工作区与浏览器共享运行预算。未证明必然超时。 | 核对推送与 PR 对应的比较基线，按分支管理并发并记录各阶段耗时。  |
| [C75](../../../../../docs/superpowers/audits/batch8-9/fact-pack.md#L37) | **事实包低估生产代码与接口** · 确认 | agreed-2/5<br>dsh F9、minimax F33 | 首个测试属性后仍有大量生产逻辑，路由与工具提取未完整覆盖多行声明。 | 按语法和注册表重新统计，分开列路由、方法与实际工具。  |
| [C76](../../../../../bins/polyclaved/src/hub_api.rs#L1192) | **Hub 职责集中** · 确认 | agreed-3/5<br>agy F15、codex F27、minimax F35 | 生命周期、权限、传输与门禁编排集中在少量模块。 | 按会话监督、门禁协调、能力校验与传输拆分，保持外部协议一致。  |
| [C77](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L246) | **门禁分支说明与输入不同** · 确认 | agreed-1/5 · single-source<br>minimax F73 | 声明称分支由宿主派生，工具也允许传入分支。基线仍取自 Run。 | 统一说明和可覆盖集合，拒绝更改已核验基线。  |
| [C78](../../../../../bins/polyclaved/src/hub_api.rs#L3219) | **发布文案缺统一检查** · 部分确认 | agreed-1/5 · single-source<br>minimax F69 | 准备阶段接收调用方文本，不能据此推断所有外发路径都没有限制。 | 外发前校验正文长度、来源与敏感内容，测试异常时不发布。  |
| [C79](../../../../../bins/polyclaved/src/hub_api.rs#L361) | **审查程序路径依赖宿主配置** · 部分确认 | agreed-1/5 · single-source<br>minimax F78 | 运行前解析厂商程序，具体选择受环境影响。 | 核对安装来源并固定受信路径，更新后显式重新解析。  |
| [C80](../../../../../bins/polyclaved/src/hub_api.rs#L886) | **分块重试缺少针对性反馈** · 确认 | agreed-1/5 · single-source<br>minimax F63 | 重试使用原提示，缺少可见进度。 | 记录失败类别、轮次和停止原因，只重试可恢复错误。  |
| [C81](../../../../../bins/polyclaved/src/hub_api/http.rs#L1840) | **测试通知丢失部分投递结果** · 确认 | agreed-1/5 · single-source<br>dsh F14 | 首个错误立即返回，先前成功数未呈现。 | 按通道收集结果，验证成功与失败并存时能逐项定位。  |
| [C82](../../../../../bins/polyclaved/src/hub_api.rs#L1872) | **过期审核提交提示不足** · 确认 | agreed-1/5 · single-source<br>minimax F66 | 过期 SHA 已拒绝，通用冲突缺少刷新建议。 | 保留严格比对，为授权调用者提示重新加载，旧审批无效。  |

## Cut 可达性与保留边界

| 编号及首个锚点 | 机制与状态 | 报告来源 | 证据与限定 | 建议及验收 |
|---|---|---|---|---|
| [C83](../../../../../bins/polyclaved/src/main.rs#L160) | **默认冻结 Mesh 运行入口** · 确认 | agreed-5/5<br>codex F22、agy F16、claude F18、dsh F11、minimax F38 | 启动、心跳、路由、工具与存储仍相连，测试存在。不能断言无使用者。 | 先关闭默认激活，共同门控入站与出站，保留迁移、历史、授权、容量及撤销测试。 约 900–1220 行涉及面，冻结不等于删除 |
| [C84](../../../../../bins/polyclaved/src/hub_api.rs#L1205) | **简化 Mesh 策略持有方式** · 确认 | agreed-1/5 · single-source<br>claude F24 | 可变替换仅见测试 setter。 | 初始化注入，保留测试可替换能力，不能移除策略。 约 5 行 |
| [C85](../../../../../crates/polyclave-mesh/src/lib.rs#L19) | **共享私有端点验证** · 部分确认 | agreed-1/5 · single-source<br>agy F17 | 实现相似但调用上下文不同，通知还有最终地址问题。 | 先建立等价拒绝用例，再提取公共部分，接 S3-C05。 约 20 行 |
| [C86](../../../../../bins/polyclaved/src/lead_http.rs#L230) | **替换手写 HTTP 解析** · 部分确认 | agreed-3/5<br>agy F17、claude F22、dsh F12 | 生产仍使用，涉及取消、限长、分块和超时。 | 先证明替代客户端保留回环限制、取消、无代理与限长，逐项等价后迁移。 约 415–465 行涉及面 |
| [C87](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L734) | **旧版等待回退** · 部分确认 | agreed-3/5<br>codex F24、claude F19、agy F17 | 同版本通常走长轮询，但版本混用及 404 回退都有测试意义。 | 明确最低服务版本后再退役，保留取消和缺失 ID 覆盖。 约 107 行 |
| [C88](../../../../../scripts/lead/wait.sh#L1) | **退役旧等待脚本** · 确认 | agreed-5/5<br>codex F23、claude F20、agy F18、dsh F15、minimax F24 + F25 | 硬编码目录与端口，令牌经参数传递，超时仍成功退出。 | 迁移手工使用者到 wait_runs，验证超时可识别且参数无凭据。 9 行 |
| [C89](../../../../../scripts/lead/gate.sh#L1) | **整理手工门禁脚本** · 部分确认 | agreed-4/5<br>codex F23、agy F18、dsh F15、minimax F24 + F32 | 串联命令可能掩盖失败，临时产物需手工管理，禁用密钥链。 | 先核实人工流程替代，必须保留完整主机检查和失败退出码。 23 行 |
| [C90](../../../../../bins/polyclaved/src/lead_mcp.rs#L138) | **统一地址参数** · 部分确认 | agreed-1/5 · single-source<br>claude F21 | 两种配置最后都解析为回环端口，旧调用者仍可能依赖 URL。 | 先统计兼容需求并提供弃用提示，保留回环限制。 约 30 行 |
| [C91](../../../../../bins/polyclaved/src/lead_mcp_tools.rs#L19) | **收拢重复策略校验** · 确认 | agreed-2/5<br>codex F24、claude F23 | 工具与守护进程重复枚举和字段检查。 | 共享类型与测试，守护进程仍负责最终拒绝。 约 15–30 行 |
| [C92](../../../../../bins/polyclaved/src/lead_mcp.rs#L62) | **合并安装发证流程** · 确认 | agreed-2/5<br>agy F18、minimax F39 | 输出配置与直接安装是两种可达模式。 | 共用发证与补偿，保留已有输出契约。 约 15 行 |
| [C93](../../../../../bins/polyclaved/src/hub_api/http.rs#L673) | **通用阻塞包装与错误转换** · 部分确认 | agreed-1/5 · single-source<br>minimax F40 | 包装和映射相似，错误类型与公开信息有差异。 | 共享调度层，按入口保留安全错误映射。 约 30 行 |
| [C94](../../../../../bins/polyclaved/src/hub_api/http.rs#L538) | **复用仓库名校验** · 确认 | agreed-1/5 · single-source<br>minimax F40 | 同类 slug 规则跨模块维护。 | 同一组合法与非法输入通过后再共享。 约 12 行 |
| [C95](../../../../../bins/polyclaved/src/hub_api.rs#L129) | **测试字段带来生产运行负担** · 驳回 | agreed-1/5 · single-source<br>minimax F41 | 所举 claim_fault、api_provider、测试 setter 和读取钩子已有条件编译，驳回其计入生产布局的说法。 | 仅整理源码位置，另查生产签名中的测试参数，保留测试注入。 当前 0 行 |
| [C96](../../../../../bins/polyclaved/src/main.rs#L203) | **限制开发输出开关** · 部分确认 | agreed-1/5 · single-source<br>minimax F42 | 按需启动显式移除开关，手动启用仍能输出凭据。 | 服务场景禁止敏感输出，回归只显示路径。 约 5 行 |
| [C97](../../../../../bins/polyclaved/src/hub_api/http.rs#L239) | **专属设置与平台提示** · 部分确认 | agreed-1/5 · single-source<br>minimax F42 | 设置端点可读写，非 macOS 提示仍有用途。 | 核对界面与支持矩阵，仅合并重复提示。 当前 0 行 |
| [C98](../../../../../bins/polyclaved/src/hub_api.rs#L1104) | **精简本地 SCM 占位实现** · 确认 | agreed-2/5<br>dsh F12、minimax F79 | 本地模式仍需要依赖对象，各方法统一拒绝远端操作。 | 改成显式本地能力前保留拒绝行为，验证不产生网络调用。 约 58 行 |
| [C99](../../../../../bins/polyclaved/src/hub_api.rs#L173) | **审查桥接与 UI 路径兜底** · 部分确认 | agreed-1/5 · single-source<br>dsh F12 | AGY 事件转换与开发目录回退均有可达路径。 | 分开验证与通用适配器等价性及发行路径，暂不整删。 约 84 行涉及面 |
| [C100](../../../../../bins/polyclaved/src/hub_api.rs#L2375) | **合并恢复错误分支** · 确认 | agreed-1/5 · single-source<br>minimax F80 | 两个分支都升级并通知，但消息所有权不同，并非字节完全相同。 | 复用处理函数，分别测试两种错误都保留详情。 约 10 行 |
| [C101](../../../../../bins/polyclaved/src/hub_api.rs#L2287) | **作业分支仓库路径可选性** · 部分确认 | agreed-1/5 · single-source<br>minimax F81 | 作业分支生产构造会填路径，单 Run 允许空。条件内包含关键归属校验。 | 将路径改为该类型必填，仅消除可选分支，保留校验。 约 2 行 |
| [C102](../../../../../bins/polyclaved/src/hub_api.rs#L1830) | **合并门禁重复守卫** · 部分确认 | agreed-1/5 · single-source<br>minimax F82 | 该批准点已提前分出本地路径，其他调用仍需要本地依赖。 | 仅收窄局部参数，保留底层对不支持发布的拒绝。 约 5 行 |
| [C103](../../../../../bins/polyclaved/src/hub_api.rs#L769) | **厂商名称返回类型冗余** · 确认 | agreed-1/5 · single-source<br>minimax F82 | 四个分支全返回 Some，当前末尾错误不可达。 | 使用穷尽匹配，保留执行文件找不到时的失败。 约 4 行 |
| [C104](../../../../../bins/polyclaved/src/hub_api/http.rs#L1214) | **暂停功能的守护进程接线** · 部分确认 | agreed-1/5 · single-source<br>agy F18 | Council 和演进仍有端点及调度，涉及历史访问。 | 与 S3-C48、S3-C49 一起评估，保留只读和共享脱敏能力。 约 320 行涉及面，不跨片相加 |

## 核验范围与引用校准

- M4 索引中 116 个数字位置，104 个直接命中（89.7%），12 个错行或范围不完整。每段范围计一次，F24、F38 只有文件名，不计分。校正涉及 F4、F27、F32、F37、F50、F62、F80、F82。完整对照见 JSON 的 `anchor_accuracy.minimax_rows`。例如 F32 引用到第 24 行，脚本只有 23 行。F37 的已停止分支在 230–239 行。引用位置和结论分别评估。
- 代码、脚本和工作流与基线一致。普通沙箱中回环和 Seatbelt 相关测试受限。同一临时导出的离线工作区复跑 804 项通过，包括混合输入排序、并发启动、关机取消、404 回退、claim 错误下的并发唤醒。它们不覆盖全部异常时序。
- 未通读切片外源码和测试。各报告的未读范围见 Not Checked。Windows、真实厂商、手机配对、双机 Mesh、线上 GitHub、真实安装升级及 UI 均未实测。下列命令为已有基线，真机还需完成右列场景。

| 编号 | 归属 | 基线命令 | 真机验收 |
|---|---|---|---|
| S4-C19 | 5b · Windows | `cargo test --offline --locked -p polyclaved concurrent_mcp_leads_share_one_daemon` | Windows 新状态目录并发启动多个 Lead，核对共享单个 PID、退出与重启，无共享冲突。 |
| S4-C29 | Daemon · 清理 | `cargo test --offline --locked -p polyclaved deletes_one_project_without_touching_the_other_or_repository` | 在临时双项目夹具核对含空格的实际目录、只读对象和链接，保留相邻项目及原仓库。 |
| S4-C30 | 5a · 存储 | `cargo test --offline --locked -p polyclave-store deletes_a_registered_project_and_keeps_the_other` | Windows 用等价路径注册、改设置、读取并清理临时项目，核对只命中同一身份。 |
| S4-C38 | CLI · 发行 | `cargo test --offline --locked -p polyclaved packaged_setup_clean_home_dispatches_over_stdio` | Windows 从正式归档解压并用干净 HOME 完成 setup 和离线启动，macOS 对照公式核实目录。 |
