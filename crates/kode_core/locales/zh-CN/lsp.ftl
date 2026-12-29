### @author kongweiguang
## 语言服务器与代码格式化

lsp-mgr-title = 语言服务器
lsp-mgr-enable-title = 启用语言服务器（LSP）
lsp-mgr-enable-desc = 默认关闭以实现零开销秒开浏览；开启后按需启动语言服务器。
lsp-mgr-lightweight-note = 当前处于轻量浏览模式。语法高亮、代码折叠、大纲符号、括号匹配与搜索均可正常使用，且不会启动任何后台语言服务器进程。
lsp-mgr-refresh = 刷新检测
lsp-mgr-col-language = 语言
lsp-mgr-col-server = 服务器
lsp-mgr-col-status = 状态
lsp-mgr-col-action = 操作
lsp-mgr-status-disabled = 已禁用
lsp-mgr-status-checking = 检测中…
lsp-mgr-status-not-installed = 未安装
lsp-mgr-status-installed = 已安装
lsp-mgr-status-running = 运行中
lsp-mgr-status-installing = 安装中…
lsp-mgr-status-error = 错误
lsp-mgr-master-running = 运行中 ({ $count })
lsp-mgr-master-ready = 就绪（已安装 { $count } 个）
lsp-mgr-master-enabled = 已启用
lsp-mgr-action-install = 安装
lsp-mgr-action-cancel = 取消
lsp-mgr-action-restart = 重启
lsp-mgr-action-manual = 手动安装
lsp-mgr-install-log = 安装输出
lsp-mgr-install-active = 正在安装 { $target }…
lsp-mgr-install-failed = { $target } 安装失败：{ $detail }
lsp-mgr-install-ok = { $target } 安装完成
lsp-mgr-toggle-language = 启用 { $label } 语言服务器

fmt-mgr-title = 代码格式化
fmt-mgr-on-save-title = 保存时格式化
fmt-mgr-on-save-desc = 保存文件前运行已配置的格式化工具（带超时保护，失败自动回退安全保存）。
fmt-mgr-doc-action = 格式化文档
fmt-mgr-doc-hint = 快捷键：Shift+Alt+F / Ctrl+Alt+L
fmt-mgr-col-language = 语言
fmt-mgr-col-formatter = 格式化工具
fmt-mgr-col-status = 状态
fmt-mgr-col-action = 操作
fmt-mgr-status-installed = 已安装
fmt-mgr-status-not-installed = 未安装
fmt-mgr-action-install = 安装
fmt-mgr-action-bundled = 工具链自带
fmt-mgr-no-formatter = 当前语言未配置格式化工具
