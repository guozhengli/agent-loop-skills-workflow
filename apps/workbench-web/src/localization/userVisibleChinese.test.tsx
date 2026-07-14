/// <reference types="vite/client" />

import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { Demand, Project } from "../api/client";
import { ProjectSidebar } from "../layout/ProjectSidebar";

const project: Project = {
  id: "project_1",
  name: "Agent Loop Workbench",
  root_path: "/workspace/agent-loop",
  ai_dev_path: "/workspace/agent-loop/.ai-dev",
  status: "active"
};

const demand: Demand = {
  id: "demand_1",
  project_id: project.id,
  title: "自动开发循环",
  raw_text: "保持边界内自主执行",
  status: "discovering",
  is_current: false
};

describe("原始三栏 Workbench 中文界面", () => {
  it("左侧项目与需求导航只展示中文产品文案和中文状态", () => {
    const { container } = render(
      <ProjectSidebar
        projects={[project]}
        selectedProjectId={project.id}
        demands={[demand]}
        selectedDemandId={demand.id}
        onSelectProject={vi.fn()}
        onSelectDemand={vi.fn()}
        onCreateProject={vi.fn()}
        executionAuthority={{
          state: "locked",
          topbarLabel: "仅限规划",
          sidebarLabel: "执行已锁定",
          detail: "需要已确认的任务循环合同"
        }}
      />
    );

    expect(screen.getByText("项目")).toBeInTheDocument();
    expect(screen.getByText("需求")).toBeInTheDocument();
    expect(screen.getByText("需求澄清中")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "创建项目" })).toBeInTheDocument();
    expect(container.querySelectorAll(".project-sidebar")).toHaveLength(1);
    expect(container.textContent).not.toMatch(/Projects|Demands|Execution slot|No executing demand/);
  });

  it("界面组件不再包含已知英文产品文案", () => {
    const sources = import.meta.glob([
      "../layout/*.tsx",
      "../features/**/*.tsx",
      "../features/**/*.ts",
      "!../layout/*.test.tsx",
      "!../features/**/*.test.tsx",
      "!../features/**/*.test.ts"
    ], {
      eager: true,
      query: "?raw",
      import: "default"
    }) as Record<string, string>;
    const copy = "Projects|Demands|Execution slot|No executing demand|Register local project|Confirm Demand Discovery policy|Describe the demand|Source and evidence|Binding integrity|Run passed|Acceptance locked|Knowledge candidate|Run and evidence snapshots did not converge|Task execution request failed|Run event stream response had no readable body|Run event stream failed";
    const visibleEnglish = new RegExp(`(?:["'](?:${copy})["']|>\\s*(?:${copy})\\s*<)`);

    for (const [path, source] of Object.entries(sources)) {
      expect(source, path).not.toMatch(visibleEnglish);
    }
  });
});
