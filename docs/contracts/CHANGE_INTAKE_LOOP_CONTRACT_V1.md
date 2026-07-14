# 变更受理循环合同 v1

日期：2026-07-14

## 合同身份

```text
策略 ID：system.change-intake
版本：1.0.0
产品简称：system.change-intake@1
循环类型：change_intake
权限：planning_read + planning_write
项目执行：禁止
```

这是产品内置且不可弱化的变更受理循环合同。机器执行定义位于 `CHANGE_INTAKE_LOOP_CONTRACT_V1.json`。系统会对该 JSON 的规范化内容和本 Markdown 的精确字节分别计算哈希，并将两者绑定到策略注册、确认记录和变更受理会话。

## 目标

本循环只处理已经由验收循环记录为 `change_requested` 的交付。它先收集完整变更意图，再只读评估六个固定影响领域，向用户展示四条固定路线及其后续对象蓝图，最后仅按用户明确确认的路线生成控制面对象并写入不可变记录。

本循环是规划循环，不得修改产品文件、执行项目命令、启动任务或代替用户确认任何决定。

## 固定阶段

循环必须依次经过七个阶段：

1. 加载上下文（`load_context`）；
2. 澄清意图（`clarify_intent`）；
3. 评估影响（`assess_impact`）；
4. 推荐路线（`recommend_route`）；
5. 用户确认（`user_confirmation`）；
6. 生成后续对象（`materialize`）；
7. 固化记录（`finalize_record`）。

## 固定输入

- 精确的机器策略 ID、版本和内容哈希；
- 精确的中文展示 locale、版本、哈希及确认记录；
- 决定为 `change_requested` 的验收记录；
- 验收绑定的项目、需求、任务、运行、合同和 Source of Truth snapshot；
- change summary、reviewer summary 和 evidence manifest 引用；
- 用户提供的变更原因、处理时机、期望范围、期望结果、成功标准和不能改变的保留项；
- 当前需求状态和 execution slot 状态。

## 固定问题

进入路线分析前，用户必须回答：

1. 为什么需要变更；
2. 何时需要处理；
3. 用户认为变化涉及什么范围；
4. 期望结果是什么；
5. 成功标准是什么；
6. 是否存在不能改变的保留项。

缺少任何必填答案时，不得生成可确认 proposal。

## 固定路线

只能推荐和确认以下路线：

- `implementation_correction`：实现修正；
- `current_demand_change`：当前需求发生实质变化；
- `backlog`：转入待办；
- `new_demand`：拆分为新需求。

模型只能推荐路线，不能确认路线。用户选择与推荐不同时必须提供覆盖理由。选择 `backlog` 或 `new_demand` 时，还必须明确当前交付是 `requires_correction` 还是 `close_unaccepted`。

## 固定影响领域

每个 proposal 必须完整覆盖：requirements、architecture、UI、testing、permissions 和 decision boundary。每个领域只能分类为：

```text
preserved
implementation_gap
material_change
not_applicable_with_reason
```

使用 `not_applicable_with_reason` 时必须提供非空理由。

## 必须确认的事项

- 精确机器策略确认；
- 精确中文策略展示确认；
- 六个固定问题已经完整回答；
- 用户明确选择路线；
- 选择与推荐不同时的覆盖理由；
- `backlog` 或 `new_demand` 路线下当前交付的处理方式。

## 允许操作

循环仅可：

- 读取脱敏后的历史控制面上下文；
- 记录机器策略和中文展示确认；
- 记录用户澄清交互；
- 调用只读 Change Intake advisor；
- 写入 proposal 和 readiness 状态；
- 记录用户路线确认；
- 在确认后确定性创建路线允许的控制面对象；
- 写入 Change Intake draft 和不可变最终记录；
- 记录 materialization recovery intent。

## 禁止操作

循环不得：

- 修改产品文件；
- 执行项目命令；
- 启动任务运行；
- 修改旧 acceptance、run、evidence、task、contract 或其他历史控制面记录；
- 在路线确认前创建任务、合同、snapshot、Discovery Session 或新 demand；
- 代表用户确认路线、snapshot、delivery plan 或 Task Loop Contract；
- 读取 secrets 或 `.env`；
- 根据 `backlog` 或 `new_demand` 分类推断原交付已接受；
- 在 advisor 不可用或输出无效时自动选择默认路线。

## 成功规则

仅当以下条件全部成立时，循环才成功：

- 必填澄清内容完整；
- proposal 覆盖全部六个影响领域；
- proposal 绑定的 context hash 当前有效；
- 用户明确确认 selected route；
- 路线覆盖时的 override reason 符合要求；
- `backlog` 或 `new_demand` 的 current delivery disposition 已确认；
- materialization 结果符合所选路线约束；
- 不可变 Change Intake Record 已写入并通过哈希校验。

## 停止和失败规则

遇到以下情况必须停止并等待用户或安全恢复：

- advisor 不可用或输出 schema 无效；
- 关键上下文缺失或哈希不一致；
- 当前 demand 存在 active run；
- proposal 仍有未回答问题；
- 用户选择与 proposal 不兼容的路线；
- materialization 需要扩大权限或改变未确认的产品决定；
- 文件投影或 SQLite 写入无法安全完成。

暂停、阻断或失败时，必须保留 draft、interaction history 和具体原因，不得静默丢弃用户已经回答的信息。

## 违规规则

若循环尝试修改产品文件、执行项目命令、启动任务、改写历史记录、在确认前 materialize、推断用户确认、读取 secret 或 `.env`、推断原交付已接受，或在无效 advisor 输出上选择默认路线，系统必须立即阻止操作，保留现有历史和草稿，并记录策略违规原因。

## 必需输出

- 可恢复的 Change Intake draft；
- 绑定精确策略、中文展示、上下文、proposal、用户确认和 materialization 结果的不可变 Change Intake Record。
