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

search-editor-header = # 搜索：{ $query }（{ $count } 处匹配）
