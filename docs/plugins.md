# Kode Plugin Developer Guide

Kode exposes a declarative, deny-by-default plugin system designed around an
open-closed extension model. Plugins add workbench commands, panels, status bar
items, context menu items, language definitions, language servers, formatters,
color themes, and settings sections without modifying core workbench code.

## 1. Discovery Paths & Precedence

At startup and on reload (`Settings -> Plugins -> Reload`), Kode scans:

| Scope | Directory | Precedence | Auto-activation |
| --- | --- | --- | --- |
| Built-in | Bundled in the workbench binary | Lowest (`0`) | Enabled unless listed in `plugins.disabled` |
| User | `<user_data_dir>/plugins/<id>/` | Middle (`1`) | Enabled if all declared capabilities are declarative-safe and not disabled |
| Workspace | `<workspace>/.kode/plugins/<id>/` | Highest (`2`) | Always awaits explicit user consent (`plugins.enabled`) |

Each plugin folder may contain up to `256` sibling folders per root and must
declare one manifest file, resolved in this order:

1. `plugin.toml`
2. `plugin.json`
3. `kode-plugin.json`

When Kode runs in **Safe Mode**, all external user and workspace plugin folders
are skipped without touching disk.

Duplicate plugin IDs are rejected deterministically during reload while
preserving other valid plugins.

## 2. Manifest Format (`schema_version = 1`)

Manifests are capped at **512 KiB** (`MAX_PLUGIN_MANIFEST_BYTES`). Both TOML
(`plugin.toml`) and JSONC (`plugin.json` / `kode-plugin.json`, supporting `//`
comments and trailing commas) map into the same validated schema.

### Top-Level Fields

| Field | Required | Type | Notes |
| --- | --- | --- | --- |
| `schema_version` | No | integer | Defaults to `1`; unsupported versions are rejected |
| `id` | Yes | string | `1..=128` bytes, restricted to `[a-z0-9._-]`; no `..`, leading `.`, or trailing `.` |
| `name` | Yes | string | Non-empty display name shown in `Settings -> Plugins` |
| `version` | No | string | Defaults to `"0.1.0"` |
| `description` | No | string | Short summary shown in the detail pane |
| `author` | No | string | Author or organization name |
| `capabilities` | No | string[] | Explicit list of requested capabilities (unknown strings are rejected) |

Contribution arrays may be declared at the top level or nested under
`[contributions]` / `"contributions"`.

### Minimal Working Example (`plugin.toml`)

```toml
schema_version = 1
id = "acme.hello-ext"
name = "Hello Extension"
version = "0.1.0"
description = "Adds a command, status bar badge, editor menu action, and custom theme."
author = "Acme Tools"
capabilities = ["ui.contribution", "commands.register", "themes.register"]

[[commands]]
id = "acme.hello.ping"
title = "Hello Extension: Ping"
category = "Extensions"

[[status_bar_items]]
id = "acme.hello.status"
text = "EXT:OK"
tooltip = "Hello Extension is active"
alignment = "right"
priority = 50
command_id = "acme.hello.ping"

[[context_menu_items]]
id = "acme.hello.ctx"
menu = "editor"
command_id = "acme.hello.ping"
title = "Hello: Ping"
group = "extensions"
order = 10

[[themes]]
id = "ocean-slate"
label = "Ocean Slate"
path = "themes/ocean-slate.jsonc"
```

### Equivalent JSONC Example (`plugin.json`)

```jsonc
{
  // Supported manifest schema version.
  "schema_version": 1,
  "id": "acme.hello-ext",
  "name": "Hello Extension",
  "version": "0.1.0",
  "capabilities": ["ui.contribution", "commands.register"],
  "commands": [
    {
      "id": "acme.hello.ping",
      "title": "Hello Extension: Ping",
      "category": "Extensions"
    }
  ]
}
```

## 3. Contribution Points

All contribution IDs must be non-empty, `<= 160` chars, and free of whitespace,
control characters, or path separators (`/`, `\`, `:`, `*`, `?`, `"`, `<`, `>`,
`|`). Duplicate `(kind, id)` pairs inside one manifest are rejected.

### 1. `[[commands]]`

Registers entries in the Command Palette (`Ctrl+Shift+P` / Quick Open).

- Required: `id`, `title`
- Optional: `category` (default `"Extensions"`), `icon`, `when`, `keywords` (`string[]`)

### 2. `[[panels]]`

Declares dockable tool panel presets.

- Required: `id`, `title`
- Optional: `icon` (default `"extension"`), `default_slot` (`"left_top"`, `"left_bottom"`, `"right_top"`, `"right_bottom"`, `"bottom"`), `order` (default `100`), `closable` (default `true`)

### 3. `[[status_bar_items]]` (alias: `status_bar`)

Displays interactive items in the bottom status bar.

- Required: `id`, `text`
- Optional: `tooltip`, `alignment` (`"left"` or `"right"`, default `"right"`), `priority` (default `100`), `command_id` (alias: `command`), `hideable` (default `true`)

Enabled plugin status bar items respect `alignment` and `priority`, expose a
hover highlight and dynamic hover tooltip (`tooltip`), announce
`SemanticRole::Button` to accessibility clients, and dispatch their declared
command through the plugin command router (recording MRU and emitting toast
feedback). Disabling or uninstalling the plugin immediately removes its items
from both the rendered Status Bar and `WorkbenchContributions`.

### 4. `[[context_menu_items]]` (alias: `context_menus`)

Adds items to workbench right-click menus.

- Required: `id`, `command_id`, `title`
- Optional: `menu` (`"editor"`, `"explorer"`, `"tab"`, `"terminal"`, default `"editor"`), `group` (default `"extensions"`), `order` (default `100`), `when`

Editor context menu items (`menu = "editor"`) appear live after a separator in
the Editor right-click menu while the plugin is enabled, and disappear
immediately when the plugin is toggled off.

### 5. `[[languages]]`

Declares language metadata for file detection, comment toggling, indentation,
and optional syntax queries.

- Required: `id`
- Optional: `display_name`, `extensions` (`string[]`), `file_names` (`string[]`), `line_comments` (`string[]`), `block_comment_start` + `block_comment_end`, `tab_size` (`1..=16`, default `4`), `syntax_query_path` (confined relative path)

### 6. `[[lsp_servers]]`

Registers external language server descriptors into the dynamic tool catalog
(`DynamicToolCatalog`) when enabled, and removes them cleanly when disabled.

- Required: `server_name`
- Optional: `display_label`, `languages` (`string[]`), `executables` (`string[]`), `args` (`string[]`), `install_hint`, `config_section`

### 7. `[[formatters]]`

Registers external stdin/stdout code formatter descriptors into the dynamic tool
catalog (`DynamicToolCatalog`) when enabled, and removes them cleanly when
disabled.

- Required: `formatter_id`, `executable`
- Optional: `display_label`, `languages` (`string[]`), `args` (`string[]`), `stdin_mode` (`"plain"`, `"append_file_path"` / `"filepath"`, `"assume_filename"` / `"assume_filename_arg"`)

### 8. `[[themes]]`

Contributes `.json` or `.jsonc` workbench color themes loaded into
`ThemeCatalogSnapshot` under isolated keys (`plugin:<plugin_id>:<theme_id>`).

- Required: `id`, `label`, `path` (confined relative `.json`/`.jsonc` path)

Theme files are checked against the owning plugin root directory:

- Must use `.json` or `.jsonc` extension.
- Symlink escapes, `..` traversal, absolute paths, and drive prefixes are rejected.
- Nested `include` chains allow up to depth `16`, detect cycles, and share a strict **1 MiB** (`1,048,576` B) total byte budget across the root theme and all included ancestors.
- Hex colors accept `#RGB`, `#RGBA`, `#RRGGBB`, and `#RRGGBBAA`. Unknown keys are silently ignored; malformed individual color values emit warnings and fall back cleanly to the declared `base` (`"kode-dark"` / `"kode-light"`) or `dark` polarity.

Supported semantic color token keys (top-level or inside `"colors"`):

| Group | Supported Keys |
| --- | --- |
| Surface / chrome | `background`, `surface`, `panel_background`, `sidebar_background`, `editor_background`, `titlebar_background`, `statusbar_background`, `border` |
| Text / accents | `foreground`, `foreground_muted`, `accent`, `accent_hover`, `selection_background`, `selection_foreground` |
| Syntax | `syntax_keyword`, `syntax_string`, `syntax_comment`, `syntax_function`, `syntax_type`, `syntax_number` (also accepted inside `"colors": { "syntax": { ... } }`) |

Example custom `.jsonc` theme file:

```jsonc
{
  "name": "Emerald Nocturne",
  "base": "kode-dark",
  "dark": true,
  "colors": {
    "background": "#0B1614",
    "surface": "#10201C",
    "sidebar_background": "#0E1D19",
    "panel_background": "#122621",
    "editor_background": "#0A1412",
    "titlebar_background": "#081210",
    "statusbar_background": "#091815",
    "border": "#1E3A33",
    "foreground": "#E6F4F1",
    "foreground_muted": "#8AB0A7",
    "accent": "#10B981",
    "accent_hover": "#34D399",
    "selection_background": "#1B4D3E",
    "selection_foreground": "#F0FDF4",
    "syntax_keyword": "#F59E0B",
    "syntax_string": "#6EE7B7",
    "syntax_comment": "#6B8E85",
    "syntax_function": "#38BDF8",
    "syntax_type": "#C084FC",
    "syntax_number": "#FB7185"
  }
}
```

When a plugin theme is active, Kode resolves these custom tokens live across the workbench via its token-backed palette layer. Disabling or removing the providing plugin immediately falls back to the built-in default theme and persists that fallback in `settings.jsonc`.

### 9. `[[settings_sections]]` (aliases: `[[settings]]`, `[[contributes.settings]]`)

Declares namespaced settings metadata sections rendered live inside a
dedicated **`Settings`** tab in `Settings -> Plugins` (`Overview | Settings |
Additional Info`) whenever the selected plugin is enabled and declares at least
one field.

- Required for `[[settings_sections]]`: `id`, `title`, `fields`
- Required for flat `[[contributes.settings]]`: `key` (groups automatically into a `"Settings"` section)
- Each setting field accepts:
  - Required: `key` (must be unique inside its section)
  - Optional: `title` (defaults to `key`), `description`, `type` (`"string"`, `"bool"`/`"boolean"`, `"int"`/`"integer"`, `"choice"`/`"enum"`), `options` (`string[]` for `"choice"`/`"enum"`), `default` (native TOML/JSON boolean, integer, or string)

Form controls match the field schema: checkbox for `boolean`, selector button
for `enum`/`choice`, `- [value] +` stepper for `integer`, and inline text input
for `string`, with per-field and bulk **Reset** controls when modified. Changes
stay in the isolated Settings draft until **Apply** or **OK**, and are cleared
cleanly by **Cancel**. User-modified overrides are persisted under
`"pluginSettings"` in `settings.jsonc`:

```toml
[[status_bar]]
id = "acme.status"
text = "ACME:OK"
tooltip = "Run Acme status check"
alignment = "left"
priority = 10
command = "acme.hello.ping"

[[contributes.settings]]
key = "auto_lint"
title = "Auto Lint"
description = "Run lint checks automatically on save."
type = "boolean"
default = true

[[contributes.settings]]
key = "mode"
title = "Mode"
type = "enum"
options = ["fast", "balanced", "strict"]
default = "balanced"

[[contributes.settings]]
key = "endpoint"
title = "Endpoint"
type = "string"
default = "https://example.invalid"
```

## 4. Security Model: Capabilities & Path Confinement

Kode enforces a **deny-by-default** capability policy. Unknown capability
strings fail manifest validation immediately.

### Declarative-Safe Capabilities (auto-activated in user plugins)

| Canonical Name | Accepted Aliases | Purpose |
| --- | --- | --- |
| `ui.contribution` | `ui.panel`, `ui.statusbar`, `ui.context_menu` | Panels, status bar items, context menus |
| `commands.register` | — | Command Palette entries |
| `themes.register` | `ui.theme` | Confined color themes |
| `settings.section` | — | Namespaced settings metadata |
| `language.provider` | `languages.register` | Language definitions |

### Privileged Capabilities (require explicit consent)

| Canonical Name | Accepted Aliases | Purpose |
| --- | --- | --- |
| `formatter.register` | `formatters.register` | External formatter descriptors |
| `lsp.register` | — | External language server descriptors |
| `workspace.fs.read` | `read.workspace` | Read workspace files |
| `workspace.fs.write` | `write.workspace` | Write workspace files |
| `process.exec` | `process.spawn`, `shell.exec` | Spawn external processes |
| `network.fetch` | `network.http`, `net.http` | Perform network requests |

Rules enforced at load time:

- **Workspace plugins** always start in `AwaitingConsent` until explicitly listed in `plugins.enabled`.
- **User plugins** requesting any privileged capability also start in `AwaitingConsent` until explicitly enabled.
- **Explicit disable wins**: if a plugin ID appears in `plugins.disabled`, it stays disabled regardless of other flags.
- **Directory & resource confinement**: both the plugin directory itself and every relative resource path (`themes[].path`, `languages[].syntax_query_path`, and theme `include` targets) are canonicalized and verified to stay strictly inside their allowed root directory.

## 5. Managing Plugins

### In the UI (`Settings -> Plugins`)

Open **Settings** (`Ctrl+,`) and select **Plugins**:

- Browse **Installed** (user/workspace) and **Bundled** groups with collapsible headers.
- Search by ID, name, or description, and cycle the funnel filter (`All`, `Installed`, `Bundled`).
- Toggle any valid plugin **Enable / Disable** live; active commands, status bar items, editor context menu items, loaded themes, and dynamic LSP/formatter registrations update immediately and persist to `settings.jsonc`.
- Click **Reload** (or use the gear menu) to rescan `<user_data_dir>/plugins/` and `<workspace>/.kode/plugins/`.
- Use **Open Plugins Folder** in the gear menu to create and open `<user_data_dir>/plugins/` in your OS file manager.

### In `settings.jsonc`

```jsonc
{
  // Auto-activate declarative-safe user plugins on load.
  "plugins.autoActivate": true,

  // Explicitly approve workspace plugins or plugins requiring privileged capabilities.
  "plugins.enabled": [
    "acme.my-formatter"
  ],

  // Explicitly disable built-in or external plugins (takes precedence over plugins.enabled).
  "plugins.disabled": [
    "acme.hello-ext"
  ],

  // User-modified plugin setting overrides validated against each plugin schema.
  "pluginSettings": {
    "acme.hello-ext": {
      "auto_lint": false,
      "mode": "strict"
    }
  }
}
```
