# Explorer project tree and workspace file actions.
explorer-title = 项目
explorer-header-new-file = 新建文件
explorer-header-new-folder = 新建文件夹
explorer-header-refresh = 刷新
explorer-header-collapse-all = 全部折叠
explorer-header-locate = 定位当前文件
explorer-header-more = 更多选项
explorer-menu-show-ignored = 显示忽略文件
explorer-menu-hide-ignored = 隐藏忽略文件
explorer-menu-open = 打开
explorer-menu-rename = 重命名
explorer-menu-trash = 移至回收站
explorer-menu-copy-path = 复制路径
explorer-project-switch = 切换项目
explorer-project-recent = 最近项目
explorer-project-empty = 暂无最近打开的项目
explorer-project-current = 当前
explorer-project-current-heading = 当前项目
explorer-file-count = { $count ->
    [one] { $count } 个文件
   *[other] { $count } 个文件
}
explorer-index-spawn-failed = 无法启动文件索引线程: { $err }
explorer-index-root-missing = 工作区目录不存在: { $path }
explorer-menu-new-file = 新建文件
explorer-menu-new-folder = 新建文件夹
explorer-menu-rename-f2 = 重命名
explorer-menu-trash-bin = 删除到回收站
explorer-menu-cut = 剪切
explorer-menu-copy = 复制
explorer-menu-paste = 粘贴
explorer-menu-copy-rel-path = 复制相对路径
explorer-menu-copy-prompt = 作为提示词复制
explorer-menu-open-terminal = 在终端打开
explorer-menu-reveal = 在资源管理器中显示
explorer-rename-title = 重命名：{ $name }
explorer-trash-kind-dir = 文件夹
explorer-trash-kind-file = 文件
explorer-trash-confirm-msg = 确认将{ $label }「{ $path }」移至回收站？
explorer-trash-safe-note = 若系统回收站不可用，Kode 将保留原文件而不会永久删除。
explorer-tree-a11y = 文件树
explorer-tree-empty = 暂无文件
explorer-dir-read-failed = 无法读取目录 { $path }: { $err }

explorer-outline-empty = 当前文件无符号
explorer-drag-rejected = 无法移动到此处（{ $reason }）
explorer-header-filter = 筛选文件
explorer-filter-placeholder = 筛选文件…
explorer-filter-clear = 清除文件筛选
explorer-filter-empty = 无匹配文件
explorer-filter-no-matches = 无匹配
explorer-drag-cycle = 无法将文件夹移动到其自身或子文件夹内
explorer-drag-collision = 目标位置「{ $dest }」已存在同名项
explorer-drag-stale = 拖拽期间工作区已变更，请重试
explorer-drag-root-protected = 工作区根目录不可移动
explorer-drag-invalid-dest = 目标文件夹无效

# Wave 24 Explorer
explorer-menu-duplicate = 创建副本
dialog-explorer-duplicated = 已创建副本：{ $path }
explorer-trashed-batch = 已将 { $count } 项移至回收站
explorer-menu-filter-files = 筛选文件…
explorer-menu-sort-name = 按名称排序
explorer-menu-sort-type = 按类型排序
explorer-menu-show-dotfiles = 显示点文件
explorer-menu-hide-dotfiles = 隐藏点文件

# Wave 33 Explorer UX
explorer-new-popup-title = 新建
explorer-new-popup-file = 文件
explorer-new-popup-directory = 文件夹
explorer-new-popup-rust-file = Rust 文件
explorer-menu-always-select-opened = 始终定位已打开文件

# Wave 48 Explorer depth
explorer-copied-path = 已复制路径：{ $path }
explorer-reveal-failed = 无法在资源管理器中显示「{ $path }」：{ $reason }
explorer-open-terminal-failed = 无法在「{ $path }」打开终端：{ $reason }

# Wave 52 Explorer sort options
explorer-menu-folders-first = 文件夹始终置顶
explorer-setting-sort-by = 资源管理器排序方式
explorer-setting-sort-by-desc = 按名称或文件扩展名对项目树中的同级项排序。
explorer-setting-folders-first-desc = 排序项目树时将目录固定显示在文件上方。

# Wave 56 Explorer multi-select drag-and-drop and delete safety
explorer-drag-same-parent = 项目已在当前文件夹中
explorer-drag-moved-one = 已移动 { $name }
explorer-drag-moved-batch = 已将 { $count } 项移至 { $dest }
explorer-drag-copied-one = 已复制 { $name }
explorer-drag-copied-batch = 已将 { $count } 项复制到 { $dest }
explorer-drag-ghost-move-one = 正在移动 { $name }
explorer-drag-ghost-move-many = 正在移动 { $count } 项
explorer-drag-ghost-copy-one = 正在复制 { $name }
explorer-drag-ghost-copy-many = 正在复制 { $count } 项
explorer-drag-root-label = 项目根目录
explorer-trash-confirm-batch-msg = 确认删除选中的 { $count } 项？
explorer-trash-confirm-batch-more = …及其他 { $count } 项
explorer-trash-confirm-batch-notice = 请确认将选中的 { $count } 项移至回收站
explorer-permanent-delete-title = 确认永久删除{ $label }「{ $path }」？
explorer-permanent-delete-warning = 当前卷不支持回收站，永久删除后无法恢复。
explorer-permanent-delete-action = 永久删除
explorer-permanent-delete-skipped = 回收站不可用；请确认永久删除或取消（其余 { $remaining } 项已跳过）
explorer-permanent-delete-unavailable = 当前卷不支持回收站；请确认永久删除或取消
