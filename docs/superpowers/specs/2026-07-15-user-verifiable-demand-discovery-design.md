# 用户可验证需求发现闭环设计

日期：2026-07-15

## 1. 目标

本切片把当前只读的需求发现看板接成一条用户可以仅通过本地 Web Workbench 完成并验证的产品路径：

```text
模糊需求
-> Codex 生成当前领域的聚焦问题
-> 用户回答
-> 后端验证结构化提案
-> 更新领域状态、交互记录与事实源草稿
-> 用户查看本轮理解、文件变化和剩余不确定项
-> 重复直到固定领域与 readiness gates 满足要求
-> 用户确认范围
-> 用户确认设计
-> 用户确认并冻结事实源
-> 生成 Story、Task 与 Delivery Plan
-> 用户确认交付计划
-> 生成可供单独确认的 Task Loop Contract
```

完成本切片后，用户应能从一个模糊需求走到 Task Loop Contract 审查页面。没有用户确认的 Task Loop Contract 仍不得执行任务。

## 2. 已确认产品原则

1. `system.demand-discovery@1` 的目标、固定领域、必需文件、门禁、停止条件和禁止操作由产品写死，项目或 Codex 不得弱化。
2. Codex 可以根据项目上下文和已有回答调整具体问题，但不得跳过固定领域。
3. Codex 负责生成下一问、回答理解和事实源草稿提案；后端固定状态机拥有最终状态与写入控制权。
4. 每次用户回答后，系统自动更新草稿，不要求用户逐文件批准。
5. 项目先完成固定 Discovery policy 及中文展示确认；进入需求发现后，只有范围确认、设计确认、事实源冻结、交付计划和 Task Loop Contract 五个门禁需要显式用户确认。Task Loop Contract 确认发生在 Discovery 完成之后，不能和交付计划确认合并。
6. 用户看到的所有文案使用中文；内部提示词和机器合同可以使用英文以提高模型效果。
7. Codex 不可用时不得伪装成 AI 已完成。系统只能明确阻塞、重试、人工补全或暂停。
8. 人工补全与 Codex 提案经过完全相同的领域、文件、状态和确认门禁校验。

## 3. 本切片范围

### 3.1 包含

- 可操作的需求发现 API 与 Web UI；
- 单轮结构化 `DiscoveryAdapter` 抽象；
- Codex CLI 需求发现 Adapter；
- fake Adapter，用于确定性测试；
- 固定 11 个领域的逐轮澄清；
- 回答、理解、假设、决定和未确定项的持久化；
- 固定事实源文件的受限章节更新；
- 需求发现轮次的 write intent 与启动恢复；
- 范围、设计和冻结确认；
- Story、Task、Delivery Plan 的生成与交付计划确认；
- Task Loop Contract 草稿生成与审查入口；
- Codex 失败后的重试、人工补全、暂停和恢复；
- 用户可见的本轮变化和持久化状态；
- 从模糊需求到 Task Loop Contract 的 fake-backed 浏览器级验收；
- 首次向 Codex 发送上下文前，对固定 policy 中文展示中的数据传输边界进行项目级确认；policy 或展示哈希变化后必须重新确认。

### 3.2 不包含

- 执行期 blocked/escalated run 的用户解决与恢复；
- UI 变更任务的真实浏览器验证执行器；
- Claude Code Adapter；
- Tauri 原生窗口、菜单栏退出或自动更新；
- CI/CD、云端 runner、K8s/VM 发布；
- 多用户协作、移动端和行级 diff 评论；
- 通用 Markdown 编辑器与事实源可视化 diff。

以上未包含项必须作为后续独立切片实现、测试和提交，不能夹带进本切片。

## 4. 用户体验

### 4.1 工作区结构

继续使用已经确认的 Codex 风格三栏工程看板，不创建新的应用外壳。

- 左侧项目栏：项目、需求和当前需求状态。
- 中间工作区：需求生命周期、固定领域导航、单问题对话和本轮结果。
- 右侧检查器：事实源草稿、修改章节、完整性、确认门禁和持久化状态。

需求发现工作区采用“对话 + 固定领域导航”布局：

- 领域导航显示全部 11 个固定领域；
- 中间一次只处理一个聚焦问题；
- 右侧实时展示本轮将更新或已更新的事实源文件和章节；
- 页面始终显示当前权限为仅规划；
- 百分比或完成数量只能用于导航，不得替代 readiness gate。

### 4.2 领域状态

用户界面需要区分：

- `unresolved`：未开始；
- `clarifying`：正在澄清；
- `ready_for_confirmation`：信息足够但尚未通过固定确认；
- `confirmed`：已确认；
- `not_applicable_with_reason`：明确不适用且已有原因；
- `blocked_for_user_decision`：必须由用户作出决定；
- `invalidated`：相关内容变化导致原确认失效。

`ready_for_confirmation` 和 `invalidated` 是由后端根据领域、草稿和确认哈希计算的展示状态，不扩充机器合同允许的持久化终态。持久化领域状态仍只有 `unresolved`、`confirmed`、`not_applicable_with_reason` 和 `blocked_for_user_decision`。API 必须提供计算后的展示状态，避免前端仅靠 `reason` 猜测。

### 4.3 单轮用户流程

一轮需求发现按以下顺序执行：

1. Session 创建后，页面通过显式 `start` 命令生成第一条问题；`start` 不接受虚构用户回答，也不修改事实源草稿。
2. 页面展示当前领域、聚焦问题和为什么该问题影响实现或验收。
3. 用户选择提交回答、要求重新提问、标记不适用或手动补全。
4. 页面进入明确的生成状态，输入框和重复提交被锁定；用户可以取消尚未完成的生成。
5. 后端完成 Adapter 调用、验证和原子持久化。
6. 页面展示本轮结果：
   - Codex 如何理解用户回答；
   - 更新了哪些领域；
   - 更新了哪些文件和章节；
   - 新增或解决了哪些假设与决定；
   - 仍缺少哪些信息；
   - 下一问及其原因；
   - 本轮 SQLite 与 Markdown 是否已持久化。
7. 用户继续下一轮，或在允许的状态进入固定确认门禁。

### 4.4 用户命令

需求发现 UI 最少提供：

- 提交回答；
- 要求重新提问，并填写重新提问原因；
- 标记当前领域不适用，并填写必需原因；
- 手动补全当前领域；
- 查看事实源草稿；
- 重试失败轮次；
- 暂停需求发现；
- 恢复需求发现；
- 在五个固定门禁进行显式确认。

第一版不提供自由切换到任意领域并绕过当前问题的能力。用户可以查看其他领域，但只有后端选择的当前领域可提交会改变状态的回答。

## 5. 后端架构

### 5.1 独立 DiscoveryAdapter

新增独立 `DiscoveryAdapter`，不复用任务执行期的 `AgentAdapter`。

原因：

- Demand Discovery 只有规划与草稿权限；
- 不能执行项目命令或修改产品代码；
- 输出是受限的领域与文档提案，不是文件操作计划；
- 超时、重试和人工恢复语义不同于任务执行循环。

建议接口：

```rust
pub trait DiscoveryAdapter: Send + Sync {
    fn kind(&self) -> &str;

    fn check_available(
        &self,
    ) -> Result<DiscoveryAdapterAvailability, DiscoveryAdapterError>;

    fn propose_turn(
        &self,
        context: &DiscoveryTurnContext,
        input: &DiscoveryTurnInput,
    ) -> Result<DiscoveryTurnProposal, DiscoveryAdapterError>;

    fn review_readiness(
        &self,
        context: &DiscoveryReviewContext,
    ) -> Result<DiscoveryReadinessProposal, DiscoveryAdapterError>;

    fn propose_delivery_plan(
        &self,
        context: &DiscoveryPlanContext,
    ) -> Result<DiscoveryPlanProposal, DiscoveryAdapterError>;
}
```

实现：

- `CodexDiscoveryAdapter`：真实 Codex CLI；
- `FakeDiscoveryAdapter`：测试与受控 smoke；
- `ManualDiscoveryAdapter` 不作为独立 Adapter。人工补全使用同一提案 DTO 和验证器进入 Service，避免形成权限更宽的旁路。

### 5.2 DiscoveryTurnContext

传给 Adapter 的上下文只能包含完成当前需求发现所需的最小信息：

- project id、demand id、session id 和 revision；
- 固定 policy id、version、hash；
- 当前领域和全部领域状态；
- 已确认的用户回答、假设与决定；
- 固定事实源文件的当前草稿内容；
- 项目结构摘要和受限清单；
- 当前确认记录及其绑定哈希；
- 固定允许文件、章节、状态和预算；
- 本轮用户输入与命令类型。

上下文构建必须：

- 排除 `.env`、密钥、凭证目录和 `.ai-dev` 中不属于当前需求发现的历史；
- 限制总字节数；
- 记录包含的相对路径与内容哈希；
- 不包含可执行 shell 指令；
- 不允许 Adapter 自行扫描注册项目。

第一次调用前，后端必须确认项目已经接受当前 policy 和中文展示中明确的数据传输说明。发送给 Codex 的 packet 只包含用户已经授权的非敏感内容和路径摘要；policy acknowledgement 不能被解释为允许发送 `.env`、凭据、私钥或其他被固定合同禁止的数据。

### 5.3 DiscoveryTurnProposal

Codex 必须返回符合严格 JSON Schema 的单个对象。建议结构：

```json
{
  "session_id": "discovery_session_...",
  "expected_revision": 4,
  "current_domain": "scope_boundaries",
  "answer_understanding": "用户允许新增迁移，但禁止重写历史迁移。",
  "demand_update": {
    "normalized_intent": "构建一个在确认边界内自动开发并保留审计证据的本地工作台。",
    "scope_items": ["允许新增数据库迁移"],
    "non_goal_items": ["不重写已经执行的历史迁移"]
  },
  "domain_updates": [
    {
      "domain": "scope_boundaries",
      "status": "confirmed",
      "reason": "迁移权限边界已明确。"
    }
  ],
  "document_updates": [
    {
      "file": "ARCHITECTURE.md",
      "section": "Permissions",
      "content": "..."
    }
  ],
  "assumptions": [],
  "decisions": [],
  "remaining_unknowns": ["是否允许删除未发布迁移"],
  "next_question": {
    "domain": "scope_boundaries",
    "question": "是否允许删除尚未应用的迁移文件？",
    "why_it_matters": "这决定自动修复可以采用的数据库恢复方式。"
  },
  "progress_assessment": {
    "made_progress": true,
    "reason": "迁移权限边界已缩小。"
  }
}
```

必须拒绝：

- 未知字段；
- 未知文件或章节；
- 绝对路径、父目录跳转和符号链接目标；
- 任意命令、工具调用或网络请求；
- 修改 policy、确认记录、历史 snapshot、contract、run、evidence；
- 跳过固定领域；
- 将非当前领域从 `unresolved` 直接改为终态；
- 无理由标记不适用或阻塞；
- 修改与本轮领域无关且无法解释的文档章节；
- 与当前 session、revision、policy 或草稿哈希不一致的提案；
- 声称用户已确认任一固定门禁。

`progress_assessment` 只是提案。后端根据未知项、领域状态和草稿变化重新计算 `made_progress`，并使用固定阈值决定是否阻塞。

`demand_update` 使用固定字段和字符串数组，后端合并、去重并确定性渲染 `demand.md`。普通回答一次最多把当前领域改为一个机器合同允许的终态；跨领域影响只能记录为待后续确认的建议，不能直接确认其他领域。

### 5.4 固定文件与章节白名单

Adapter 只能提交以下结构化草稿内容：

```text
source-of-truth-draft/
  PROJECT_SOURCE_OF_TRUTH.md
  PRD.md
  ARCHITECTURE.md
  UI_SPEC.md
  TEST_PLAN.md
  ACCEPTANCE.md
  DECISION_BOUNDARY.md
```

`demand.md` 由 `demand_update` 中的 normalized intent、scope、non-goals 和后端状态确定性生成。`assumptions.md`、`decisions.md`、`readiness.md`、`discovery.md`、`policy-reference.md` 和机器审计文件全部由后端从结构化数据库记录确定性生成，不接受 Adapter 提供文件或章节内容。Assumption 和 Decision DTO 必须固定包含内容、影响、置信度或选择、决策者、理由、受影响文件和解决状态，不接受自由 JSON。

每个事实源文件继续使用现有固定章节。更新 DTO 使用 `file + section + content`，后端通过 Markdown 章节解析器更新，禁止整文件覆盖和临时新增标题。

### 5.5 Readiness Review

所有领域满足机器合同允许状态后，系统执行一次独立的结构化 readiness review。它不是用户确认，也不能自行推进状态。

`DiscoveryReadinessProposal` 必须对八个固定 readiness gate 逐项返回：

- `gate`；
- `passed`；
- 中文理由；
- 引用的固定文件、章节和内容哈希；
- 未通过时的 blocking unknowns；
- 是否需要回到哪个固定领域继续澄清。

后端必须验证：

- 引用文件和章节属于白名单并真实存在；
- 引用哈希匹配当前草稿；
- 结构校验、必需章节、领域状态、关键假设和确认哈希等可确定性门禁由后端独立通过；
- 任一 gate 未通过时不得进入 `review_ready`；
- Review 输出变化不得直接改写事实源；需要修订时创建下一条聚焦问题；
- 最终 scope/design review packet 包含 scope、non-goals、风险、委托决定和逐 gate 证据，供用户看到后确认。

### 5.6 状态机所有权

`DiscoveryService` 继续拥有状态推进。Adapter 只能提出状态建议，不能执行状态跳转。

后端必须重新计算：

- 当前可回答领域；
- 领域状态是否合法；
- readiness gates 是否有完整证据；
- 范围和设计是否可以进入确认；
- 旧确认是否因内容变化失效；
- 是否达到 no-progress 或 focused-attempt 阈值；
- 是否需要创建 blocking decision；
- 是否可以冻结事实源；
- 是否可以生成或确认交付计划；
- 是否可以生成 Task Loop Contract 草稿。

### 5.7 单会话占用与原子持久化

新增 `discovery_operation_intents`，同时承担生成占用和 SQLite/Markdown 可恢复事务。它覆盖 `start`、`answer`、`rephrase`、`manual_completion`、`readiness_review`、`delivery_plan_generation` 和 `contract_generation`。Adapter 调用期间不持有 SQLite 长事务。

建议字段：

```text
id
session_id
operation_sequence
expected_revision
adapter_kind
adapter_version
input_hash
proposal_hash
context_hash
status
command_kind
retry_of_intent_id
lease_owner
lease_expires_at
cancellation_requested_at
proposal_json
expected_state_json
projection_json
installed_hashes_json
error_code
error_summary
created_at
updated_at
```

状态：

```text
generating -> prepared -> files_installed -> committed
prepared -> committed
generating -> cancelled
generating/prepared/files_installed -> failed
```

写入顺序：

1. 在短 SQLite 事务中重新验证 session revision、当前领域、输入、policy、展示确认和草稿哈希。
2. 创建 `generating` intent 并获取该 session 的唯一活跃生成占用。数据库使用 partial unique index 保证同一 session 同时最多一个 `generating`、`prepared` 或 `files_installed` intent。
3. 提交事务后构建受限 context packet 并调用 Adapter。并发请求返回 `turn_in_progress`，不会发起第二次模型调用。
4. Adapter 返回后，在新事务中验证 lease、revision、context hash 和 proposal，将 intent 推进到 `prepared`，固定 proposal 和目标投影哈希。
5. 无文件投影的 `start`、`rephrase` 和 `readiness_review` 在验证数据库目标状态后允许 `prepared -> committed`。
6. 有文件投影的回答或人工补全先将所有目标文件、原字节备份和 manifest 写入受控临时目录。
7. 通过现有 `FileTransaction` 风格的安装器逐个安装 Markdown 文件并记录 `files_installed` 与实际哈希。任一安装失败必须恢复此前已替换文件的精确原字节。
8. 在 SQLite 事务中再次验证 revision、lease 和安装哈希，写入 interaction、domain、assumption、decision、readiness 和 operation result，推进 revision 并提交 intent。数据库 commit 失败时必须恢复精确原文件；恢复失败则持久化 integrity blocker，并停止后续 Discovery 写入。
9. `delivery_plan_generation` 只写受当前 snapshot 约束的 draft plan/story/task 数据；`contract_generation` 在交付计划确认后写合同数据和确定性 execution artifact 文件。两者使用相同占用和恢复规则，但各自有独立 schema、预期状态和投影 manifest。
10. 启动恢复时：
   - 过期 `generating`：标记失败并释放占用，不自动重放模型调用；
   - `prepared` 且无安装文件：清理自有临时文件并标记失败；
   - `files_installed` 且哈希完全匹配：完成 SQLite commit；
   - 已安装文件不匹配：持久化 integrity blocker，不覆盖用户或外部修改；
   - `committed`：审计数据库与投影一致性，不自动改写历史。

不能在数据库已推进但 Markdown 未安装的状态向用户返回成功。多文件安装不声称具备操作系统级整体原子性；闭环依靠精确备份、manifest、补偿恢复和启动审计实现事务语义。

重试失败轮次必须创建新的 intent，并通过 `retry_of_intent_id` 关联历史。重试继续要求当前 revision 与原失败轮次的预期状态兼容；它不能覆盖或复用已提交轮次。

## 6. API 设计

在现有 Discovery 路由下增加：

```text
GET  /api/discovery-sessions/:session_id/turn
POST /api/discovery-sessions/:session_id/start
POST /api/discovery-sessions/:session_id/turns
POST /api/discovery-sessions/:session_id/turns/:turn_id/retry
POST /api/discovery-sessions/:session_id/operations/:operation_id/cancel
POST /api/discovery-sessions/:session_id/manual-completions
POST /api/discovery-sessions/:session_id/rephrase
POST /api/discovery-sessions/:session_id/pause
POST /api/discovery-sessions/:session_id/resume
POST /api/discovery-sessions/:session_id/review-readiness
POST /api/discovery-sessions/:session_id/enter-freeze-review
POST /api/discovery-sessions/:session_id/delivery-plan/generate
POST /api/discovery-sessions/:session_id/contracts/generate
POST /api/discovery-sessions/:session_id/complete
```

其中：

- `GET turn` 返回当前问题、领域、原因、最近成功结果和最近错误；
- `start` 只允许 `created -> clarifying`，生成首问但不修改草稿或解决领域；
- `POST turns` 接收回答和 `expected_revision`；
- `operations/:operation_id/cancel` 只取消当前 session 的 `generating` operation，持久化取消请求并终止对应 Codex 进程；取消后不应用 proposal；
- `manual-completions` 接收和 Adapter 输出相同的受限结构，但服务端覆盖 `adapter_kind=user`、当前 session/revision/domain、审计时间和决策者；它不接受任意文件、任意状态或客户端伪造的 Adapter 元数据；
- `rephrase` 只允许生成同一领域的新问题，不能改变已确认内容；
- `review-readiness` 只允许在全部领域满足条件后运行，并由后端决定是否进入 `review_ready`；
- `enter-freeze-review` 只允许范围和设计确认均为当前版本时进入冻结审查；
- Delivery Plan 和合同生成使用后端已存在的领域对象，不接受用户提交任意 contract JSON；
- 所有写请求继续要求浏览器 session token、同源检查和 revision CAS。

API 错误返回稳定机器码和中文用户消息：

- `adapter_unavailable`；
- `authentication_required`；
- `generation_timeout`；
- `invalid_proposal`；
- `stale_revision`；
- `write_failed`；
- `blocked_for_user_decision`；
- `integrity_blocked`；
- `invalid_transition`；
- `turn_in_progress`；
- `operation_cancelled`。

错误详情不得包含 token、完整 stderr、绝对凭证路径或未经脱敏的模型输出。

## 7. Codex Discovery Adapter

### 7.1 调用模式

每个用户命令只触发一次结构化 Codex 调用。首版不拆成多个并行 Agent。

首问生成、回答处理、readiness review 和交付计划生成使用不同 JSON Schema。它们共享同一 Adapter、安全环境、占用和审计机制，但输出类型不得互换。

Codex CLI 运行要求：

- `--ephemeral`；
- `--ignore-user-config`；
- `--ignore-rules`；
- 禁用 plugins、remote plugin 和 apps；
- `--sandbox read-only`；
- `--ask-for-approval never`；
- `--json`；
- `--output-schema`；
- 独立临时 `HOME`/`TMPDIR`，保留授权所需的 `CODEX_HOME`；
- 不给 Codex 注册项目的真实工作目录作为 cwd；
- 只通过 stdin 传递受限 context packet。

### 7.2 版本和审计

每轮保存：

- Adapter kind；
- Codex CLI version；
- policy id/version/hash；
- context hash；
- input hash；
- proposal hash；
- 输出字节数和持续时间；
- 更新文件与章节；
- 验证结果；
- 错误码和脱敏摘要。

用户界面展示简化信息，不展示内部提示词、完整模型输出或凭据环境。

### 7.3 不可用与失败

- CLI 不可发现或缺少结构化能力：`adapter_unavailable`；
- 没有可用认证：`authentication_required`；
- 超时：`generation_timeout`；
- 非 JSON、schema 不符或语义不完整：`invalid_proposal`；
- 连续无效输出达到固定阈值：创建 blocking decision 并暂停；
- 任一失败不得写入领域、事实源或确认状态。

## 8. 事实源与确认门禁

### 8.1 自动草稿更新

每次合法回答后，系统自动应用已验证的章节更新。用户不需要逐文件确认。

页面需要同时展示：

- 本轮修改文件；
- 修改章节；
- 修改后的完整章节内容；
- 更新前后哈希；
- 当前草稿整体哈希；
- 持久化状态。

### 8.2 范围和设计确认

范围确认绑定：

- `demand.md`；
- `PRD.md` 的 Problem、Users、Use Cases、Scope、Non-Goals；
- 与范围相关的 decisions 和 assumptions；
- 当前领域状态集合。

设计确认绑定：

- `ARCHITECTURE.md`；
- `UI_SPEC.md`；
- `TEST_PLAN.md`；
- `ACCEPTANCE.md`；
- `DECISION_BOUNDARY.md`；
- 与设计相关的 decisions 和 assumptions；
- 当前领域状态集合。

任一绑定内容改变后，对应确认失效，UI 回到待确认状态。

### 8.3 冻结与交付计划

事实源冻结继续绑定用户当前看到的固定文件集合和整体内容哈希。

冻结后：

1. 后端生成不可变 snapshot id 和 hash；
2. 进入 `planning_tasks`；
3. 由 Codex Discovery Adapter 提议 Story、Task 与 acceptance criteria；
4. 后端验证计划必须可测试、绑定当前 snapshot、至少包含一个任务；
5. 用户确认交付计划；
6. 后端生成 Task Loop Contract 草稿和 execution context；
7. Discovery 完成并进入合同审查页面。

交付计划确认和 Task Loop Contract 确认必须继续分开。

`DiscoveryPlanProposal` 只能包含 Story、Task、依赖、顺序、acceptance criteria 和每个任务的 contract goal。后端把它映射为现有 `NewDeliveryPlan`，拒绝空计划、不可测试标准、循环依赖、未知 snapshot、重复任务 id、执行命令、权限扩张或任意 Loop Contract terms。合同 terms 仍由后端根据固定模板、事实源和严格验证命令注册表生成。

## 9. 前端组件

建议新增或拆分：

```text
apps/workbench-web/src/features/discovery/
  DiscoveryWorkspace.tsx
  DiscoveryDomainRail.tsx
  DiscoveryConversation.tsx
  DiscoveryAnswerComposer.tsx
  DiscoveryTurnResult.tsx
  DiscoveryRecoveryPanel.tsx
  DiscoveryCheckpointBar.tsx
  DiscoveryDeliveryPlan.tsx
  useDiscoveryLoop.ts
```

现有 `DiscoveryBoard.tsx` 可以逐步变成组合入口，避免一次性重写整个 `AppShell`。

### 9.1 状态显示

页面必须有稳定布局，不因加载、错误、长问题或文件列表改变整体尺寸。

- 生成中：保留旧内容，显示当前命令和取消按钮；
- 成功：展示本轮结果和下一问；
- 错误：保留旧内容，显示稳定错误码对应的中文提示；
- stale revision：自动刷新最新 snapshot，不静默重放用户输入；
- blocked：显示阻塞原因、受影响领域、建议选项和恢复条件；
- paused：输入锁定，保留草稿和对话；
- completed：切换到 Task Loop Contract 审查，不再显示可提交回答控件。

### 9.2 错误恢复入口

Codex 不可用、超时或输出无效时提供：

- 重试本轮；
- 手动填写当前领域；
- 查看脱敏技术错误摘要；
- 暂停需求发现。

技术摘要默认折叠，不能显示 token 或完整内部 prompt。

## 10. 测试策略

所有生产行为使用 TDD 实现。每个功能点在测试通过后单独提交。

### 10.1 后端单元与集成测试

- Proposal JSON schema 和语义验证；
- 文件、章节和状态白名单；
- session revision CAS；
- 一轮成功写入 interaction、domain、files 和 turn result；
- 无效提案零副作用；
- Markdown 安装失败与数据库失败恢复；
- 重启恢复 `generating`、`prepared`、`files_installed` 和 `committed` intent；
- 同一 session 单操作占用、取消和过期 lease；
- Codex 不可用、认证失败、超时、无效输出错误分类；
- 人工补全不绕过相同验证器；
- no-progress 与 focused-attempt 阈值；
- 内容变化使范围或设计确认失效；
- 冻结、Delivery Plan 和合同生成的状态门禁；
- 浏览器认证、同源和错误脱敏。

### 10.2 前端测试

- 当前领域与下一问展示；
- 回答提交防重复；
- 成功结果展示理解、文件和剩余不确定项；
- 错误状态提供四个固定恢复入口；
- stale revision 刷新且不重放；
- 人工补全表单；
- 领域导航状态；
- 范围、设计、冻结和交付计划确认锁；
- 完成后进入合同审查；
- 用户可见文案均为中文。

### 10.3 端到端验收

必须有 fake-backed 确定性浏览器测试：

```text
注册临时项目
-> 创建模糊需求
-> 确认固定 Discovery policy
-> 完成多轮问答
-> 查看事实源更新
-> 触发一次失败并重试
-> 人工补全一个领域
-> 完成 11 个领域与 readiness gates
-> 确认范围和设计
-> 确认并冻结事实源
-> 查看并确认 Delivery Plan
-> 到达 Task Loop Contract 页面
-> 验证合同确认前运行按钮锁定
```

真实 Codex smoke 单独运行，要求网络和认证可用。若真实 smoke 因外部网络失败，必须明确报告，不能由 fake-backed 测试替代成功结论。

## 11. 提交边界

实现按以下功能点独立测试并提交：

1. Discovery operation 数据模型、迁移和严格校验器；
2. operation intent、文件事务和启动恢复；
3. Discovery API 与 fake Adapter；
4. Codex Discovery Adapter；
5. 单轮对话 UI 与本轮结果展示；
6. 错误恢复、人工补全、暂停和恢复 UI/API；
7. 范围和设计确认及失效处理；
8. 事实源冻结、Delivery Plan 与合同生成 UI/API；
9. fake-backed 浏览器端到端验收与文档更新。

每个提交前至少运行该功能点的定向测试；影响共享状态机、文件事务或路由时，同时运行后端全量测试。影响 `AppShell`、API client 或公共状态组件时，同时运行前端全量测试和生产构建。

## 12. 完成条件

本切片只有在以下条件全部满足时才算完成：

- 用户仅通过 Web UI 可以从模糊需求走到 Task Loop Contract 审查；
- 项目级 policy/中文展示确认、四个 Discovery checkpoint 和后续 Task Loop Contract 确认均由用户显式操作且绑定精确内容；
- Codex 无权直接写项目或推进状态机；
- 无效或失败轮次不会留下部分状态；
- 重启后可以审计并恢复未完成的写入；
- 人工补全不降低任何固定合同标准；
- fake-backed 端到端测试覆盖成功、失败恢复和合同锁；
- 后端全量测试、Clippy、前端全量测试与生产构建通过；
- 网络可用时真实 Codex smoke 成功，或在网络不可用时明确记录外部阻塞且不宣称真实闭环已验证；
- 每个功能点均有独立 Git commit，没有 push。
