// @author kongweiguang

//! Fixed chrome tokens and checked styles for the native workbench fixture.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry, ValueState,
};
use kpui::style::{AlignItems, ColorVal};
use kpui::types::{Color, StyleId};

/// Default useful work state; diagnostics and frame counters belong in opt-in tooling.
pub(super) const DEFAULT_STATUS_ITEMS: [&str; 4] = ["main", "Changes 3", "Ln 28, Col 7", "UTF-8"];

/// Design tokens frozen for the first native workbench fixture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorkbenchLayoutTokens {
    pub(crate) activity_bar_width: Px,
    pub(crate) titlebar_height: Px,
    pub(crate) tabbar_height: Px,
    pub(crate) statusbar_height: Px,
    explorer_width: Px,
    bottom_panel_height: Px,
}

impl Default for WorkbenchLayoutTokens {
    /// Uses the restrained baseline dimensions from the workbench design specification.
    fn default() -> Self {
        Self {
            activity_bar_width: Px(44.0),
            titlebar_height: Px(36.0),
            tabbar_height: Px(34.0),
            statusbar_height: Px(24.0),
            explorer_width: Px(248.0),
            bottom_panel_height: Px(148.0),
        }
    }
}

impl WorkbenchLayoutTokens {
    /// Builds the fixed titlebar geometry while allowing its content to stretch horizontally.
    pub(super) fn titlebar_layout(self) -> LayoutStyle {
        flex_layout(
            DisplayMode::FlexRow,
            grow(),
            Sizing::Fixed(self.titlebar_height),
            Edges::new(Px(0.0), Px(16.0), Px(0.0), Px(16.0)),
            AlignItems::Center,
        )
        .with_gap(Px(24.0))
    }

    /// Builds the fixed activity rail geometry used by the vertical navigation stack.
    pub(super) fn activity_layout(self) -> LayoutStyle {
        flex_layout(
            DisplayMode::FlexCol,
            Sizing::Fixed(self.activity_bar_width),
            grow(),
            Edges::new(Px(12.0), Px(4.0), Px(8.0), Px(4.0)),
            AlignItems::Center,
        )
        .with_gap(Px(12.0))
    }

    /// Builds the fixed editor tab geometry for the two visible document tabs.
    pub(super) fn tabbar_layout(self) -> LayoutStyle {
        flex_layout(
            DisplayMode::FlexRow,
            grow(),
            Sizing::Fixed(self.tabbar_height),
            Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            AlignItems::Center,
        )
        .with_gap(Px(22.0))
    }

    /// Builds the compact work status row without reserving space for diagnostics.
    pub(super) fn statusbar_layout(self) -> LayoutStyle {
        flex_layout(
            DisplayMode::FlexRow,
            grow(),
            Sizing::Fixed(self.statusbar_height),
            Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            AlignItems::Center,
        )
        .with_gap(Px(18.0))
    }
}

/// Interned style handles shared by the titlebar, navigation, editor, panel, and status regions.
#[derive(Clone, Copy, Debug)]
pub(super) struct FixtureStyles {
    pub(super) root: StyleId,
    pub(super) titlebar: StyleId,
    pub(super) title: StyleId,
    pub(super) title_detail: StyleId,
    pub(super) body: StyleId,
    pub(super) activity: StyleId,
    pub(super) activity_item: StyleId,
    pub(super) explorer: StyleId,
    pub(super) explorer_heading: StyleId,
    pub(super) explorer_item: StyleId,
    pub(super) editor: StyleId,
    pub(super) tabbar: StyleId,
    pub(super) tab_active: StyleId,
    pub(super) tab_inactive: StyleId,
    pub(super) editor_surface: StyleId,
    pub(super) code_normal: StyleId,
    pub(super) code_muted: StyleId,
    pub(super) code_accent: StyleId,
    pub(super) code_keyword: StyleId,
    pub(super) bottom_panel: StyleId,
    pub(super) panel_tabs: StyleId,
    pub(super) panel_label: StyleId,
    pub(super) statusbar: StyleId,
    pub(super) status_spacer: StyleId,
    pub(super) status_item: StyleId,
}

/// Syntax tone mapped to the small set of shared fixture text styles.
#[derive(Clone, Copy)]
pub(super) enum TextTone {
    Normal,
    Muted,
    Accent,
    Keyword,
}

/// Registers each region style once and maps invalid style configuration to a structured startup error.
pub(super) fn register_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    base_font_size: Px,
) -> Result<FixtureStyles, RegisterError> {
    let tokens = WorkbenchLayoutTokens::default();
    let shell = register_shell_styles(setup, base_font_size, tokens)?;
    let editor = register_editor_styles(setup, base_font_size, tokens)?;
    let panel = register_panel_styles(setup, base_font_size, tokens)?;
    let status = register_status_styles(setup)?;
    let text = register_text_styles(setup, base_font_size)?;
    Ok(FixtureStyles {
        root: shell.root,
        titlebar: shell.titlebar,
        title: text.title,
        title_detail: text.title_detail,
        body: shell.body,
        activity: shell.activity,
        activity_item: text.activity_item,
        explorer: shell.explorer,
        explorer_heading: text.explorer_heading,
        explorer_item: text.explorer_item,
        editor: editor.editor,
        tabbar: editor.tabbar,
        tab_active: text.tab_active,
        tab_inactive: text.tab_inactive,
        editor_surface: editor.surface,
        code_normal: text.code_normal,
        code_muted: text.code_muted,
        code_accent: text.code_accent,
        code_keyword: text.code_keyword,
        bottom_panel: panel.bottom,
        panel_tabs: panel.tabs,
        panel_label: text.panel_label,
        statusbar: status.bar,
        status_spacer: status.spacer,
        status_item: text.status_item,
    })
}

struct ShellStyles {
    root: StyleId,
    titlebar: StyleId,
    body: StyleId,
    activity: StyleId,
    explorer: StyleId,
}

struct EditorRegionStyles {
    editor: StyleId,
    tabbar: StyleId,
    surface: StyleId,
}

struct PanelRegionStyles {
    bottom: StyleId,
    tabs: StyleId,
}

struct StatusRegionStyles {
    bar: StyleId,
    spacer: StyleId,
}

struct TextStyles {
    title: StyleId,
    title_detail: StyleId,
    activity_item: StyleId,
    explorer_heading: StyleId,
    explorer_item: StyleId,
    tab_active: StyleId,
    tab_inactive: StyleId,
    code_normal: StyleId,
    code_muted: StyleId,
    code_accent: StyleId,
    code_keyword: StyleId,
    panel_label: StyleId,
    status_item: StyleId,
}

/// Registers the fixed outer shell that gives WP-27 stable extension regions.
fn register_shell_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    base: Px,
    tokens: WorkbenchLayoutTokens,
) -> Result<ShellStyles, RegisterError> {
    let root = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexCol,
            grow(),
            grow(),
            Edges::all(Px(0.0)),
            AlignItems::Stretch,
        ),
        color(11, 14, 20),
        base,
    )?;
    let titlebar = intern_container(setup, tokens.titlebar_layout(), color(17, 21, 32), base)?;
    let body = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexRow,
            grow(),
            grow(),
            Edges::all(Px(0.0)),
            AlignItems::Stretch,
        ),
        color(11, 14, 20),
        base,
    )?;
    let activity = intern_container(setup, tokens.activity_layout(), color(17, 21, 32), base)?;
    let explorer = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexCol,
            Sizing::Fixed(tokens.explorer_width),
            grow(),
            Edges::new(Px(12.0), Px(12.0), Px(8.0), Px(12.0)),
            AlignItems::Start,
        ),
        color(19, 26, 38),
        base,
    )?;
    Ok(ShellStyles {
        root,
        titlebar,
        body,
        activity,
        explorer,
    })
}

/// Registers editor sizing surfaces separately from their text and syntax paint styles.
fn register_editor_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    base: Px,
    tokens: WorkbenchLayoutTokens,
) -> Result<EditorRegionStyles, RegisterError> {
    let editor = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexCol,
            grow(),
            grow(),
            Edges::all(Px(0.0)),
            AlignItems::Stretch,
        ),
        color(11, 14, 20),
        base,
    )?;
    let tabbar = intern_container(setup, tokens.tabbar_layout(), color(17, 21, 32), base)?;
    let surface = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexCol,
            grow(),
            grow(),
            Edges::new(Px(18.0), Px(20.0), Px(12.0), Px(20.0)),
            AlignItems::Start,
        ),
        color(11, 14, 20),
        base,
    )?;
    Ok(EditorRegionStyles {
        editor,
        tabbar,
        surface,
    })
}

/// Registers bottom panel geometry while keeping its three visible tools in ordinary text slots.
fn register_panel_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    base: Px,
    tokens: WorkbenchLayoutTokens,
) -> Result<PanelRegionStyles, RegisterError> {
    let bottom = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexCol,
            grow(),
            Sizing::Fixed(tokens.bottom_panel_height),
            Edges::all(Px(0.0)),
            AlignItems::Stretch,
        ),
        color(17, 21, 32),
        base,
    )?;
    let tabs = intern_container(
        setup,
        flex_layout(
            DisplayMode::FlexRow,
            grow(),
            Sizing::Fixed(Px(32.0)),
            Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            AlignItems::Center,
        )
        .with_gap(Px(18.0)),
        color(19, 26, 38),
        base,
    )?;
    Ok(PanelRegionStyles { bottom, tabs })
}

/// Registers status geometry and one grow spacer so cursor and encoding stay right-aligned.
fn register_status_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
) -> Result<StatusRegionStyles, RegisterError> {
    let bar = intern_container(
        setup,
        WorkbenchLayoutTokens::default().statusbar_layout(),
        color(31, 42, 58),
        Px(12.0),
    )?;
    let spacer = intern(
        setup,
        StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow())),
    )?;
    Ok(StatusRegionStyles { bar, spacer })
}

/// Registers the compact palette used by labels, tabs, source lines, and useful status text.
fn register_text_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    base: Px,
) -> Result<TextStyles, RegisterError> {
    Ok(TextStyles {
        title: intern_text(setup, color(244, 247, 252), Px(15.0))?,
        title_detail: intern_text(setup, color(185, 194, 210), base)?,
        activity_item: intern_text(setup, color(145, 158, 180), Px(12.0))?,
        explorer_heading: intern_text(setup, color(232, 237, 246), Px(13.0))?,
        explorer_item: intern_text(setup, color(165, 177, 197), Px(13.0))?,
        tab_active: intern_text(setup, color(235, 240, 248), Px(13.0))?,
        tab_inactive: intern_text(setup, color(139, 151, 171), Px(13.0))?,
        code_normal: intern_text(setup, color(220, 227, 237), base)?,
        code_muted: intern_text(setup, color(139, 151, 171), base)?,
        code_accent: intern_text(setup, color(128, 183, 255), base)?,
        code_keyword: intern_text(setup, color(190, 161, 255), base)?,
        panel_label: intern_text(setup, color(174, 185, 202), Px(13.0))?,
        status_item: intern_text(setup, color(238, 242, 248), Px(12.0))?,
    })
}

/// Interns one panel style with the shared neutral foreground and caller-selected surface color.
fn intern_container(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    layout: LayoutStyle,
    background: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        container_style(layout, background, color(230, 234, 242), font_size),
    )
}

/// Interns one text style without creating a background quad.
fn intern_text(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(setup, text_style(foreground, font_size))
}

/// Keeps style validation failures inside the existing application registration error contract.
fn intern(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    entry: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
}

/// Creates the checked layout and paint snapshot shared by each chrome surface.
fn container_style(
    layout: LayoutStyle,
    background: Color,
    foreground: Color,
    font_size: Px,
) -> StyleEntry {
    StyleEntry::new().with_layout(layout).with_paint(
        PaintStyle::new()
            .with_background(ColorVal::literal(background))
            .with_foreground(ColorVal::literal(foreground))
            .with_font_size(font_size),
    )
}

/// Creates an intrinsic text style with a literal foreground and no extra background quad.
fn text_style(foreground: Color, font_size: Px) -> StyleEntry {
    container_style(
        LayoutStyle::new(),
        Color::TRANSPARENT,
        foreground,
        font_size,
    )
}

/// Builds one fixed-flow layout style and leaves width and height policy explicit at each call site.
fn flex_layout(
    display: DisplayMode,
    width: Sizing,
    height: Sizing,
    padding: Edges<Px>,
    align_items: AlignItems,
) -> LayoutStyle {
    LayoutStyle::new()
        .with_display(display)
        .with_width(width)
        .with_height(height)
        .with_padding(padding)
        .with_align_items(align_items)
}

/// Returns a fully premultiplied color from the fixture's sRGB design palette.
const fn color(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgba8_unpremultiplied(red, green, blue, 255)
}

/// Uses equal grow weights for flexible workbench regions while preserving fixed chrome sizes.
const fn grow() -> Sizing {
    Sizing::Grow {
        weight: 1.0,
        min: None,
        max: None,
    }
}
