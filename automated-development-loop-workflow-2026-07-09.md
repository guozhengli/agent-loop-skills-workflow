# 自动化开发 Loop + Skills 工作流蓝图

日期：2026-07-09  
定位：基于当前 X 热门讨论和 GitHub 高 star 项目，整理一套“前期人机共创确认，后期 task 级自动开发直到验收通过”的工作流。

## 这套方案是不是来自某个 GitHub？

不是照搬某一个项目。它是一个组合式方案，依据来自这些当前热门项目：

| 用途 | 项目 | 依据 |
|---|---|---|
| 开发生命周期 skills | https://github.com/addyosmani/agent-skills | `/spec → /plan → /build → /test → /review → /ship`，强调 spec before code、small atomic tasks、tests are proof |
| 文件状态持久化 | https://github.com/OthmanAdi/planning-with-files | 用 `task_plan.md`、`findings.md`、`progress.md` 让长任务跨上下文、跨崩溃继续，并带 completion gate |
| 外部自动循环 | https://github.com/frankbria/ralph-claude-code | Claude Code 的 autonomous development loop，带 intelligent exit detection、rate limiting、PRD import、backup、stats |
| Loop 工程脚手架 | https://github.com/cobusgreyling/loop-engineering | `loop-init` 脚手架、skills/state/budget 文件、Loop Ready score、Codex/Claude/OpenCode patterns |
| 工程判断规则 | https://github.com/ciembor/agent-rules-books | 把 Clean Code、Refactoring、DDD、Clean Architecture、DDIA 等转成 AGENTS.md rules / skills |
| UI/设计 skills | https://github.com/MengTo/Skills | 设计/前端向 Agent Skills，可辅助 UI 设计、页面捕获、交互 prompt |
| 安全边界提醒 | https://github.com/Metnew/write-ups/tree/main/claude-code-worktree-sandbox-escape | worktree 自动化并不等于安全隔离，需要 sandbox 和权限边界 |

所以，我建议的是：

```text
addyosmani/agent-skills 的生命周期
+ planning-with-files 的状态持久化
+ ralph-claude-code 或 /goal 的外层循环
+ loop-engineering 的脚手架/预算/审计
+ task-specific skills
+ 独立 verifier/reviewer
```

## 总体流程

这类自动化开发不要一开始就让 agent 写代码。正确顺序应该是：

```text
人机共创阶段
  需求访谈 -> PRD -> 架构 -> 项目设计 -> UI/UX -> 测试计划 -> 人类确认冻结

自动开发阶段
  拆 task -> 每个 task 独立 loop -> 实现 -> 验证 -> 审查 -> 集成 -> 通过才完成
```

## 阶段 1：人机共创，不自动开发

目标：把“想法”变成可执行、可验证、无歧义的开发合同。

建议产物：

| 文件 | 内容 |
|---|---|
| `docs/product/PRD.md` | 用户、场景、功能、边界、非目标、验收标准 |
| `docs/product/USER_FLOWS.md` | 核心用户路径、异常路径、状态流 |
| `docs/architecture/ARCHITECTURE.md` | 技术栈、模块边界、数据流、API、权限、部署 |
| `docs/design/UI_SPEC.md` | 页面结构、组件、交互、响应式、设计约束 |
| `docs/testing/TEST_PLAN.md` | 单测、集成测试、E2E、性能、可访问性、回归测试 |
| `docs/acceptance/ACCEPTANCE.md` | 全项目验收标准，必须可测试 |

适合使用的 skills：

- `interview-me` / `spec-driven-development`：反复追问需求。
- `api-and-interface-design`：API、数据模型、接口边界。
- `frontend-ui-engineering` / `MengTo/Skills`：UI 设计、交互、页面结构。
- `agent-rules-books`：用经典工程规则约束架构质量。

此阶段的结束条件：

```text
人类明确确认：
1. PRD 已定稿
2. 架构已定稿
3. UI/UX 方向已定稿
4. 测试和验收标准已定稿
5. 可以进入自动开发
```

没有这个确认，不进入自动 loop。

## 阶段 2：拆成多个 Task

每个 task 都应该是一个小闭环，而不是一句“实现登录页”。

建议任务格式：

```md
# TASK-001: 用户登录表单

## 背景
来自 PRD 的哪个章节。

## 范围
- 包含什么
- 不包含什么

## 依赖
- API
- 组件
- 数据结构

## 实现要求
- 具体行为
- UI 状态
- 错误处理

## 验收标准
- 用户能完成什么
- 边界情况是什么
- 必须符合哪些 PRD/UI/架构约束

## 验证命令
- npm test
- npm run typecheck
- npm run e2e -- login

## 集成测试
- 和 auth API 打通
- 和 session 状态打通
- 页面刷新后状态正确

## 完成定义
只有验收标准和集成测试全部通过，才算完成。
```

推荐用 `planning-with-files` 保存：

```text
task_plan.md
progress.md
findings.md
decisions.md
evidence.md
```

## 阶段 3：每个 Task 的 Loop 工程

每个 task 都跑同一个自动循环：

```text
读取 task 合同
  -> 检查 PRD / 架构 / UI / 测试计划
  -> 计划本轮改动
  -> 实现最小切片
  -> 运行验证命令
  -> 运行集成测试
  -> 记录 evidence
  -> 独立 reviewer 检查
  -> 不通过则继续 loop
  -> 通过则标记 task done
```

核心原则：

```text
agent 说完成 ≠ 完成
验收标准 + 集成测试 + reviewer 通过 = 完成
```

建议 loop 栈：

| 层 | 工具/项目 |
|---|---|
| 外层循环 | `frankbria/ralph-claude-code` 或 `/goal` |
| 状态持久化 | `planning-with-files` |
| 生命周期 skills | `addyosmani/agent-skills` |
| loop 脚手架/审计 | `cobusgreyling/loop-engineering` |
| 工程规则 | `agent-rules-books` |
| UI 任务 | `MengTo/Skills` 或前端验证 skill |
| 验证 | TDD、integration-test、code-review、browser QA、webperf |

## 推荐的目录结构

```text
project/
  docs/
    product/
      PRD.md
      USER_FLOWS.md
    architecture/
      ARCHITECTURE.md
      API_SPEC.md
      DATA_MODEL.md
    design/
      UI_SPEC.md
      COMPONENTS.md
    testing/
      TEST_PLAN.md
    acceptance/
      ACCEPTANCE.md

  tasks/
    TASK-001-login-form.md
    TASK-002-auth-api.md
    TASK-003-session-state.md

  loop/
    task_plan.md
    progress.md
    findings.md
    decisions.md
    evidence.md
    run-log.md

  skills/
    prd-interview/
    architecture-review/
    frontend-verify/
    integration-test-gate/
    code-review/
```

## 每个 Task 的成功标准

一个 task 只有同时满足这些条件才算成功：

```text
1. 符合 PRD 中对应章节
2. 符合架构设计和模块边界
3. 符合 UI_SPEC / 交互设计
4. 单元测试通过
5. 集成测试通过
6. E2E 或浏览器验证通过，若涉及 UI
7. 没有新增 lint/typecheck 错误
8. reviewer/checker 通过
9. evidence.md 记录了验证证据
10. 人类定义的 acceptance criteria 全部满足
```

## 更适合你的组合

按你描述的目标，我建议不要用“大量 skills 自动乱跑”，而用下面这个组合：

```text
前期：
  addyosmani/agent-skills: interview/spec/plan 类 skills
  MengTo/Skills: UI/前端设计辅助
  agent-rules-books: 架构和工程规则约束

中期：
  planning-with-files: 保存 PRD、计划、进度、发现、证据
  addyosmani/agent-skills: /plan 拆 atomic tasks

后期：
  frankbria/ralph-claude-code: 每个 task 自动 loop
  task-specific skills: 按任务加载
  integration-test-gate skill: 集成测试不过不允许完成
  code-review/reviewer skill: 独立审查
  loop-engineering: 审计、预算、脚手架、状态检查
```

## 具体运行策略

### 人类确认前

```text
只允许问问题、整理文档、产出原型/方案。
禁止写生产代码。
禁止自动拆 task 执行。
```

### 人类确认后

```text
1. 冻结 PRD / ARCHITECTURE / UI_SPEC / TEST_PLAN
2. 生成 tasks/TASK-*.md
3. 每个 task 开独立 worktree 或分支
4. 每个 task 启动 loop
5. loop 每轮必须更新 progress/findings/evidence
6. 集成测试不过继续 loop
7. reviewer 不过继续 loop
8. 全部 task 通过后跑全量集成测试
9. 最后再进入 ship/release gate
```

## 风险边界

- `worktree` 适合并行隔离，但不是安全沙盒。
- 自动 loop 必须有 turn/token/time cap。
- 必须有 no-progress detector，避免原地空转。
- 必须有人工停止点：需求变更、架构冲突、测试无法表达、权限/安全风险。
- task 越大，自动完成概率越低；应该拆成 0.5-2 小时级别的开发切片。

## 最短答案

如果只选一套，选：

```text
addyosmani/agent-skills
+ OthmanAdi/planning-with-files
+ frankbria/ralph-claude-code
+ cobusgreyling/loop-engineering
+ ciembor/agent-rules-books
+ 项目自己的 integration-test-gate skill
```

其中最关键的是最后一个：**你需要为自己的项目写一个 `integration-test-gate` skill**，把“符合之前商讨的 PRD/架构/UI，并且集成测试通过才算成功”编码进去。热门项目提供框架，但最终验收规则必须来自你的项目。
