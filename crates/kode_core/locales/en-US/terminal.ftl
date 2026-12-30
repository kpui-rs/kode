# Integrated terminal dock and tab labels.
terminal-title = Terminal
terminal-new-tab = New Terminal
terminal-close-tab = Close Terminal
terminal-clear = Clear Terminal
terminal-split = Split Terminal
terminal-tab-label = Shell { $index }
terminal-exited = Process exited ({ $code })
terminal-restart = Restart Shell
terminal-copy = Copy Selection
terminal-paste = Paste
terminal-starting = Starting terminal…
terminal-start-failed = Failed to start terminal: { $reason }
terminal-start-failed-short = Terminal start failed · { $reason }
terminal-click-to-type = Click here to enter commands
terminal-exited-hint = Terminal exited
terminal-insufficient-height = Insufficient height
terminal-focused-hint = Terminal focused
terminal-find-label = Find: { $query } ({ $matches })
terminal-status-ready = Terminal ready
terminal-status-active = { $count ->
    [one] Terminal · { $count } active session
   *[other] Terminal · { $count } active sessions
}
terminal-status-exited = { $count ->
    [one] Terminal · { $count } exited session
   *[other] Terminal · { $count } exited sessions
}
terminal-menu-copy = Copy
terminal-menu-paste = Paste
terminal-menu-select-all = Select All
terminal-menu-find = Find (Ctrl+F)
terminal-menu-clear = Clear Output
terminal-menu-clear-screen = Clear Screen
terminal-menu-split-h = Split Horizontal
terminal-menu-split-v = Split Vertical
terminal-menu-switch-profile = Switch Shell Profile
terminal-menu-rename = Rename
terminal-menu-move-bottom = Move to Bottom
terminal-menu-move-right = Move to Right
terminal-menu-move-editor = Move to Editor
terminal-menu-kill = Kill Session
terminal-close-confirm-title = Close Terminal Session?
terminal-close-confirm-running = A process is still running in "{ $label }". Closing will terminate it.
terminal-close-confirm-always = Close terminal session "{ $label }"?
terminal-close-confirm-ok = Close
terminal-paste-confirm-title = Paste { $count } lines into terminal?
terminal-paste-confirm-detail = Bracketed paste is inactive; newlines may execute immediately.
terminal-paste-confirm-suppress = Don't ask again for this session
terminal-paste-confirm-ok = Paste
terminal-panel-suffix = { $name } Panel
terminal-bottom-toolbar = Bottom Toolbar
terminal-bottom-log = Log
terminal-bottom-console = Console
terminal-bottom-current-file = Current File
terminal-bottom-project = Project
terminal-bottom-return-editor = Return to Editor
terminal-bottom-no-diagnostics = No diagnostics in current scope.
terminal-bottom-no-logs = No log output on this channel.
terminal-split-right = Split Right
terminal-split-down = Split Down
terminal-find-prev = Previous Match
terminal-find-next = Next Match
terminal-find-close = Close Find
terminal-find-button = Find
terminal-profile-picker = Shell Profile

# Wave 24 Terminal
terminal-menu-restart = Restart Session
terminal-scroll-to-bottom = Scroll to Bottom
terminal-clear-scrollback = Clear Scrollback

# Wave 27 Terminal Header & Profile Popover
terminal-profile-settings = Settings
terminal-more-options = More Options
terminal-hide-panel = Hide
terminal-no-profiles = No shell profiles detected

# Wave 33 Terminal Menu
terminal-menu-find-ellipsis = Find…
terminal-menu-rename-session = Rename Session…
terminal-menu-clear-buffer = Clear Buffer
terminal-menu-close-session = Close Session
