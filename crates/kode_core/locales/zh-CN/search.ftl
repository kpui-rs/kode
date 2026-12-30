# Workspace search and Find in Files modal labels.
search-title = 在文件中查找
search-placeholder = 搜索文本…
search-include-placeholder = 包含文件 (如 *.rs)
search-exclude-placeholder = 排除文件 (如 target/*)
search-open-window = 在查找窗口打开
search-open-tab = 在标签页打开
search-replace-all = 全部替换
search-no-results = 未找到匹配结果
search-results-count = { $count ->
    [0] 无结果
    [one] { $count } 个结果
   *[other] { $count } 个结果
}
search-panel-title = 搜索
search-in-project-placeholder = 在项目中搜索…
search-glob-include = 包含文件: *.rs, src/**
search-glob-exclude = 排除文件: target/**
search-replace-placeholder = 替换为…
search-replace-one = 替换
search-replace-all-short = 全部
search-in-selection-short = 选区
search-find-short = 查找…
search-replace-confirm-prompt = 确认在 { $files } 个文件中替换 { $hits } 处匹配？
search-replace-confirm = 确认替换
search-replace-cancel = 取消
search-replace-no-matches = 无匹配可替换
search-doc-changed = 文档已变更，请重新查找后再替换
search-run-find-first = 请先执行查找再全部替换
search-replaced-count = 已替换 { $count } 处
search-replaced-count-undo = 已替换 { $count } 处（可一次撤销）
search-summary-clean = 已替换 { $files } 个文件（{ $hits } 处匹配）
search-summary-issues = 已替换 { $files } 个文件（{ $hits } 处） · 跳过 { $skipped } · 失败 { $failed }

# WP-AST-I18N-2: Search lifecycle and error strings
search-status-ready = 就绪
search-status-searching = 搜索中…
search-status-truncated = · 已截断
search-status-filtered = { $hits } 条匹配（{ $files } 个文件已筛选） · 共扫描 { $count } 个文件{ $reason }
search-status-complete = { $hits } 条匹配 · { $count } 个文件{ $reason }
search-err-replace-all-cancelled = 文档已变更，已取消全部替换
search-err-regex-invalid = 正则表达式无效或文档超出限制: { $err }
search-err-regex-syntax = 正则表达式无效: { $err }

search-editor-header = # 搜索：{ $query }（{ $count } 处匹配）

# Wave 11 Find in Files scopes and filter labels
search-scope-project = 项目
search-scope-directory = 目录
search-scope-open-files = 打开的文件
search-scope-current-file = 当前文件
search-label-include = 包含:
search-label-exclude = 排除:
search-label-replace = 替换:
search-replace-regex-hint = 替换为（正则模式支持 $1、$2）
search-query-a11y = 在文件中查找

# Wave 24 Search
search-scope-no-active-file = 当前范围没有活动文件
search-replace-hit-a11y = 替换此匹配

# Wave 26 Search Engine
search-preserve-case-a11y = 替换时保留大小写
search-include-ignored-a11y = 包含被忽略的文件（.gitignore）

# Wave 27 Compact Find/Replace Modal
search-summary-no-matches = 无匹配项
search-summary-matches-files = 在 { $files } 个文件中有 { $matches } 处匹配
search-summary-matches-files-updating = 在 { $files } 个文件中有 { $matches } 处匹配（更新中…）
search-file-mask-label = 文件掩码:
search-file-mask-a11y = 按文件掩码过滤
search-file-mask-dropdown-a11y = 选择文件掩码预设
search-pin-a11y = 固定对话框
search-filter-popover-a11y = 搜索过滤选项
search-clear-query-a11y = 清空搜索词
search-history-a11y = 搜索历史
search-replace-placeholder-short = 替换
search-tab-in-project = 在项目
search-tab-directory = 目录
search-tab-open-files = 打开的文件
search-tab-scope = 作用域
search-scope-pill-project = 项目文件
search-scope-pill-open = 打开的缓冲区
search-scope-pill-no-dir = 当前目录
search-open-in-new-tab = 在新标签打开
search-footer-ctrl-enter-hint = Ctrl+Enter
search-filter-include-ignored = 包含被忽略的文件（.gitignore）
search-filter-exclude-target = 排除 target/**
search-filter-exclude-node = 排除 node_modules/**
search-filter-clear-excludes = 清除排除规则
