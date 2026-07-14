# 变更受理垂直切片设计

日期：2026-07-14  
状态：已独立审查，可进入实施规划

## 目的

在已经闭合的 Evidence / Acceptance 循环之后，实现第一条受控的 Change Intake 闭环，使用户在验收阶段选择“请求变更”后，系统能够先澄清和分类，再创建新的控制面对象，并在用户确认新的任务循环合同后返回已有的自主执行循环。

本切片证明以下最短信任链：

```text
不可变的 change_requested 验收记录
-> 启动固定的 system.change-intake@1 循环
-> 确认变更原因、时机、范围、期望结果和成功标准
-> Codex 只读分析并提出结构化路线建议
-> 后端校验完整性、影响范围和路线约束
-> 用户确认最终路线
-> 后端确定性生成替代任务、变更发现会话、待办草稿或新需求草稿
-> 写入不可变 Change Intake Record
-> 需要继续当前交付时，由用户确认新的 Task Loop Contract
-> 回到已有 Codex-backed Task Development Loop
```

该切片不是通用工作流引擎，也不处理执行过程中随口提出的新想法。第一版唯一入口是 Acceptance 阶段已经记录的 `change_requested` 决定。

本切片同时落实已确认的 Workbench 中文显示基线。MVP 是单语言中文产品，不在这一阶段引入运行时语言切换或通用 i18n 框架。

## 架构方案取舍

考虑过三种方案：

1. 直接把 `change_requested` 送回现有 Demand Discovery；实现最少，但无法区分实现缺口、需求变化和待办拆分，也无法生成精确的替代任务审计链；
2. 建立通用工作流 DSL；长期灵活，但会提前引入远超 MVP 所需的状态编排、权限和迁移复杂度；
3. 建立固定 `system.change-intake@1` 控制循环，并只复用现有 Discovery、Contract 和 Task Runtime 服务。

采用方案 3。它保留固定边界和可审计状态，同时避免重复实现 Source of Truth、合同确认和执行协调器。

## 已确认的产品决定

### 第一版入口

仅支持：

```text
passed run
-> 用户查看完整 evidence
-> Request changes
-> immutable acceptance record
-> Start Change Intake
```

第一版不从以下入口自动创建 Change Intake：

- 执行中的临时想法；
- 未通过或 blocked run；
- 普通 backlog 编辑；
- 尚未冻结的 Discovery 草稿；
- Agent 自己发现的潜在改进。

这些入口以后可以复用同一策略，但不属于本切片。

### 四类固定路线

Change Intake 只能推荐和确认以下四类路线：

1. `implementation_correction`：实现修正；
2. `current_demand_change`：当前需求发生实质变化；
3. `backlog`：转入待办；
4. `new_demand`：拆分为新需求。

AI 可以推荐路线，用户可以选择不同路线。用户选择与 AI 推荐不同时，必须填写覆盖理由。任何路线都不能由模型自动确认。

### 实现修正

实现修正表示冻结的需求、架构、UI 规范、验收标准和决策边界仍然成立，失败来自实现没有完整满足原合同。

固定行为：

- 旧 task、旧 contract、旧 run、evidence 和 acceptance 永久不可修改；
- 创建带 `replaces_task_id` 的新 task；
- 新 task 绑定原 current Source of Truth snapshot；
- 创建一份由已完成 Change Intake 派生的 replacement delivery plan；
- replacement plan 包含一条带 `replaces_story_id` 的 replacement story；
- 创建新的未确认 Task Loop Contract；
- 新合同确认前，demand 保持 `change_requested`，项目执行保持锁定；
- 用户确认新合同的同一 SQLite 事务中：
  - 新合同 `draft -> confirmed`；
  - 新 task `not_started -> ready`；
  - 旧合同 `confirmed -> superseded`；
  - demand `change_requested -> planned`；
- 之后只能通过现有 guarded run API 开始新的 attempt。

确认新合同前，旧合同仍保留 `confirmed` 状态用于历史审计，但旧 task 已是 `change_requested`，因此旧合同不能再次启动任务。现有 Task Guard 和 run preparation 必须继续要求 task 为 `ready`，不能仅凭 contract 为 `confirmed` 授权执行。

### 当前需求变更

当前需求变更表示需求、架构、UI 规范、测试要求、权限或决策边界至少有一项发生实质变化。

固定行为：

- 从原 current snapshot 复制出新的可编辑 Source of Truth draft；
- 创建关联当前 Change Intake 的 Change Discovery Session；
- 只重新追问被判定受影响的领域；
- 未受影响领域继承旧内容和可追溯理由；
- 所有 readiness gates 和跨文件一致性检查必须重新运行；
- Change Discovery 继续受固定 `system.demand-discovery@1` 约束；
- 创建 Change Discovery Session 前，项目必须已确认当前精确的 Demand Discovery policy reference；
- scope、design、Source of Truth freeze 和 delivery plan 等固定确认节点仍由用户确认；
- 新 snapshot 成为 current 时，旧 snapshot 变为 `superseded`；
- 新 snapshot 成为 current 的同一事务中，该 demand 下所有仍为 `draft` 或 `confirmed` 且绑定旧 snapshot 的合同变为 `superseded`；
- 新故事、任务和合同草稿从新的 delivery plan 生成；
- 不自动确认合同，也不自动开始任务。

该路线采用“局部重新澄清、全局重新验证”，不能以继承旧内容为理由跳过完整 readiness 校验。

### Backlog 和新需求

`backlog` 路线只创建一个关联的 backlog demand 草稿。`new_demand` 路线只创建一个独立 draft demand。两者均：

- 不自动启动 Discovery；
- 不自动冻结 Source of Truth；
- 不创建任务或合同；
- 不占用项目执行槽位；
- 不改变旧 acceptance；
- 不推断用户接受原交付。

确认这两类路线前，系统必须额外询问当前交付如何处理：

```text
requires_correction
-> 除创建 backlog / new demand 草稿外，当前交付仍需走实现修正
-> 同一次 Intake 同时生成 replacement task 和新合同草稿

close_unaccepted
-> 只创建 backlog / new demand 草稿
-> 原 demand、task 和 acceptance 仍保持 change_requested
-> final Change Intake Record 标记“变更已转移，本次交付未接受”
```

`close_unaccepted` 是 Change Intake 的审计结论，不修改旧 acceptance 决定，也不把 demand 伪装成 `accepted`。

## 固定 Change Intake 策略

第一版必须打包产品自带策略：

```text
Policy id: system.change-intake
Version: 1.0.0
Product shorthand: system.change-intake@1
Loop type: change_intake
Authority: planning_read + planning_write
Project execution: forbidden
```

策略文件：

```text
docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.md
docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json
```

新增 Change Intake Markdown 合同从第一版开始使用中文。它对应的 JSON 合同必须包含 `human_contract_hash`，运行时同时校验 Markdown 字节 hash 与 canonical JSON hash。

所有策略确认页面还必须使用版本化、canonical 的中文 `PolicyPresentation`，而不是由可随前端发布变化的文案映射临时拼装。Presentation 至少绑定 policy id、policy version、policy hash、locale、presentation version、实际展示 sections 和 `presentation_hash`。用户开始一个新控制循环前必须同时存在：

- 精确 machine policy acknowledgement；
- 精确中文 presentation acknowledgement。

现有 `system.demand-discovery@1` 和 `system.acceptance@1` 的已发布 Markdown / JSON 文件不在本切片中原地翻译或改写。它们新增独立的 `zh-CN` Presentation artifact；历史 machine acknowledgement 继续有效作机器权限审计，但在用户下一次执行该策略动作前，Workbench 必须补做一次中文 presentation acknowledgement。Presentation 内容变化必须提升 presentation version/hash 并重新确认；机器 policy 不变时无需伪造新的 policy version。

JSON 字段和内部模型提示词可以使用英文。所有 Workbench 可见文案、状态、错误、确认说明和审计摘要必须使用中文；策略 ID、记录 ID、文件路径和 hash 保留机器原值。

### 固定输入

- 精确的策略 id、version 和 content hash；
- 精确的中文 presentation locale、version、hash 及 acknowledgement；
- `change_requested` acceptance record；
- acceptance 绑定的 project、demand、task、run、contract 和 snapshot；
- change summary、reviewer summary 和 evidence manifest 引用；
- 用户提供的变更原因、处理时机、期望范围、期望结果和成功标准；
- 当前 demand 和 execution slot 状态。

### 固定问题

进入路线分析前必须确认：

1. 为什么需要变更；
2. 何时需要处理；
3. 用户认为变化涉及什么范围；
4. 期望结果是什么；
5. 成功标准是什么；
6. 是否存在不能改变的保留项。

缺少任何必填答案时，Codex 不得生成可确认 proposal。

### 固定影响领域

每个 proposal 必须完整覆盖：

- requirements；
- architecture；
- UI；
- testing；
- permissions；
- decision boundary。

每个领域只能使用：

```text
preserved
implementation_gap
material_change
not_applicable_with_reason
```

`not_applicable_with_reason` 必须包含非空理由。

### 允许操作

- 读取脱敏后的历史控制面上下文；
- 记录 Change Intake machine policy 和中文 presentation acknowledgement；
- 记录用户澄清交互；
- 调用只读 Codex advisor；
- 写入 proposal 和 readiness 状态；
- 记录用户路线确认；
- 在确认后确定性创建允许的控制面对象；
- 写入 Change Intake draft 和 immutable final record；
- 记录 materialization recovery intent。

### 禁止操作

- 修改产品文件；
- 执行项目命令；
- 启动任务；
- 修改旧 acceptance、run、evidence、task 或 contract 内容；
- 未确认路线前创建任务、合同、snapshot、Discovery Session 或新 demand；
- 代表用户确认路线、snapshot、delivery plan 或 Task Loop Contract；
- 读取 secrets 或 `.env`；
- 根据 backlog / new demand 分类推断原交付已接受；
- 在模型输出无效时自动选择默认路线。

### 成功条件

Change Intake 只有在以下条件全部满足时完成：

- 必填澄清内容完整；
- proposal 覆盖全部影响领域；
- proposal 绑定的 context hash 当前有效；
- 用户明确确认 selected route；
- 路线覆盖时的 override reason 符合要求；
- backlog / new demand 的 current delivery disposition 已确认；
- materialization 结果符合路线约束；
- immutable Change Intake Record 已写入并通过 hash 校验。

### 停止和失败规则

以下情况停止并等待用户：

- Codex 不可用或输出 schema 无效；
- 关键上下文缺失或 hash 不一致；
- 当前 demand 出现 active run；
- proposal 存在未回答问题；
- 用户选择与 proposal 不兼容的路线；
- materialization 需要扩大权限或改变未确认的产品决定；
- 文件投影或 SQLite 写入不能安全完成。

暂停、blocked 或失败时必须保留 draft、interaction history 和具体原因。系统不得静默丢弃用户已回答的信息。

## 固定阶段和状态机

### 阶段

```text
Load Context
-> Clarify Intent
-> Assess Impact
-> Recommend Route
-> User Confirmation
-> Materialize
-> Finalize Record
```

页面向用户显示中文：

```text
加载上下文
-> 澄清意图
-> 评估影响
-> 推荐路线
-> 用户确认
-> 生成后续对象
-> 固化记录
```

### Session 状态

```text
created
-> clarifying
-> assessing
-> awaiting_route_confirmation
-> materializing
-> completed
```

Side states：

```text
clarifying / assessing / awaiting_route_confirmation -> blocked
clarifying / assessing / awaiting_route_confirmation / blocked -> paused
clarifying / assessing / awaiting_route_confirmation / blocked / paused -> cancelled
materializing -> materialization_failed
created / clarifying / assessing / awaiting_route_confirmation / blocked / paused -> policy_violation
```

恢复规则固定如下：

- `blocked` 保存进入前的 `resume_status`；阻断原因解决并重新校验 context hash 后，通过显式 resume 回到该状态；
- `paused` 同样保存 `resume_status`；只有用户调用 resume 后才恢复，恢复时重新校验 policy、presentation、acceptance、snapshot 和 context hash；
- 若 resume 发现 context hash 已变化，系统以 CAS 将 Session 转到 `clarifying`，清空 `current_proposal_id`、`selected_route` 和 disposition projection，追加 `context_invalidated` interaction，并保留旧 proposal / interaction 历史；用户更新澄清后重新 analyze。不存在停留在 paused/blocked 却又无法 analyze 的状态；
- `materializing` 由 write intent 协调器独占，不能 pause 或 cancel；请求返回 `409 materialization_in_progress`；
- `materialization_failed` 保留原 confirmation、subject 和 intent，只允许对相同 subject 显式 retry；在 intent 完成或经完整性修复前不能 pause、cancel、重选路线或新建 Session；
- `cancelled` 是该 Session 的终态。只要同一 acceptance 尚无 completed record，用户可以显式新建一个 Session，新 Session 记录 `restarts_session_id` 指向最近的 cancelled Session；
- `policy_violation` 只允许从 `created`、`clarifying`、`assessing`、`awaiting_route_confirmation`、`blocked` 或 `paused` 进入，是没有 materialization intent 的完整性终态。若 materializing 时发现策略或完整性违规，Session 进入 `materialization_failed` 并保留 intent，不能转为可重启的 `policy_violation`；
- 修复 policy_violation 后必须显式新建 Session，并记录 `restarts_session_id`；旧 Session 永不改写；
- 已存在 completed Change Intake Record 的 acceptance 不允许再次启动 Intake。

### 并发和执行锁

- 一个 demand 同一时间最多一个 active Change Intake；
- 一个 acceptance record 同时最多一个 active Change Intake，且最终最多一个 completed Change Intake Record；已取消或策略违规的历史 Session 可以通过 `restarts_session_id` 保留；
- active Change Intake 期间，该 demand 不允许开始 task run；
- `change_requested` task 不能通过旧 contract 开始 run；
- backlog 或其他 demand 的草稿不会占用 execution slot；
- 用户确认新 replacement contract 后，Change Intake 已完成，执行权仍由该新合同控制。

用于 partial unique index 的 non-terminal / active 集合固定包含：`created`、`clarifying`、`assessing`、`awaiting_route_confirmation`、`blocked`、`paused`、`materializing`、`materialization_failed`。`cancelled` 和 `policy_violation` 允许同一 acceptance / demand 后续创建带 restart link 的 Session；`completed` 虽是终态，但 API 必须因 completed record 唯一约束拒绝再次创建。

## Codex Change Intake Advisor

### 角色边界

新增只读 `ChangeIntakeAdvisor` 抽象，第一版实现为 `CodexCliChangeIntakeAdvisor`。

输入仅包含脱敏后的：

- Source of Truth snapshot 文件；
- 原 task context；
- 原 Loop Contract；
- acceptance change request；
- change summary；
- reviewer 和 evidence 摘要；
- 用户澄清交互；
- 固定 Change Intake policy。

不向 advisor 提供：

- 项目源码工作区；
- secrets 或环境变量；
- Maker 会话；
- 写权限；
- 项目命令执行能力；
- 网络访问。

Advisor 使用 fresh、ephemeral、read-only Codex CLI 调用和严格 JSON schema。内部 system prompt 可以使用英文，但 UI 只展示经过后端映射的中文内容。

### 结构化输出

```json
{
  "context_hash": "...",
  "summary": "...",
  "recommended_route": "implementation_correction",
  "rationale": "...",
  "impact": {
    "requirements": { "classification": "preserved", "reason": "..." },
    "architecture": { "classification": "preserved", "reason": "..." },
    "ui": { "classification": "implementation_gap", "reason": "..." },
    "testing": { "classification": "implementation_gap", "reason": "..." },
    "permissions": { "classification": "preserved", "reason": "..." },
    "decision_boundary": { "classification": "preserved", "reason": "..." }
  },
  "preserved_items": ["..."],
  "changed_items": ["..."],
  "route_blueprints": {
    "implementation_correction": {
      "available": true,
      "unavailable_reason": null,
      "replacement_story": {
        "title": "...",
        "body": "...",
        "acceptance_criteria": ["..."]
      },
      "replacement_task": {
        "title": "...",
        "body": "...",
        "goal": "...",
        "verification_commands": ["..."]
      },
      "contract_scope": {
        "allowed_actions": ["..."],
        "forbidden_actions": ["..."],
        "human_decision_points": ["..."]
      }
    },
    "current_demand_change": {
      "available": false,
      "unavailable_reason": "未发现需求、架构或决策边界的实质变化",
      "domain_plan": null
    },
    "backlog": {
      "available": true,
      "unavailable_reason": null,
      "draft_demand": { "title": "...", "raw_text": "..." },
      "requires_correction_blueprint": {
        "replacement_story": { "title": "...", "body": "...", "acceptance_criteria": ["..."] },
        "replacement_task": { "title": "...", "body": "...", "goal": "...", "verification_commands": ["..."] },
        "contract_scope": { "allowed_actions": ["..."], "forbidden_actions": ["..."], "human_decision_points": ["..."] }
      }
    },
    "new_demand": {
      "available": true,
      "unavailable_reason": null,
      "draft_demand": { "title": "...", "raw_text": "..." },
      "requires_correction_blueprint": {
        "replacement_story": { "title": "...", "body": "...", "acceptance_criteria": ["..."] },
        "replacement_task": { "title": "...", "body": "...", "goal": "...", "verification_commands": ["..."] },
        "contract_scope": { "allowed_actions": ["..."], "forbidden_actions": ["..."], "human_decision_points": ["..."] }
      }
    }
  },
  "missing_questions": []
}
```

后端重新计算 context hash，并逐字段验证固定枚举、领域完整性、非空理由、后续对象蓝图和路线约束。模型返回的 route 只是建议，不改变数据库工作流状态。

`route_blueprints` 整体是 proposal hash 的一部分。Advisor 必须对四条路线分别返回：

- `available = true` 和完整蓝图；或
- `available = false` 和非空 `unavailable_reason`。

不同路线要求：

- 实现修正：replacement story、task goal、acceptance criteria、verification commands 和 contract scope；
- 当前需求变更：完整覆盖 11 个固定 Discovery domains。每个领域明确 `inherit` 或 `reopen`、parent source status、继承理由或 draft delta；缺少任何领域即 proposal 无效；
- Backlog / 新需求：目标 demand 的 title 和 raw text；
- `requires_correction`：在 Backlog / 新需求蓝图之外，还必须包含 replacement story/task blueprint。

当 `current_demand_change.available = true` 时，`domain_plan` 必须是覆盖以下 11 个 key 的规范化对象：`product_intent`、`scope`、`user_flows`、`functional_requirements`、`architecture`、`ui_ux`、`testing`、`security_permissions`、`execution_boundary`、`delivery_plan`、`risks_assumptions`。每个值固定为：

```json
{ "mode": "inherit | reopen", "source_status": "confirmed | not_applicable_with_reason", "inherit_reason": "... | null", "draft_delta": "... | null" }
```

`inherit` 要求非空 `inherit_reason` 且 `draft_delta = null`；`reopen` 要求非空 `draft_delta`，Materializer 将目标状态设为 `unresolved`。当 route unavailable 时，`domain_plan = null`。

存储的 proposal 不允许使用 `$ref`、`same_as` 或运行时继承来代替蓝图内容。即使多个路线的修正内容相同，也必须在各自路线下保存完整对象，并由 proposal hash 绑定实际字节。

用户只能确认 `available = true` 的路线。若用户认为不可用路线应当可用，必须修改澄清或人工影响判断并重新分析，产生新的 proposal；系统不能在旧 proposal 上补蓝图。

最终 `subject_hash` 对以下规范化对象计算：精确 machine policy reference、精确中文 presentation reference、context hash、proposal id/hash、selected route、current delivery disposition、override reason，以及所选路线对应的完整 blueprint。对于 Backlog / 新需求的 `requires_correction`，subject 同时绑定 draft demand blueprint 和 replacement correction blueprint。

Materializer 只能按确认 subject 中的蓝图创建对象，不能重新调用 Codex、扩展范围或自行补充验收标准。

### 路线校验

`implementation_correction`：

- 不允许任何领域为 `material_change`；
- 至少一个领域为 `implementation_gap`；
- 不允许扩大 permissions 或 decision boundary；
- replacement task 必须能继续绑定原 current snapshot。
- replacement story/task/contract blueprint 必须完整且验证命令来自现有 registry。

`current_demand_change`：

- 至少一个领域为 `material_change`；
- proposal 必须完整列出 11 个 Discovery domains 的 `domain_plan`；
- 每个 `reopen` 领域必须包含可审查的 draft delta，Materializer 将其状态初始化为 `unresolved`；
- 每个 `inherit` 领域必须包含 parent source status 和非空 inherit reason；Materializer 保留 parent 状态与理由，并增加 origin 标记，但这些领域仍参加全局 readiness 和跨文件校验；
- 必须重新运行全部 readiness gates。

`backlog` / `new_demand`：

- proposal 必须说明为何不属于当前 demand；
- 必须包含草稿标题和原始描述；
- 必须等待 current delivery disposition；
- 不允许自动开始 Discovery。

Codex 不可用或结果无效时，Session 进入 `blocked`。用户可以重试 Advisor，或手动填写全部影响领域和路线理由后提交用户 proposal；后端仍执行同样的 schema 和路线校验，不提供自动降级路线。

用户手工 proposal 也必须提供同一版本的完整 `route_blueprints` 结构，而不是只填写最终选择路线。这样用户改变选择时仍能在确认前审查确定的输出蓝图；缺失路线必须明确标记 unavailable 并说明理由。

## 数据模型

新增 migration：

```text
apps/workbench-api/migrations/0005_change_intake.sql
```

### change_intake_sessions

```text
id
project_id
demand_id
acceptance_id
run_id
task_id
loop_contract_id
source_snapshot_id
restarts_session_id NULL
policy_id
policy_version
policy_hash
policy_acknowledgement_id
presentation_locale
presentation_version
presentation_hash
presentation_acknowledgement_id
status
resume_status
stage
context_hash
clarification_json
current_proposal_id
selected_route
current_delivery_disposition
blocked_reason
state_revision
draft_path
created_at
updated_at
completed_at
```

Partial unique indexes：

- 同一 demand 只能存在一个非 terminal Change Intake；
- 同一 acceptance 只能存在一个非 terminal Change Intake；
- `change_intake_records.acceptance_id UNIQUE` 保证同一 acceptance 最终最多一个 completed record。

### change_intake_interactions

```text
id
session_id
sequence
interaction_type
body_json
made_progress
created_at
UNIQUE(session_id, sequence)
```

交互记录只追加，不覆盖旧回答。最新 clarification projection 由后端从交互历史确定性生成。

### change_intake_proposals

```text
id
session_id
sequence
advisor_kind
context_hash
recommended_route
summary
rationale
impact_json
preserved_items_json
changed_items_json
route_blueprints_json
missing_questions_json
proposal_hash
created_at
UNIQUE(session_id, sequence)
```

新的分析生成新 proposal；旧 proposal 保留历史。只有当前、完整且 context hash 匹配的 proposal 可以确认。

### change_intake_confirmations

```text
id
session_id UNIQUE
proposal_id
proposal_hash
recommended_route
selected_route
override_reason
current_delivery_disposition
selected_blueprint_json
subject_hash
confirmed_at
```

确认记录不可变，并绑定精确 `proposal_hash` 和 `subject_hash`。重复相同请求幂等返回同一记录；冲突路线或变化后的 proposal 返回 workflow conflict。

### change_intake_materialization_intents

```text
id
session_id UNIQUE
confirmation_id
subject_hash
route
expected_state_json
output_ids_json
projection_json
owned_paths_json
installed_hashes_json NULL
status: prepared | files_installed | committed | failed
owner_token NULL
lease_expires_at NULL
state_revision
failure_reason
attempt_count
created_at
updated_at
```

该表只用于 SQLite 与 `.ai-dev` 投影之间的恢复，不代表最终用户决定。所有 output IDs 和文件路径在 `prepared` 时确定；恢复不得重新生成 ID、改变 blueprint 或扩大 owned paths。

### change_intake_records

```text
id
session_id UNIQUE
project_id
demand_id
acceptance_id UNIQUE
confirmation_id UNIQUE
selected_route
current_delivery_disposition
proposal_hash
context_hash
output_refs_json
presentation_locale
presentation_version
presentation_hash
presentation_acknowledgement_id
record_path
record_hash
created_at
```

该表是最终不可变 Change Intake 结果。`record_hash` 是对不含 `record_hash` 字段的确定性 `record.md` 字节计算得到的 SHA-256，避免 projection 自引用。SQLite row、文件内容和 output refs 任一不一致都视为 integrity blocker。

### 关联字段

新增版本化展示表：

```text
system_policy_presentations
  policy_id
  policy_version
  policy_hash
  locale
  presentation_version
  presentation_hash
  sections_json
  artifact_path
  UNIQUE(policy_id, policy_version, policy_hash, locale, presentation_version, presentation_hash)

project_policy_presentation_acknowledgements
  id
  project_id
  policy_id
  policy_version
  policy_hash
  locale
  presentation_version
  presentation_hash
  acknowledged_at
  UNIQUE(project_id, policy_id, policy_version, policy_hash, locale, presentation_version, presentation_hash)
```

控制循环 Session 和最终 record 都保存 presentation reference / acknowledgement id。这样中文确认内容是审计输入，不随未来前端文案变化。

`internal_tasks` 新增：

```text
replaces_task_id NULL
origin_change_intake_id NULL
```

`user_stories` 新增：

```text
replaces_story_id NULL
origin_change_intake_id NULL
```

`loop_contracts` 新增：

```text
replaces_contract_id NULL
origin_change_intake_id NULL
```

`delivery_plans` 新增：

```text
origin_kind NOT NULL DEFAULT 'discovery'
origin_change_intake_id NULL
replaces_delivery_plan_id NULL
```

`discovery_sessions` 新增：

```text
origin_change_intake_id NULL
```

`demands` 新增：

```text
origin_change_intake_id NULL
parent_demand_id NULL
```

这些字段只建立审计关系，不允许级联删除历史 task、contract、acceptance 或 run。`origin_kind` 只允许 `discovery` 或 `change_intake_replacement`。

## 文件结构

### 固定策略

```text
docs/contracts/
  CHANGE_INTAKE_LOOP_CONTRACT_V1.md
  CHANGE_INTAKE_LOOP_CONTRACT_V1.json
  presentations/
    DEMAND_DISCOVERY_LOOP_CONTRACT_V1.zh-CN.json
    ACCEPTANCE_LOOP_CONTRACT_V1.zh-CN.json
    CHANGE_INTAKE_LOOP_CONTRACT_V1.zh-CN.json
```

每个 presentation JSON 含 policy reference、locale、presentation version 和固定 sections；其 canonical JSON SHA-256 是 `presentation_hash`。前端只显示已由后端校验并随 policy API 返回的 sections，不内置另一份可漂移的策略说明。

### 每次 Change Intake 的工作文件

```text
.ai-dev/change-intake/<demand-id>/<intake-id>/
  draft.md
  record.md
```

`draft.md` 是可恢复的当前 projection，可在 clarification 和 proposal 更新时重写。`record.md` 只有在 materialization 完成后写入，内容和 hash 不可变。

最终 record 至少包含：

- 原 acceptance、run、task、contract、snapshot 引用；
- 原始 change request；
- 用户澄清答案；
- AI 推荐路线和理由；
- 六个影响领域；
- 保留项与变更项；
- 用户选择路线和 override reason；
- current delivery disposition；
- 生成的 replacement task、contract、Discovery Session、backlog 或 new demand 引用；
- 写入时间。

文件正文不包含自身 `record_hash`。hash 存在 SQLite `change_intake_records`、API integrity view 和上级 evidence/audit 引用中。

Backlog / new demand 草稿继续使用现有 `.ai-dev/demands/<demand-id>/` 结构，不在 Change Intake 目录复制完整需求内容。

## 服务边界

### ChangeIntakeService

负责：

- 创建和读取 Session；
- 验证 acceptance 和历史绑定；
- 记录澄清交互；
- 计算 context hash；
- 调用 Advisor 并验证 proposal；
- 记录用户确认；
- 调用 Materializer；
- 返回聚合 Workbench view。

不负责：

- 修改产品文件；
- 执行任务；
- 运行 Discovery 的领域逻辑；
- 确认 Task Loop Contract。

### ChangeIntakeMaterializer

负责确认后的确定性控制面写入：

- 创建 replacement task / contract draft；
- 创建 replacement delivery plan；
- 创建 Change Discovery Session 和 draft projection；
- 创建 backlog / new demand draft；
- 写入 final record；
- 维护 write intent 和恢复。

它不调用 Codex，不选择路线，也不自动确认任何后续对象。

### 复用现有服务

- `DiscoveryService` 继续拥有领域状态、readiness、确认、freeze 和 delivery plan；
- `ContractService` 继续拥有合同确认；
- `TaskExecutionRuntime` 继续拥有 run start / cancel；
- `AcceptanceService` 不增加修改历史 acceptance 的接口；
- `SourceOfTruthRepository` 继续拥有 snapshot current / superseded 约束。

## API

```text
GET  /api/system-loop-policies/system.change-intake/versions/1.0.0
POST /api/projects/:project_id/policy-acknowledgements
POST /api/projects/:project_id/policy-presentation-acknowledgements

POST /api/acceptance-records/:acceptance_id/change-intakes
GET  /api/acceptance-records/:acceptance_id/change-intakes
GET  /api/change-intakes/:intake_id
POST /api/change-intakes/:intake_id/interactions
POST /api/change-intakes/:intake_id/analyze
POST /api/change-intakes/:intake_id/confirm-route
POST /api/change-intakes/:intake_id/materialize
POST /api/change-intakes/:intake_id/retry-materialization
POST /api/change-intakes/:intake_id/pause
POST /api/change-intakes/:intake_id/resume
POST /api/change-intakes/:intake_id/cancel
```

所有 POST 继续使用本地 Workbench token 和严格 browser command Origin 校验。

策略 GET 同时返回精确 machine policy reference、当前 `zh-CN` presentation reference 和已校验 sections。创建 Change Intake 和继续 Change Discovery 前同时校验两类 acknowledgement；只确认 machine policy 或只确认中文 presentation 都不能越过门禁。

`POST .../change-intakes`：

- 仅接受 `change_requested` acceptance；
- 验证 acceptance projection integrity；
- 验证没有 active Change Intake；
- acceptance 没有 completed Change Intake Record 时，允许在 cancelled / policy_violation 历史 Session 之后创建新 Session，并写入 `restarts_session_id`；
- 验证 demand 没有 active run；
- 创建 Session 和 `draft.md`；
- 不自动调用 Codex。

`GET .../acceptance-records/:acceptance_id/change-intakes`：

- 返回该 Acceptance 当前可继续的 Change Intake Workbench aggregate；
- cancelled / policy_violation 历史 Session 不作为可继续会话返回，使用户可以显式重新启动并保留 `restarts_session_id`；
- 不创建 Session、不修改状态，也不执行任何项目命令；
- 没有可继续会话时返回稳定的 `change_intake_not_found`。

`POST .../analyze`：

- 要求必填澄清完整；
- 生成新的 proposal；
- 返回 `awaiting_route_confirmation` view；
- 无效输出进入 blocked，不写默认 proposal。

`POST .../confirm-route`：

- 要求精确 proposal id 和 subject hash；
- 用户必须能在确认前查看完整 materialization blueprint；
- 选择与推荐不同路线时要求 override reason；
- backlog / new demand 要求 current delivery disposition；
- 只记录确认并进入 `materializing`；
- 不在该请求里执行项目任务。

`POST .../materialize`：

- 幂等执行确认后的控制面写入；
- 使用 write intent 恢复文件 / SQLite 部分失败；
- 成功后写 final record 并返回 `completed` view；
- 不自动确认新合同或开始 Discovery 之外的后续动作。

`POST .../retry-materialization`：

- 只接受 `materialization_failed`；
- confirmation id、subject hash 和 output IDs 必须与原 intent 完全相同；
- 修复完整性问题后继续原 intent，不生成新 proposal 或新路线；
- 成功后进入 completed，仍失败则更新 failure reason 和 attempt count。

`POST .../pause`、`POST .../resume` 和 `POST .../cancel`：

- pause 只接受 `clarifying`、`assessing`、`awaiting_route_confirmation` 或 `blocked`；cancel 只接受这些状态及 `paused`；`materializing` 和 `materialization_failed` 均拒绝 pause / cancel；
- resume 只接受 `paused` 或 `blocked`，重新校验 policy、acceptance、snapshot、active run 和 context hash 后回到 `resume_status`；
- context 已变化时 resume 原子转到 `clarifying`，追加 `context_invalidated` interaction，废弃当前 proposal projection，用户更新澄清后重新分析；
- cancelled Session 不能 resume，只能通过 acceptance 入口显式创建带 restart link 的新 Session。

### 受控规划来源

现有 `ContractService` 不得为了 Change Intake 放宽“合同必须来自受控规划”的确认门槛。合同来源验证扩展为二选一：

```text
discovery origin
-> delivery plan 绑定 completed Discovery Session

change_intake_replacement origin
-> delivery plan 绑定 completed Change Intake Record
-> selected_route 为 implementation_correction，或 current_delivery_disposition 为 requires_correction
-> story / task / contract / snapshot / replaces ids 与 record output refs 完全一致
```

`change_intake_replacement` plan 只允许包含当前 Change Intake materialization 生成的 replacement task。不能把任意手工 task 或 contract 标记成该来源。ContractService 在确认前重新校验 record 文件 hash、proposal/context binding、原 snapshot current 状态和旧 task `change_requested` 状态。

replacement plan 的 content hash 由确认 proposal 中的 replacement story/task/contract blueprint 确定性计算。路线确认已经绑定该 proposal hash，因此 materialization 创建 plan 时不需要也不允许第二次推断规划内容。

## Materialization 事务

### 实现修正

创建：

- replacement delivery plan；
- replacement story；
- replacement task；
- assigned draft Loop Contract；
- final Change Intake Record。

保持：

- demand `change_requested`；
- old task `change_requested`；
- old contract `confirmed`；
- execution locked。

之后用户确认 replacement contract 时，`ContractService` 在一个事务中完成新旧合同和 demand/task 状态转换。该事务必须验证 replacement plan 来源为已完成且完整性有效的 Change Intake Record。

### 当前需求变更

创建：

- Change Discovery Session；
- 从 parent snapshot 复制的 Source of Truth draft；
- inherited / affected domain 状态；
- final Change Intake Record。

转换：

- demand `change_requested -> discovering`；
- 不立即 supersede current snapshot；
- 只有新 snapshot freeze 成 current 时，旧 snapshot以及该 demand 下所有绑定旧 snapshot、仍为 `draft` 或 `confirmed` 的合同才 superseded。

Materializer 通过新的内部边界 `DiscoveryService::prepare_from_change_intake` 创建 Session。该方法在 final record 尚未存在时，只接受不可变 confirmation、匹配的 prepared intent 和确定性 output IDs；它必须验证 selected blueprint、当前 Demand Discovery machine policy acknowledgement、当前中文 presentation acknowledgement、parent snapshot integrity、无 active Discovery / Run，并生成 parent-based draft projection。它不能调用现有的无条件空白 Session 初始化后再补数据。

文件安装成功后，Materializer 在同一个 SQLite `BEGIN IMMEDIATE` 事务中创建 Change Discovery Session、更新 demand、写入 final Change Intake Record，并把 intent 标记为 committed。因此不会要求“先有 completed record 才能创建 record 的输出对象”。事务提交之后，所有普通 Discovery 读取、交互和后续确认都必须重新校验 completed record 及其 hash；final record 未提交时，新 Session 对外不可见、不可继续。

新 snapshot freeze 为 current 时，同一事务将该 demand 下所有仍为 `draft` 或 `confirmed` 且绑定旧 snapshot 的合同标记为 `superseded`。历史 run、acceptance 和 evidence 继续引用原 contract id/hash，不被重写。

### Backlog / 新需求

创建目标 demand 草稿和 final record。若 `current_delivery_disposition = requires_correction`，同一 materialization 额外创建 replacement task / contract draft，但仍不自动确认合同。

若 `current_delivery_disposition = close_unaccepted`，不创建 replacement task。原 demand、task、acceptance 保持 `change_requested`，final record 负责表达该交付已经审计关闭但未被接受。

## 恢复和完整性

Materialization 使用 prepared / files_installed / committed / failed 意图模型。`POST .../materialize`、retry 和启动恢复都以持久化 lease 协调，而不是只依赖一个已经提交的 SQLite 事务。

领取规则：

- worker 生成随机 `owner_token`，在 `BEGIN IMMEDIATE` 中以 CAS 更新 intent：仅当 `owner_token IS NULL`、lease 已过期，或调用者已持有同一 token 时才领取；同时增加 `state_revision` 并写入 `lease_expires_at`；
- 所有后续 intent 状态更新都要求 `id + owner_token + state_revision` 匹配，否则当前 worker 立即停止，不进行文件清理；
- 文件安装期间 worker 周期性续租；租约未过期时其他 API 请求和启动恢复只返回 `202 materialization_in_progress`，不能写文件或清理路径；
- 进程崩溃后，只有 lease 过期的新 worker 可以接管。接管前先按 expected hashes 审计 owned paths，再决定继续或进入 failed；
- 同一 Session 的不同 confirmation / subject 永远返回 `409 materialization_conflict`。相同 subject 的重复请求返回当前状态或 completed record。

确定性顺序如下：

1. `prepared`：持有 lease 的 worker 在事务中校验 confirmation、selected blueprint、context、policy、旧对象状态和路径所有权，生成 deterministic output IDs、expected rows、最终文件字节及 hash，然后提交 intent；此时不创建最终业务 rows；
2. 文件安装：持有 lease 的 worker 只向 `owned_paths_json` 中的路径写同目录临时文件，通过 fsync 和 atomic rename 安装；所有预期文件均匹配后，以 CAS 把 intent 更新为 `files_installed` 并保存 hash；
3. 数据提交：持有 lease 的 worker在新的 `BEGIN IMMEDIATE` 事务中以 CAS 重新校验 confirmation、intent revision 与文件 hash，创建全部控制面 rows、状态转换、final record row，并把 intent 标记为 `committed`、清空 lease；这些写入必须一次提交；
4. 提交后返回 completed 聚合视图。committed intent 可保留作恢复凭据，不依赖立即删除。

路径所有权固定如下：

- Change Intake 自身只拥有 `.ai-dev/change-intake/<demand-id>/<intake-id>/` 下的 `draft.md`、临时文件和 `record.md`；
- replacement plan/story/task/contract projection 和 backlog/new demand 草稿只拥有由 prepared intent 中 deterministic IDs 推导出的新路径；
- current-demand-change 只拥有新 Discovery Session 的 draft projection 路径，不拥有 parent snapshot 或任何历史 snapshot 路径；
- intent 永远不拥有旧 acceptance、run、evidence、contract、snapshot 或用户已有文件，因此恢复不能删除或覆盖它们。

启动和重试协调规则：

- `prepared` 且没有已安装文件：持有有效 lease 才能继续安装；若只有部分 intent-owned 文件，逐个校验，匹配则补齐，hash 不匹配则以 CAS 进入 `failed` integrity blocker；
- `files_installed` 且业务 rows 不存在：校验全部文件后执行数据提交；
- 业务 rows 和 final record 已完整提交，但 intent 仍为 `prepared` 或 `files_installed`：只有当 IDs、row 内容、output refs、record hash 与 expected state 完全一致时，补标 `committed`；任何差异进入 `failed`；
- intent 为 `committed`：校验并幂等返回现有 completed record，不重复创建对象；
- intent 为 `failed`：Session 同步进入 `materialization_failed`，清空 lease，不自动改变路线或 blueprint。显式 retry 先领取新 lease，再以 CAS 将同一 intent `failed -> prepared`、增加 attempt count 和 revision，并复用原 output IDs；只有该 lease owner 能清理尚未提交且属于 intent 的临时文件或新路径，绝不删除已提交 rows 或历史对象；
- final record 已提交但文件缺失或 hash 不匹配时进入 integrity blocker，禁止合同确认、Discovery 继续和 task run；
- final record 的 `output_refs_json` 必须与实际 materialized rows 一致，所有 rows 必须与 confirmation 的 `selected_blueprint_json` 和 `subject_hash` 一致；
- 任何恢复都不能重写旧 acceptance、run 或 evidence。

## Workbench UI

### 主壳层基线

`prototypes/demand-discovery-workbench.html` 记录的最初三栏工程工作台是 MVP 的主界面和视觉基线，不由 Change Intake 原型替换：

- 左侧继续承载项目、需求和当前循环导航；
- 中心区域根据当前工作流切换 Demand Discovery、Task Run、Evidence / Acceptance 或 Change Intake 详情；
- 右侧 Inspector 始终承载当前上下文、门禁、差异和审计信息；
- 顶栏、导航密度、颜色、边框、按钮和信息层级延续该原型，保持接近 Codex app 的工程看板感。

`.superpowers/brainstorm/.../change-intake-workbench-v2-zh.html` 只记录 Change Intake 中心详情视图的内容结构和交互，不是新的首页、项目壳层或独立产品。真实实现必须把该详情嵌入现有 `AppShell`，不能复制第二套 sidebar、topbar 或全局导航。

### 入口

`change_requested` Acceptance Record 下显示：

- “启动变更受理”；
- Change Intake machine policy + 中文 presentation 双确认门禁；
- 已存在 Session 时显示“继续变更受理”。

点击后在同一 Workbench 内部导航到当前 demand 的 Change Intake 详情。返回验收、切换 demand 或切换项目时保留主壳层，不打开新窗口，也不丢失当前 Session 状态。

### 主工作区

沿用主壳层。Change Intake 只替换中心工作区内容，固定显示七阶段、原始变更请求、当前问题、AI 建议、影响评估和用户确认；左侧项目 / 需求导航与其他工作流保持一致。

路线卡：

- 实现修正；
- 当前需求变更；
- 转入待办；
- 新建需求。

AI 推荐路线有明确“推荐”标记，但不能预先完成用户确认。Backlog / 新需求被选中时，额外显示当前交付处理选择。

### Inspector

固定 tabs：

- 准备度；
- 前后差异；
- 审计。

准备度显示固定问题、六个影响领域、proposal 完整性和确认锁。差异页显示保留项、变更项和未来对象。审计页显示 policy、acceptance、run、task、contract、snapshot 和 record 绑定。

### 中文规则

- 所有现有和新增 Workbench 页面中的产品文案使用中文，包括项目注册、策略确认、需求发现、Source of Truth、合同、运行、证据、验收、知识候选和 Change Intake；
- 状态值映射为中文，不直接展示 snake_case；
- 策略 ID、记录 ID、hash、文件路径保留原值；
- 代码、命令、路径、ID、hash、用户原文和原始 CLI / test output 不翻译；
- 产品生成的 Markdown 标题、说明、审计摘要和面向用户的模型输出必须使用中文；
- 内部 Codex system prompt 和 JSON schema 可以使用英文，但 prompt 必须要求所有 user-facing structured fields 返回中文；
- 后端错误先转换成稳定错误码，前端显示中文消息。

实现采用集中式中文文案和状态映射模块，避免在组件中重复散落同义字符串，但不引入第三方国际化依赖。普通产品文案可以由前端映射；所有“用户正在授权什么”的策略 sections 必须来自后端校验的版本化 `PolicyPresentation`，并显示 presentation version/hash。现有已发布 machine policy 文件保持字节不变；新增 Change Intake Markdown 合同为中文，并由 JSON 中的 `human_contract_hash` 绑定。任何策略确认内容变化都必须产生新的 presentation version/hash 并重新确认。

### 响应式

- 桌面保持项目导航、主工作区、Inspector 三栏；
- 窄屏先显示主工作区，再显示 Inspector；
- 阶段条可横向滚动；
- 路线卡在窄屏改为单列；
- 用户确认按钮不使用 fixed overlay，避免遮挡内容；
- 长 hash 和路径必须换行，不造成横向溢出。

## 第一条 Vertical Slice

使用 deterministic fake Codex advisor 和 backend-only replacement task：

```text
seed passed run + change_requested acceptance
-> acknowledge system.change-intake@1
-> start Change Intake
-> answer fixed clarification fields
-> advisor recommends implementation_correction
-> backend validates six impact domains
-> user confirms route
-> materializer creates replacement plan + story + task + draft contract + immutable record
-> reload Workbench from SQLite and .ai-dev projections
-> user confirms replacement contract
-> old contract becomes superseded
-> new task becomes ready and demand becomes planned
-> start existing guarded task loop
-> new run passes and returns to Acceptance
```

该 smoke 必须证明：

- 旧 acceptance、run 和 evidence 未变化；
- 新 task 明确引用 `replaces_task_id`；
- 新 story 明确引用 `replaces_story_id`；
- 新 contract 明确引用 `replaces_contract_id`；
- 新 replacement delivery plan 明确引用已完成 Change Intake；
- 未确认新合同时 run API 拒绝执行；
- 新合同确认事务原子更新新旧状态；
- Change Intake record 和 SQLite 聚合视图重启后仍一致；
- Change Intake 不直接执行项目命令。

另加两个独立 smoke：

```text
current_demand_change
-> 新 Change Discovery Session 和 parent-based draft
-> 没有自动 freeze / plan / run

backlog or new_demand + close_unaccepted
-> 只创建关联草稿
-> 原 acceptance 仍是 change_requested
-> 没有 task、contract、Discovery 或 run 被创建
```

## 测试策略

### 后端

- packaged policy hash 和 runtime constants；
- versioned zh-CN PolicyPresentation hash、双 acknowledgement 和 stale presentation gate；
- migration、唯一索引和 replacement foreign keys；
- acceptance-only 入口和 active intake 锁；
- clarification completeness；
- context hash stale detection；
- advisor JSON schema 和六领域覆盖；
- 四类路线约束；
- user override reason；
- current delivery disposition；
- materialization 幂等、并发和 crash recovery；
- materialization lease claim/renew/expiry takeover、CAS revision 和 exclusive cleanup；
- replacement contract confirmation 原子状态转换；
- snapshot supersession，以及同一 demand 下所有绑定旧 snapshot 的 draft / confirmed contract supersession；
- backlog / new demand 无自动 Discovery / run；
- immutable record integrity；
- startup reconciliation。

### 前端

- machine policy + 中文 presentation acknowledgement 双门禁；
- 策略授权 sections 只渲染后端返回的已哈希 presentation，不使用可漂移的本地副本；
- 七阶段和中文状态；
- 必填问题未完成时禁用分析；
- AI 推荐与用户选择分离；
- 覆盖 AI 推荐时必须填写理由；
- backlog / new demand 显示 current delivery disposition；
- 未确认路线时不调用 materialize；
- completed record reload 后不可编辑；
- demand 切换时清理 stale proposal / request；
- 1440px / 390px 无横向溢出；
- 主工作区在移动 DOM 顺序中位于 Inspector 前。

### 安全

- advisor 无 product workspace 写权限；
- advisor 不继承 secret 环境；
- project command API 在 active intake 和 unconfirmed replacement contract 下拒绝；
- tampered proposal / context / record hash fail closed；
- wrong Origin、missing token 和 conflicting confirmation 被拒绝。
- 并发 materialize / retry / startup recovery 只有一个 lease owner 能写或清理 owned paths；
- lease 过期接管和 stale state revision 必须 fail closed；

## 范围外

- 执行期随时新增想法的 Change Intake 入口；
- 自动合并多个 change requests；
- 自动确认 replacement contract；
- 自动接受原交付；
- 自动开始 backlog / new demand Discovery；
- 多用户协作、审批流和评论；
- CI/CD、发布、远程执行；
- Claude Code adapter；
- 行级 diff 评论；
- 通用工作流 DSL；
- UI 任务真实浏览器验证实现。

UI 任务真实浏览器验证仍是另一个独立 follow-on 工作包，不与本设计合并。

## 计划中的模块

Backend：

```text
apps/workbench-api/src/
  policies/change_intake.rs
  domain/change_intake.rs
  db/repositories/change_intake.rs
  agent/change_intake_advisor.rs
  agent/codex_change_intake.rs
  services/change_intake_service.rs
  services/change_intake_materializer.rs
  ai_dev_fs/change_intake.rs
  routes/change_intake.rs
```

Frontend：

```text
apps/workbench-web/src/features/change-intake/
  ChangeIntakeWorkspace.tsx
  ChangeIntakeStageStrip.tsx
  ChangeRequestContext.tsx
  ChangeClarificationForm.tsx
  ChangeRouteSelector.tsx
  ChangeImpactMatrix.tsx
  ChangeRouteConfirmation.tsx
  ChangeIntakeRecordView.tsx
  useChangeIntake.ts

apps/workbench-web/src/localization/
  zh-CN.ts
  statusLabels.ts
```

现有 `AppShell`、`ProjectSidebar`、`InspectorPanel`、API client、policy registry、ContractService、DiscoveryService 和 startup reconciliation 只在连接该垂直切片所需的位置扩展。Change Intake 组件只提供中心详情与 Inspector section，不拥有顶栏或 sidebar。
