// @author kongweiguang

//! Restrained fixed chrome styles for the native Kode workbench.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry, ValueState,
};
use kpui::style::{AlignItems, ColorVal};
use kpui::types::{Color, StyleId};

/// Exact logical-pixel chrome metrics from the product baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorkbenchLayoutTokens {
    pub(crate) titlebar_height: Px,
    pub(crate) activity_width: Px,
    pub(crate) tabbar_height: Px,
    pub(crate) statusbar_height: Px,
    pub(crate) tree_row_height: Px,
}

impl Default for WorkbenchLayoutTokens {
    /// Freezes the five default dimensions while leaving colors and text themeable.
    fn default() -> Self {
        Self {
            titlebar_height: Px(36.0),
            activity_width: Px(44.0),
            tabbar_height: Px(34.0),
            statusbar_height: Px(24.0),
            tree_row_height: Px(24.0),
        }
    }
}

/// Interned styles shared by the workbench's semantic regions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChromeStyles {
    pub(crate) root: StyleId,
    pub(crate) titlebar: StyleId,
    pub(crate) title: StyleId,
    pub(crate) detail: StyleId,
    pub(crate) body: StyleId,
    pub(crate) activity: StyleId,
    pub(crate) activity_item: StyleId,
    pub(crate) explorer: StyleId,
    pub(crate) explorer_heading: StyleId,
    pub(crate) tree_row: StyleId,
    pub(crate) tree_item: StyleId,
    pub(crate) editor: StyleId,
    pub(crate) tabbar: StyleId,
    pub(crate) tab_active: StyleId,
    pub(crate) tab_inactive: StyleId,
    pub(crate) editor_surface: StyleId,
    pub(crate) code: StyleId,
    pub(crate) panel: StyleId,
    pub(crate) panel_tabs: StyleId,
    pub(crate) panel_body: StyleId,
    pub(crate) panel_label: StyleId,
    pub(crate) statusbar: StyleId,
    pub(crate) spacer: StyleId,
    pub(crate) status_item: StyleId,
}

#[derive(Clone, Copy, Debug)]
struct ChromeContainerStyles {
    root: StyleId,
    titlebar: StyleId,
    body: StyleId,
    activity: StyleId,
    explorer: StyleId,
    tree_row: StyleId,
    editor: StyleId,
    tabbar: StyleId,
    editor_surface: StyleId,
    panel: StyleId,
    panel_tabs: StyleId,
    panel_body: StyleId,
    statusbar: StyleId,
    spacer: StyleId,
}

/// Groups the workspace shell styles so registration order remains explicit.
#[derive(Clone, Copy, Debug)]
struct ChromeShellContainers {
    root: StyleId,
    titlebar: StyleId,
    body: StyleId,
    activity: StyleId,
    explorer: StyleId,
    tree_row: StyleId,
}

/// Groups editor and bottom-panel surfaces for the assembled chrome snapshot.
#[derive(Clone, Copy, Debug)]
struct ChromeEditorPanelContainers {
    editor: StyleId,
    tabbar: StyleId,
    editor_surface: StyleId,
    panel: StyleId,
    panel_tabs: StyleId,
    panel_body: StyleId,
}

/// Groups the status row and its flexible trailing spacer.
#[derive(Clone, Copy, Debug)]
struct ChromeStatusContainers {
    statusbar: StyleId,
    spacer: StyleId,
}

#[derive(Clone, Copy, Debug)]
struct ChromeTextStyles {
    title: StyleId,
    detail: StyleId,
    activity_item: StyleId,
    explorer_heading: StyleId,
    tree_item: StyleId,
    tab_active: StyleId,
    tab_inactive: StyleId,
    code: StyleId,
    panel_label: StyleId,
    status_item: StyleId,
}

/// Registers compact colors and dimensions once for both native and headless frames.
pub(crate) fn register_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    font_size: Px,
) -> Result<ChromeStyles, RegisterError> {
    let tokens = WorkbenchLayoutTokens::default();
    let containers = register_containers(setup, tokens, font_size)?;
    let text = register_text_styles(setup, font_size)?;
    Ok(ChromeStyles {
        root: containers.root,
        titlebar: containers.titlebar,
        title: text.title,
        detail: text.detail,
        body: containers.body,
        activity: containers.activity,
        activity_item: text.activity_item,
        explorer: containers.explorer,
        explorer_heading: text.explorer_heading,
        tree_row: containers.tree_row,
        tree_item: text.tree_item,
        editor: containers.editor,
        tabbar: containers.tabbar,
        tab_active: text.tab_active,
        tab_inactive: text.tab_inactive,
        editor_surface: containers.editor_surface,
        code: text.code,
        panel: containers.panel,
        panel_tabs: containers.panel_tabs,
        panel_body: containers.panel_body,
        panel_label: text.panel_label,
        statusbar: containers.statusbar,
        spacer: containers.spacer,
        status_item: text.status_item,
    })
}

/// Interns shared container styles in stable shell, editor, and status order.
fn register_containers(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    tokens: WorkbenchLayoutTokens,
    font_size: Px,
) -> Result<ChromeContainerStyles, RegisterError> {
    let shell = register_shell_containers(setup, tokens, font_size)?;
    let editor_panel = register_editor_panel_containers(setup, tokens, font_size)?;
    let status = register_status_containers(setup, tokens)?;
    Ok(ChromeContainerStyles {
        root: shell.root,
        titlebar: shell.titlebar,
        body: shell.body,
        activity: shell.activity,
        explorer: shell.explorer,
        tree_row: shell.tree_row,
        editor: editor_panel.editor,
        tabbar: editor_panel.tabbar,
        editor_surface: editor_panel.editor_surface,
        panel: editor_panel.panel,
        panel_tabs: editor_panel.panel_tabs,
        panel_body: editor_panel.panel_body,
        statusbar: status.statusbar,
        spacer: status.spacer,
    })
}

/// Registers the root and navigation regions before their editor content is added.
fn register_shell_containers(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    tokens: WorkbenchLayoutTokens,
    font_size: Px,
) -> Result<ChromeShellContainers, RegisterError> {
    Ok(ChromeShellContainers {
        root: container(
            setup,
            column(grow(), grow(), Px(0.0)),
            rgb(11, 14, 20),
            font_size,
        )?,
        titlebar: container_with_border(
            setup,
            row(grow(), Sizing::Fixed(tokens.titlebar_height), Px(16.0)).with_gap(Px(16.0)),
            rgb(17, 21, 32),
            font_size,
            Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
        )?,
        body: container(
            setup,
            row(grow(), grow_min_zero(), Px(0.0)),
            rgb(11, 14, 20),
            font_size,
        )?,
        activity: container_with_border(
            setup,
            column(Sizing::Fixed(tokens.activity_width), grow(), Px(8.0))
                .with_gap(Px(10.0))
                .with_align_items(AlignItems::Center),
            rgb(17, 21, 32),
            font_size,
            Edges::new(Px(0.0), Px(1.0), Px(0.0), Px(0.0)),
        )?,
        explorer: container_with_border(
            setup,
            LayoutStyle::new()
                .with_display(DisplayMode::Scroll)
                .with_width(Sizing::Fixed(Px(248.0)))
                .with_height(grow_min_zero())
                .with_padding(Edges::all(Px(12.0)))
                .with_gap(Px(4.0)),
            rgb(19, 26, 38),
            font_size,
            Edges::new(Px(0.0), Px(1.0), Px(0.0), Px(0.0)),
        )?,
        tree_row: container(
            setup,
            row(grow(), Sizing::Fixed(tokens.tree_row_height), Px(2.0)),
            Color::TRANSPARENT,
            font_size,
        )?,
    })
}

/// Registers editor and bottom-panel surfaces after the shell regions.
fn register_editor_panel_containers(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    tokens: WorkbenchLayoutTokens,
    font_size: Px,
) -> Result<ChromeEditorPanelContainers, RegisterError> {
    Ok(ChromeEditorPanelContainers {
        editor: container(
            setup,
            column(grow(), grow_min_zero(), Px(0.0)),
            rgb(11, 14, 20),
            font_size,
        )?,
        tabbar: container_with_border(
            setup,
            row(grow(), Sizing::Fixed(tokens.tabbar_height), Px(12.0)).with_gap(Px(16.0)),
            rgb(17, 21, 32),
            font_size,
            Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
        )?,
        editor_surface: container(
            setup,
            column(grow(), grow_min_zero(), Px(20.0)).with_gap(Px(4.0)),
            rgb(11, 14, 20),
            font_size,
        )?,
        panel: container_with_border(
            setup,
            column(grow(), Sizing::Fixed(Px(148.0)), Px(0.0)),
            rgb(17, 21, 32),
            font_size,
            Edges::new(Px(1.0), Px(0.0), Px(0.0), Px(0.0)),
        )?,
        panel_tabs: container_with_border(
            setup,
            row(grow(), Sizing::Fixed(Px(32.0)), Px(12.0)).with_gap(Px(16.0)),
            rgb(19, 26, 38),
            font_size,
            Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
        )?,
        panel_body: container(
            setup,
            column(grow(), grow_min_zero(), Px(12.0)),
            rgb(17, 21, 32),
            font_size,
        )?,
    })
}

/// Registers the status row with a separate flexible spacer for its trailing content.
fn register_status_containers(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    tokens: WorkbenchLayoutTokens,
) -> Result<ChromeStatusContainers, RegisterError> {
    Ok(ChromeStatusContainers {
        statusbar: container_with_border(
            setup,
            row(grow(), Sizing::Fixed(tokens.statusbar_height), Px(12.0)).with_gap(Px(16.0)),
            rgb(31, 42, 58),
            Px(12.0),
            Edges::new(Px(1.0), Px(0.0), Px(0.0), Px(0.0)),
        )?,
        spacer: intern(
            setup,
            StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow())),
        )?,
    })
}

/// Interns every foreground style after the shared container palette has been registered.
fn register_text_styles(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    font_size: Px,
) -> Result<ChromeTextStyles, RegisterError> {
    Ok(ChromeTextStyles {
        title: text(setup, rgb(244, 247, 252), Px(15.0))?,
        detail: text(setup, rgb(185, 194, 210), font_size)?,
        activity_item: text(setup, rgb(145, 158, 180), Px(12.0))?,
        explorer_heading: text(setup, rgb(232, 237, 246), Px(13.0))?,
        tree_item: text(setup, rgb(165, 177, 197), Px(13.0))?,
        tab_active: text(setup, rgb(235, 240, 248), Px(13.0))?,
        tab_inactive: text(setup, rgb(139, 151, 171), Px(13.0))?,
        code: text(setup, rgb(220, 227, 237), font_size)?,
        panel_label: text(setup, rgb(174, 185, 202), Px(13.0))?,
        status_item: text(setup, rgb(238, 242, 248), Px(12.0))?,
    })
}

/// Creates a checked container style with explicit growth and one shared surface color.
fn container(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    layout: LayoutStyle,
    background: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    container_with_border(setup, layout, background, font_size, Edges::all(Px(0.0)))
}

/// Adds subtle hairline borders to structural chrome regions without altering their fill.
fn container_with_border(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    layout: LayoutStyle,
    background: Color,
    font_size: Px,
    border_widths: Edges<Px>,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(rgb(230, 234, 242)))
                .with_border_color(ColorVal::literal(rgb(32, 42, 58)))
                .with_border_widths(border_widths)
                .with_font_size(font_size),
        ),
    )
}

/// Creates a foreground-only text style so glyphs add no background quads.
fn text(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size),
        ),
    )
}

/// Translates style validation errors into the application registration contract.
fn intern(
    setup: &mut AppSetup<'_, ValueState<()>, ()>,
    style: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(style)
        .map_err(|_| RegisterError::RegistryFull)
}

/// Builds a row layout with a fixed vertical size and centered baseline alignment.
fn row(width: Sizing, height: Sizing, horizontal_padding: Px) -> LayoutStyle {
    LayoutStyle::new()
        .with_display(DisplayMode::FlexRow)
        .with_width(width)
        .with_height(height)
        .with_padding(Edges::new(
            Px(0.0),
            horizontal_padding,
            Px(0.0),
            horizontal_padding,
        ))
        .with_align_items(AlignItems::Center)
}

/// Builds a column layout with a fixed padding grid and stretch alignment.
fn column(width: Sizing, height: Sizing, padding: Px) -> LayoutStyle {
    LayoutStyle::new()
        .with_display(DisplayMode::FlexCol)
        .with_width(width)
        .with_height(height)
        .with_padding(Edges::all(padding))
        .with_align_items(AlignItems::Stretch)
}

/// Returns equal-weight growth for the flexible workbench regions.
const fn grow() -> Sizing {
    Sizing::Grow {
        weight: 1.0,
        min: None,
        max: None,
    }
}

/// Allows a flexible region to collapse below its content so fixed chrome stays visible.
const fn grow_min_zero() -> Sizing {
    Sizing::Grow {
        weight: 1.0,
        min: Some(Px(0.0)),
        max: None,
    }
}

/// Creates a premultiplied opaque sRGB color from its byte channels.
const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgba8_unpremultiplied(red, green, blue, 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps the five product dimensions exact in logical pixels.
    #[test]
    fn restrained_chrome_tokens_match_product_baseline() {
        let tokens = WorkbenchLayoutTokens::default();
        assert_eq!(tokens.titlebar_height, Px(36.0));
        assert_eq!(tokens.activity_width, Px(44.0));
        assert_eq!(tokens.tabbar_height, Px(34.0));
        assert_eq!(tokens.statusbar_height, Px(24.0));
        assert_eq!(tokens.tree_row_height, Px(24.0));
    }
}
