# Change Intake Workbench 验证记录

日期：2026-07-14

结论：通过 Task 15 验证，原始三栏 Workbench 继续作为 UI 基线。

## 验证范围

本次验证覆盖从一个已经产生证据的 Codex-backed 任务，到用户请求变更、完成 Change Intake、生成替代任务合同并重新获得执行权限的最小闭环。

固定约束保持不变：

- 个人本地单用户使用；
- 一个项目同一时间只有一个 active demand 执行；
- 没有用户确认的 Loop Contract 不允许自动执行；
- Change Intake 只能分析和生成控制面对象，不能运行项目命令；
- AI 不得代替用户确认路线、确认合同或接受结果；
- 暂不包含 CI/CD、K8s/VM、多用户 SaaS、移动端原生应用和行级 diff 评论。

## 自动化验证

后端在 `apps/workbench-api` 执行：

```bash
cargo fmt --all
cargo fmt --check
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

结果：全部通过，包括 Change Intake 替代闭环、运行恢复、执行锁、合同绑定、证据完整性和 smoke example。

前端在 `apps/workbench-web` 执行：

```bash
npm test
npm run typecheck
npm run build
```

结果：15 个测试文件、120 个测试全部通过；TypeScript 类型检查通过；Vite 生产构建通过。

## 真实浏览器闭环

使用本地 Axum smoke API 与 Vite 页面验证了以下顺序：

```text
确认原任务合同
-> 运行边界明确的 Codex-backed 任务
-> 生成验证、审查和完成证据
-> 用户确认验收策略
-> 用户请求变更并填写原因
-> 用户确认 Change Intake 策略
-> 回答六个固定边界问题
-> AI 推荐“实现修正”并展示六类影响
-> 用户确认路线
-> 显式生成替代任务、合同草稿和不可变记录
-> 查看新合同
-> 新合同未确认时运行按钮禁用
-> 用户确认新合同
-> 新任务运行按钮解锁
```

本轮没有执行替代任务，因为 Task 15 的验收目标是证明重新进入受控任务循环，而不是重复验证同一个 fake-backed 执行器。

同时单独启动并验证了 `accept` 和 `change-requested` 两个 smoke 场景。运行时写入令牌只在本地临时会话中使用，没有写入文档、fixture 或 Git。

## 关键回归验证

新合同确认后，旧合同状态从 `confirmed` 变为 `superseded`。生命周期状态变化不应改变旧合同的历史内容身份，因此当前实现对历史合同哈希按已确认内容计算。

浏览器和 API 回归验证均确认：

- 旧任务显示“已替代”；
- 旧运行仍显示“已通过”和“可以验收”；
- completion evidence integrity 为有效；
- acceptance integrity 为有效；
- 各产物继续显示“完整有效”；
- current binding 为 false，准确表示它不再是当前执行合同；
- 旧验收记录、运行事件和证据文件没有被改写。

## UI 基线核对

桌面端：

- 仍然只有一套顶栏、一个项目/需求侧栏、一个中间工作区和一个右侧检查器；
- Change Intake 没有创建第二套应用外壳；
- 产品标签、状态、合同边界、验证摘要和固定证据术语使用中文；
- 命令、路径、ID、哈希和原始审计产物保持原文，便于技术审计；
- 默认桌面视口和 1440px 验证均没有页面级横向溢出；
- Change Intake 的“准备度、前后差异、审计”三个检查器标签均可切换。

390px 窄屏：

- 项目侧栏隐藏；
- 中间工作区排在检查器之前；
- Change Intake 阶段条横向滚动；
- 页面无整体横向溢出；
- 记录、按钮和正文保持可读。

页面控制台检查结果为空，没有产品运行时 error 或 warning。

## 截图证据

截图保存在本地忽略目录 `.artifacts/change-intake-ui-verification/`：

- `desktop-discovery-1440.png`
- `desktop-change-intake-clarification-1440.png`
- `desktop-change-intake-route-1440.png`
- `desktop-change-intake-record-1440.png`
- `desktop-replacement-contract-1440.png`
- `desktop-historical-evidence-valid-1440.png`
- `mobile-discovery-390-fixed.png`
- `mobile-change-intake-record-390.png`

## 仍在范围外

- 通用 UI 任务浏览器验证执行器仍未实现；当前真实 slice 使用浏览器人工/自动交互验收 Workbench 自身。
- 原始机器产物不会被翻译后覆盖，界面只翻译固定展示术语。
- 最终无障碍审计、完整键盘导航、行级 diff 评论和多用户协作仍按 MVP 约束暂缓。

## 最终判断

当前实现符合 agentic AI 方向：前期由固定问题和用户确认建立清晰边界，执行期允许 AI 在合同内自主决策，只有越界、不确定性或失败阈值触发用户介入。Change Intake 不会把用户的“请求变更”直接变成自动执行，而是重新生成一个必须由用户确认的新任务合同，因此没有绕过原有控制面。
