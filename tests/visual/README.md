<!-- @author kongweiguang -->
# kode 视觉基线（P3）

本目录提供可重复的视觉基线工具：脚本生成确定性的样例工程，隔离启动 kode，依次截取 14 个固定场景的深色/浅色截图（共 28 张），并输出与真实 IDEA 参考图并排的 `report.html`。

所有生成物（样例工程、隔离配置、截图、报告）都写到临时目录或 `-OutDir`，**不提交任何截图或报告到仓库**。

## 目录内容

| 文件 | 用途 |
| --- | --- |
| `capture.ps1` | 主入口：生成样例、启动 kode、执行 14 个场景、校验界面、截图、可选对比、生成 `report.html` / `manifest.json` / `compare.json` |
| `generate-sample.ps1` | 生成确定性样例工作区（30 条固定提交 + 1 个合并的 Git 仓库）和 0 提交空 Git 仓库 |
| `KodeVisualNative.cs` | 窗口级 Win32 / DPI / 不抢焦点启动 / BGRA 像素统计辅助 |
| `sample/VisualSampleVo.java` | Java 样例（包、可折叠 import、Javadoc、注解、类、字段、数字字面量、方法） |
| `sample/visual_baseline.rs` | Rust 样例（字符串、宏、类型、函数、注释、中文、Emoji） |
| `sample/visual-notes.md` | 被脚本修改以形成“已修改”Git 状态的模板 |

## 快速开始

在本 worktree 根目录（`code/.wt-kode-P3`）执行：

```powershell
# 该 worktree 可能没有 target/release/kode.exe，显式传入已有 release 二进制
pwsh tests/visual/capture.ps1 `
  -Exe c:\kong\personal-projects\kpui\code\kode\target\release\kode.exe `
  -OutDir "$env:TEMP\kode-visual-run1"
```

默认行为：
- 渲染后端：`gpu`（可传 `-Renderer cpu` 做 CPU 后端基线）
- 主题：`Kode Dark`（`kode-dark`）与 `Kode Light`（`kode-light`），各 14 个场景，共 28 张 PNG
- 窗口：固定 **1280×820 逻辑像素**；实际截图物理尺寸随系统 DPI 缩放。本机 DPI 144（150%），因此截图为 **1920×1230**。DPI 与逻辑/物理尺寸写入 `manifest.json` 和 `report.html` 头部
- 样例工作区默认固定在 `$env:TEMP\kode-visual-sample`、`$env:TEMP\kode-visual-empty-git`（路径出现在界面文字和终端提示符中，固定路径保证两次运行画面一致；可用 `-WorkspaceRoot` / `-EmptyGitRoot` 覆盖）
- 输出默认在 `$env:TEMP\kode-visual-<时间戳>`，其中：
  - `shots/<scene>.<theme>.png`（28 张）
  - `refs/`（从 `-RefsDir` 复制到的 IDEA 参考图，默认 `c:\kong\personal-projects\kpui\.updeng\docs\design\refs`）
  - `report.html`（左右并排对照报告）
  - `manifest.json`（二进制哈希、Git 版本、窗口/DPI、每场景校验结果、注意事项）
  - `compare.json`（仅传 `-CompareDir` 时生成）

### 常用参数

| 参数 | 说明 |
| --- | --- |
| `-Exe <path>` | kode release 二进制。省略时使用本 worktree `target/release/kode.exe`（不存在则报错提示显式传入） |
| `-OutDir <path>` | 输出目录；默认 `$env:TEMP\kode-visual-<timestamp>` |
| `-Renderer gpu\|cpu` | 渲染后端，默认 `gpu` |
| `-OnlyScene <name[,name...]>` | 只截取指定场景（调试/失败定位用）；未知场景名会以非零退出并打印 `SCENE_FAILED: <name>` |
| `-ThemeOverride <theme-id>` | 只截取单个内置主题（如 `kode-light`、`kode-paper`），用于主题灵敏度测试 |
| `-CompareDir <path>` | 与上一次运行的输出目录（或其 `shots/` 目录）逐张做 SHA256 + 像素差异对比；输出 `compare.json` 并在报告中列出对比表；超过 `-MaxDiffPixels`（默认 0）时脚本非零退出 |
| `-RefsDir <path>` | IDEA 参考图目录，默认 `c:\kong\personal-projects\kpui\.updeng\docs\design\refs` |
| `-WorkspaceRoot <path>` / `-EmptyGitRoot <path>` | 覆盖固定样例路径 |
| `-SimulateFailureScene <name>` | 仅测试用：让指定场景在校验后强制失败，用于验证失败路径 |

## 14 个场景

每个场景都在独立的临时 `user-data-dir` 与 `KODE_RECOVERY_ROOT` 中启动新的 kode 实例，动作完成后通过窗口级 UI Automation 标记与像素采样校验界面确实打开，再做连续帧稳定等待并截图。

| 场景 | 触发方式 | 校验依据 |
| --- | --- | --- |
| `main-shell` | 打开 Java 样例、打开底部终端、聚焦编辑器第 1 行 | Java 文档以 `package com.example.visual.baseline.domain;` 开头；文件树选中行高亮像素差 ≥ 12；终端 `Close Terminal` / `pwsh 1` 存在；状态栏 `Ln 1` |
| `explorer-selected` | 在文件树中点击 `VisualSampleVo.java` | 选中行与未选中行背景像素差 ≥ 12；状态栏 `Ln 1` |
| `explorer-unfocused` | 同一选中行保留，点击编辑器第 10 行 | 状态栏 `Ln 10`；树选中行仍存在且高亮保留 |
| `editor` | 打开 `visual_baseline.rs`，点击第 15 行 | 文档文本含 `中文标签` 与 `🚀`；状态栏 `Ln 15` |
| `tab-overflow` | 打开 `tab-samples` 下 14 个文件，点击 `Hidden Tabs` | 出现 `Hidden Tabs` 按钮、当前文档 `sample_14.rs`、溢出弹窗至少 2 个 `sample_XX.rs` 菜单项 |
| `terminal` | 打开底部 Terminal 面板 | `Close Terminal`、`pwsh 1`、`Document: Terminal` 存在 |
| `git-log` | 打开底部 Git 日志面板 | `Log` / `Text or hash` / `Branch` 筛选与 `Uncommitted Changes` 行存在；固定 30 条提交与合并图 |
| `git-empty` | 在 0 提交空 Git 仓库中打开 Git 日志面板 | 项目为 `kode-visual-empty-git`；`Log` / `Text or hash` / `HEAD` 存在 |
| `problems` | 打开底部 Problems 面板 | `Current File` 与 `Project` 范围按钮存在 |
| `project-popup` | 点击顶栏项目选择器 | `Open…` 菜单项与至少 4 个确定性最近项目列表项存在 |
| `branch-popup` | 点击顶栏分支选择器 | `Filter branches` 输入框与 `main` / `feature/visual-baseline` / `release/0.9` 列表项存在 |
| `quick-open` | 点击顶栏搜索按钮 | `Files` / `Keep Open` 按钮与含 `Search files by name` 的结果卡片存在 |
| `context-menu` | 在 Java 编辑器中右键 | `Cut` / `Copy` / `Paste` / `Select All` / `Go to Definition` 菜单项存在 |
| `settings` | 点击顶栏设置按钮 | `Close Settings`、`Search settings`、`Kode Dark`、`Kode Light` 存在 |

任一场景动作或校验失败时，`capture.ps1` 会立即杀掉本次启动的 kode 进程树，打印精确的 `SCENE_FAILED: <scene> (theme=<key>) <原因>` 并以非零退出码结束。

## 确定性对比

连续运行两次并比较全部 28 张截图：

```powershell
pwsh tests/visual/capture.ps1 `
  -Exe c:\kong\personal-projects\kpui\code\kode\target\release\kode.exe `
  -OutDir "$env:TEMP\kode-visual-run1"

pwsh tests/visual/capture.ps1 `
  -Exe c:\kong\personal-projects\kpui\code\kode\target\release\kode.exe `
  -OutDir "$env:TEMP\kode-visual-run2" `
  -CompareDir "$env:TEMP\kode-visual-run1"
```

- `-CompareDir` 会输出 `compare.json` 并打印 `[COMPARE] 28 images: exact=28 mismatched=0`；报告顶部也会显示逐图对比表。
- 若存在差异，会列出文件名、差异像素数、百分比、最大通道差和差异包围盒，并在超过 `-MaxDiffPixels`（默认 0）时返回失败。
- **动态区域**：未发现需要遮罩的动态区域。kode 当前编辑器光标与终端块光标均为静态绘制；脚本在截图前将合成指针移到顶栏空白处（清除 hover/tooltip 并触发新帧完成 150ms 颜色过渡），再等待连续两帧 PNG 哈希一致。若未来引入光标闪烁，可在对比逻辑中为光标区域加掩码或固定闪烁相位。

### GPU / CPU 基线

```powershell
pwsh tests/visual/capture.ps1 -Exe <kode.exe> -Renderer gpu -OutDir "$env:TEMP\kode-visual-gpu"
pwsh tests/visual/capture.ps1 -Exe <kode.exe> -Renderer cpu -OutDir "$env:TEMP\kode-visual-cpu"
```

两个后端的窗口尺寸、样例工程、场景与校验一致；对比时把其中一个输出目录传给另一个的 `-CompareDir` 即可。

### 主题灵敏度

- 默认一次运行同时产出 Dark 与 Light 共 28 张图；`report.html` 中两套主题分节并排展示，颜色差异直接可见。
- 可用 `-ThemeOverride <theme-id>` 只截取单个主题做额外测试，例如：

```powershell
pwsh tests/visual/capture.ps1 -Exe <kode.exe> -OnlyScene main-shell -ThemeOverride kode-paper -OutDir "$env:TEMP\kode-visual-paper"
```

`manifest.json` 与 `report.html` 会记录本次使用的主题 id；将 `kode-paper` 与 Dark/Light 做像素差异对比可验证主题色变化确实反映在截图中。

## 安全与隔离

- 只通过 `scripts/launch-kode-isolated.ps1` 启动 kode（脚本内部临时覆盖 `Start-Process`，以 `STARTF_USESHOWWINDOW` + `SW_SHOWNOACTIVATE` 创建进程），**不抢占用户前台焦点**。
- 每个场景使用独立 `--user-data-dir`，并在子进程环境中设置独立 `KODE_RECOVERY_ROOT`，避免用户全局配置、会话快照或崩溃恢复日志（`%LOCALAPPDATA%\Kode\recovery`）污染截图。
- 输入全部通过 `PostMessage` 投递到本次启动的 HWND（窗口级、无全局键盘/鼠标注入）；截图只使用该 HWND 的 `PrintWindow(PW_RENDERFULLCONTENT)`。
- 只结束本脚本启动的 kode 进程及其子进程；不会移动、关闭或操作用户的其他窗口。
- 样例工程完全由脚本合成，零真实项目内容。

## 样例工程说明

`generate-sample.ps1` 每次重建：
- Java：`src/main/java/com/example/visual/baseline/domain/VisualSampleVo.java`（包、import 块、Javadoc、注解、类、字段、数字字面量、方法）
- Rust：`src/main/rust/visual_baseline.rs`（字符串、宏、类型、函数、注释、中文、Emoji）
- 深层目录：`src/main/java/com/example/visual/baseline/domain/model/internal/detail/DeepNestedMarker.java`
- 长中文文件名：`docs/设计文档/2026年视觉基线核对记录与超长中文文件名测试示例.md`
- 14 个标签溢出样例：`tab-samples/sample_01.rs` … `sample_14.rs`
- Git：`main` 20 条提交 + `feature/visual-baseline` 9 条提交 + 1 条 `--no-ff` 合并提交 = **恰好 30 条提交**；固定作者 `Visual Baseline <visual@kode.invalid>` 与固定时间；额外分支 `release/0.9` 与标签 `v0.9.0`；工作区保留 `docs/visual-notes.md`（已修改）、`untracked-notes.txt`（未跟踪）、`debug-output.log` / `target/` / `build/`（被忽略，当前 Explorer 默认隐藏）
- 空 Git 仓库：`git init -b main`，0 提交，仅一个未跟踪的 `README.md`

## 补充 100% 缩放 IDEA 参考截图

当前报告只使用真实存在的参考图，并严格按内容匹配：

| 场景 | 当前参考图 |
| --- | --- |
| `main-shell` | `idea-ref-4-main-shell.png` |
| `git-log` | `idea-ref-6-git-log.png` |
| `settings` | `idea-ref-5-settings.png` |
| `project-popup` | `idea-ref-2-project.jpg` |
| `branch-popup` | `idea-ref-3-git.jpg` |
| 其余场景 | 无对应 IDEA 参考图（左栏留空，不找替代品） |

`idea-ref-1-menu.jpg` 是 IDEA 的 File 主菜单，不是编辑器右键菜单，因此没有放到 `context-menu` 左栏冒充参考图。

如果希望补全对照，可在 IDEA 中以 **100% 缩放**、与 kode 相同窗口比例截取以下场景并放入 `refs/` 目录（或通过 `-RefsDir` 指定目录），然后重新运行 `capture.ps1`：

1. **文件树**（对应 `explorer-selected` / `explorer-unfocused`）：项目树 + 选中文件行，建议文件名 `idea-ref-7-explorer.png`
2. **标签**（对应 `tab-overflow`）：多标签溢出状态，建议文件名 `idea-ref-8-tabs.png`
3. **终端**（对应 `terminal`）：底部 Terminal 面板，建议文件名 `idea-ref-9-terminal.png`
4. **Git 日志**（对应 `git-log`）：100% 缩放的 Git 日志面板，建议文件名 `idea-ref-10-git-log.png`（可替换当前缩小版的 `idea-ref-6-git-log.png`）
5. **右键菜单**（对应 `context-menu`）：编辑器右键上下文菜单，建议文件名 `idea-ref-11-context-menu.png`

补齐方式：把图片放入 `refs/` 后，在 `capture.ps1` 的 `SceneCatalog` 中给对应场景的 `Ref` 填入文件名即可（或在后续计划里由主控统一挂接）。**缺图不阻塞后续开发与验证**；当前左栏会明确显示“无对应 IDEA 参考图”。

## 已知现状与注意点

- **文件树聚焦/失焦**：当前 kode 尚未给“有焦点/无焦点”的树行选中绘制不同底色，两个场景都保留选中行；`explorer-unfocused` 通过点击编辑器第 10 行体现焦点转移（当前行/光标移动到第 10 行，状态栏 `Ln 10`）。后续 B5 做文件树外观时可直接用这对基线验证差异。
- **被忽略文件**：样例生成了 `debug-output.log`、`target/ignored-output.log`、`build/ignored.tmp`，但当前 Explorer 忽略策略默认隐藏它们；`.gitignore` 以暗色显示，已修改/未跟踪行有状态颜色。
- **项目弹窗重复当前项目**：当前 kode 的“最近项目”过滤对 `/` 与 `\` 路径分隔符未归一，当前项目会同时出现在 Current Project 与 Recent Projects 中（探针中真实存在的现状，非脚本伪造）。
- **终端提示符**：依赖固定样例路径 `$env:TEMP\kode-visual-sample`；若自定义 `-WorkspaceRoot`，两次运行必须使用同一路径，否则终端提示符/文件树根路径文字会不同。
- **全局恢复目录**：脚本通过 `KODE_RECOVERY_ROOT` 隔离，不会读取或写入用户 `%LOCALAPPDATA%\Kode\recovery`；运行后无需清理用户目录。
