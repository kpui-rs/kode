# Editor, tabs, find bar, and markdown preview labels.
editor-tab-new = 新建标签页
editor-tab-close = 关闭 { $name }
editor-tab-pinned = 已固定 { $name }
editor-tab-overflow = 隐藏的标签页
editor-tab-split = 拆分编辑器
editor-preview-source = Markdown 源码
editor-preview-split = Markdown 分栏
editor-preview-rendered = Markdown 预览
editor-find-placeholder = 查找…
editor-find-replace = 替换
editor-find-replace-all = 全部替换
editor-find-case-sensitive = 区分大小写
editor-find-whole-word = 全词匹配
editor-find-regex = 正则表达式
editor-find-preserve-case = 保留大小写
editor-find-in-selection = 在选区内查找
editor-find-prev = 上一个匹配
editor-find-next = 下一个匹配
editor-find-close = 关闭查找
editor-find-matches = { $count ->
    [0] 无匹配
    [one] { $count } 个匹配
   *[other] { $count } 个匹配
}
editor-blame-toggle = 切换行内 Blame
editor-welcome-title = 欢迎
editor-lsp-rename-heading = 重命名 '{ $symbol }' → '{ $new_name }'
editor-lsp-rename-input-a11y = 重命名符号
editor-lsp-rename-file-edits = { $path }（{ $edits } 处修改）
editor-lsp-rename-apply = 应用重命名
editor-tab-menu-close = 关闭
editor-tab-menu-close-others = 关闭其他
editor-tab-menu-close-right = 关闭右侧
editor-tab-menu-close-left = 关闭左侧
editor-tab-menu-close-saved = 关闭已保存
editor-tab-menu-close-all = 全部关闭
editor-tab-menu-toggle-pin = 固定/取消固定
editor-tab-menu-rename = 重命名
editor-tab-menu-split-right = 在右侧分屏打开
editor-tab-menu-split-down = 在下方分屏打开
editor-tab-menu-move-window = 移至新窗口
editor-tab-menu-move-opposite = 移至对面分屏组
editor-tab-menu-copy-path = 复制路径
editor-tab-menu-copy-rel = 复制相对路径
editor-tab-menu-reveal = 在文件管理器显示
editor-tabbar-a11y = 编辑器标签页
editor-diff-tab-label = 差异 · { $name }
editor-empty-open-file = 打开文件以开始编辑
editor-empty-file = 空文件
editor-preview-back-source = 返回源码
editor-preview-csv-summary = CSV 共 { $count } 行 · 偏移 { $start }..{ $end }
editor-preview-csv-filtered = CSV 过滤 "{ $query }" · 匹配 { $count } 行 · 偏移 { $start }
editor-preview-empty-parens = （空文件）
editor-preview-open-hex = 以 Hex 打开
editor-preview-view-source = 查看源码
editor-preview-toc = 目录 (TOC)
editor-clipboard-queue-full = 粘贴队列已满，请稍后再试
editor-clipboard-commit-too-large = 提交说明超出 16 KiB 上限，已取消粘贴
editor-clipboard-write-failed = 剪贴板写入失败，已保留原选中文本
editor-vim-qa-requested = 已请求关闭所有标签页 (:qa!)
editor-vim-ex-sub-done = 已执行 Ex 替换 (单步 Undo 可回滚)
editor-vim-unknown-ex = 未知 Ex 命令: :{ $cmd }
editor-a11y-pane = 编辑器
editor-empty-hint = 打开文件以开始编辑 · Double Shift 搜索 · Ctrl+Shift+N 打开文件 · Ctrl+Alt+S 设置
editor-find-input-label = 查找
editor-find-replace-input-label = 替换为
editor-find-replace-short = 替换
editor-find-replace-all-short = 全部
editor-preview-backdrop-checker = 棋盘格
editor-preview-backdrop-dark = 暗色
editor-preview-backdrop-light = 亮色
editor-preview-released = { $format } · { $width }×{ $height } px · 位图已释放（离屏）
editor-preview-svg-title = SVG · { $nodes } 节点 · { $paths } 路径 · { $count } 图元 · { $zoom }%
editor-preview-svg-meta = 背景：{ $backdrop } · 安全离线矢量模式
editor-preview-fit = 适应
editor-preview-image-alt = [图片: { $alt }] ({ $src })

editor-md-mode-source = 仅源码
editor-md-mode-split = 分屏预览
editor-md-mode-preview = 仅预览

# WP-P5-HYGIENE: UI-flowing editor/preview diagnostics
editor-err-svg-read = SVG 读取失败：{ $err }
editor-err-md-preview-src = Markdown 预览源读取失败：{ $err }
editor-err-md-preview-parse = Markdown 预览解析失败：{ $err }
editor-err-csv-index = CSV 预览索引失败：{ $err }
editor-err-csv-view = CSV 预览视图创建失败：{ $err }
editor-err-csv-open = 无法打开 CSV 预览文件：{ $err }
editor-err-svg-validate = SVG 校验失败：{ $err }
editor-err-invalid-utf8 = 无效 UTF-8 内容：{ $err }

# Missing-on-disk recovery banner
editor-missing-on-disk-notice = 此文件已在磁盘上被删除或移动。
editor-missing-on-disk-restore = 保存以恢复
editor-missing-on-disk-close = 关闭标签页
editor-tab-missing-on-disk = { $name }（已在磁盘上删除）
editor-word-wrap-on = 自动换行：开启
editor-word-wrap-off = 自动换行：关闭
editor-nav-history-oldest = 已位于最早的导航位置
editor-nav-history-newest = 已位于最新的导航位置
km-act-goto-matching-bracket = 跳转到匹配的括号
cmd-edit-toggle-case = 切换大小写
editor-quick-fix-lightbulb-a11y = 显示快速修复 (Alt+Enter)
editor-quick-fix-menu-a11y = 快速修复
