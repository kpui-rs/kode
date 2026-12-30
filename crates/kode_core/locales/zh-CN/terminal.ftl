# Integrated terminal dock and tab labels.
terminal-title = 终端
terminal-new-tab = 新建终端
terminal-close-tab = 关闭终端
terminal-clear = 清空终端
terminal-split = 拆分终端
terminal-tab-label = 终端 { $index }
terminal-exited = 进程已退出 ({ $code })
terminal-restart = 重启终端
terminal-copy = 复制选区
terminal-paste = 粘贴
terminal-starting = 正在启动终端…
terminal-start-failed = 终端启动失败：{ $reason }
terminal-start-failed-short = 终端启动失败 · { $reason }
terminal-click-to-type = 点击此处输入命令
terminal-exited-hint = 终端已退出
terminal-insufficient-height = 高度不足
terminal-focused-hint = 终端已聚焦
terminal-find-label = 查找：{ $query } ({ $matches })
terminal-status-ready = 终端就绪
terminal-status-active = { $count ->
    [one] 终端 · { $count } 个活跃会话
   *[other] 终端 · { $count } 个活跃会话
}
terminal-status-exited = { $count ->
    [one] 终端 · { $count } 个会话已退出
   *[other] 终端 · { $count } 个会话已退出
}
terminal-menu-copy = 复制
terminal-menu-paste = 粘贴
terminal-menu-select-all = 全选
terminal-menu-find = 查找 (Ctrl+F)
terminal-menu-clear = 清空输出
terminal-menu-clear-screen = 清屏
terminal-menu-split-h = 水平分屏
terminal-menu-split-v = 垂直分屏
terminal-menu-switch-profile = 切换 Shell Profile
terminal-menu-rename = 重命名
terminal-menu-move-bottom = 移至底部
terminal-menu-move-right = 移至右侧
terminal-menu-move-editor = 移至编辑器
terminal-menu-kill = 终止会话
terminal-close-confirm-title = 关闭终端会话？
terminal-close-confirm-running = “{ $label }” 中仍有进程正在运行，关闭将终止该进程。
terminal-close-confirm-always = 确定关闭终端会话“{ $label }”？
terminal-close-confirm-ok = 关闭
terminal-paste-confirm-title = 向终端粘贴 { $count } 行文本？
terminal-paste-confirm-detail = 当前未启用括号粘贴，换行符可能会立即执行命令。
terminal-paste-confirm-suppress = 此会话不再提示
terminal-paste-confirm-ok = 粘贴
terminal-panel-suffix = { $name }面板
terminal-bottom-toolbar = 底部工具栏
terminal-bottom-log = 日志
terminal-bottom-console = 控制台
terminal-bottom-current-file = 当前文件
terminal-bottom-project = 项目
terminal-bottom-return-editor = 返回编辑器
terminal-bottom-no-diagnostics = 当前范围内无诊断问题。
terminal-bottom-no-logs = 当前通道暂无日志输出。
terminal-split-right = 向右拆分
terminal-split-down = 向下拆分
terminal-find-prev = 上一个匹配
terminal-find-next = 下一个匹配
terminal-find-close = 关闭查找
terminal-find-button = 查找
terminal-profile-picker = Shell 配置

# Wave 24 Terminal
terminal-menu-restart = 重启会话
terminal-scroll-to-bottom = 回到底部
terminal-clear-scrollback = 清空回滚

# Wave 27 Terminal Header & Profile Popover
terminal-profile-settings = 设置
terminal-more-options = 更多选项
terminal-hide-panel = 隐藏
terminal-no-profiles = 未检测到可用 Shell

# Wave 33 Terminal Menu
terminal-menu-find-ellipsis = 查找…
terminal-menu-rename-session = 重命名会话…
terminal-menu-clear-buffer = 清空缓冲区
terminal-menu-close-session = 关闭会话
