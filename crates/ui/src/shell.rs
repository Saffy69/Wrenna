use crate::theme::{ForgeTheme, ThemeRegistry};
use EnvironmentView as View;
use forge_app_core::{AppCore, AsyncRuntimeBridge};
use forge_common::{BackgroundTaskStatus, EnvironmentView, LayoutPreset, NotificationLevel};
use forge_storage::LayoutState;
use forge_telemetry::StartupMetrics;
use gpui::{
    AnimationExt as _, Div, FontWeight, Hsla, KeyDownEvent, MouseButton, Pixels,
    prelude::FluentBuilder,
};
use gpui::{
    App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, actions, div,
    img, px, rgb,
};
use parking_lot::Mutex;
use std::path::PathBuf;

mod appearance;
mod assistant;
mod browser;
mod chrome;
mod design;
mod edit_actions;
mod editor;
mod extensions;
mod files;
mod formatting;
mod gutter;
mod images;
mod keyboard;
mod language;
mod map;
mod menus;
mod missions;
mod navigation;
mod overlay;
mod overview;
mod pages;
mod preview;
mod profile;
mod project_tools;
mod snippets;
mod symbols;
mod team;
mod tools;
use design::*;
pub use design::{Artwork, register_fonts};
use editor::{Pane, Workspace};
pub use menus::install_desktop_menus;

const GUTTER: f32 = 1.;

fn dock_height(u: &Ui, l: &LayoutState) -> f32 {
    let h = l
        .bottom_dock_height_px
        .clamp(120., (u.height - 410.).clamp(130., 420.));
    if h == 154. && u.height < 810. {
        134.
    } else {
        h
    }
}

/// The user's dock preferences survive temporarily running out of space.
/// When both cannot fit, the most recently requested side wins.
#[derive(Debug, Clone, Copy, Default)]
struct Docks {
    sidebar: Option<f32>,
    right: Option<f32>,
    available: f32,
}

impl Docks {
    fn resolve(width: f32, layout: &LayoutState, editor: bool, prefer_right: bool) -> Self {
        let inspect = editor && layout.right_dock_open && !layout.split_active;
        let mut sidebar = layout.left_dock_open.then(|| {
            let max = if inspect && width >= 921. {
                width - 741.
            } else {
                width - 616.
            };
            // Leave proportionally more room for the editor on laptops. Once
            // resized by the user, keep that width up to the hard space limit.
            let default = LayoutState::default();
            let wanted = if layout.left_dock_width_px == default.left_dock_width_px {
                let cap = if matches!(layout.active_environment, View::Ai | View::Collaboration) {
                    240.
                } else {
                    default.left_dock_width_px
                };
                (width * 0.202).clamp(202., cap)
            } else {
                layout.left_dock_width_px
            };
            wanted.clamp(180., max.clamp(180., 460.))
        });
        if prefer_right && inspect && width - sidebar.unwrap_or(0.) - GUTTER < 740. {
            sidebar = None;
        }
        let available = width - sidebar.map_or(0., |w| w + GUTTER);
        let right = (inspect && available >= 740.).then(|| {
            let default = LayoutState::default();
            let wanted = if layout.right_dock_width_px == default.right_dock_width_px {
                (available * 0.327).clamp(292., default.right_dock_width_px)
            } else {
                layout.right_dock_width_px
            };
            wanted.clamp(270., (available - 433.).min(520.))
        });
        Self {
            sidebar,
            right,
            available,
        }
    }
}

struct HeaderLayout {
    available: f32,
    sidebar: bool,
    right: bool,
    bottom: bool,
    editor: bool,
}

/// Width in unscaled layout units, excluding the sidebar, padding and divider.
#[derive(Clone, Copy)]
struct SplitArea(f32);

impl SplitArea {
    fn new(width: f32, sidebar: Option<f32>) -> Self {
        Self((width - GUTTER - sidebar.map_or(0., |w| w + GUTTER)).max(1.))
    }

    fn ratio(self, requested: f32) -> f32 {
        let min = (280. / self.0).clamp(LayoutState::MIN_SPLIT_RATIO, 0.5);
        requested.clamp(min, 1. - min)
    }

    fn terminal_ratio(self, requested: f32) -> f32 {
        let min = (160. / self.0).clamp(0.15, 0.5);
        requested.clamp(min, 1. - min)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Sheet {
    Palette,
    Tabs,
    Shortcuts,
    Files,
    Symbols,
    GitStatus,
    Hub,
    Map,
    Diff,
    Projects,
    ProjectPath,
    NewMission,
    EditMission(i64),
    DeleteMission(i64),
    Notifications,
    Profile,
    Pro,
    Branch,
    CreateBranch,
    ConfirmBranch,
    Logs,
    Commit,
    Discard,
    Sessions,
    Connection,
    ModelId,
    AttachTab,
    SharePrompt,
    LiveSessions,
    Agent(usize),
    Metrics,
    NewFile,
    Missions,
    SaveAs,
    SaveAsAndClose,
    Run,
    LanguageSupport,
    References,
    Rename,
    ReviewEdits,
    Unsaved(Option<usize>),
    GoTo,
    SearchProject,
}
#[derive(Clone, Copy)]
enum Edge {
    Left,
    Right,
    Bottom,
    Split(SplitArea),
    Terminal(SplitArea),
}
struct Drag {
    edge: Edge,
    start: f32,
    value: f32,
    current: f32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusTarget {
    Composer,
    AssistantOptions,
    Editor,
}

#[derive(Default)]
struct Session {
    sheet: Option<Sheet>,
    project_path_error: Option<String>,
    sheet_origin: Option<(View, gpui::WeakFocusHandle)>,
    draft: String,
    field: Option<gpui::Entity<gpui_component::input::InputState>>,
    restore_shell_focus: bool,
    prompt: assistant::Message,
    composer: Option<gpui::Entity<gpui_component::input::TextareaState>>,
    chats: assistant::Chats,
    other_chats: std::collections::HashMap<Option<PathBuf>, assistant::Chats>,
    missions: missions::Drafts,
    mission_scroll: gpui::ScrollHandle,
    assistant: usize,
    show_assistant: bool,
    prefer_right: bool,
    docks: Docks,
    preview_expanded: bool,
    slide: usize,
    browser: Option<browser::Browser>,
    list_files: bool,
    browser_scale: i32,
    sort_files: bool,
    outline: navigation::Outline,
    dock: project_tools::Dock,
    hub: profile::Hub,
    map: map::ProjectMap,
    selected: usize,
    picker_scroll: gpui::UniformListScrollHandle,
    shortcut_scroll: gpui::ScrollHandle,
    keyboard: keyboard::Keyboard,
    focus_request: Option<FocusTarget>,
    composer_focused: bool,
    compact_prompt: bool,
    extensions: extensions::Extensions,
    preferences_scroll: gpui::ScrollHandle,
    permissions: [bool; 2],
    tool_access: [bool; 8],
    models: assistant::Models,
    connection: Option<assistant::Setup>,
    vault_busy: bool,
    offline: bool,
    wrap: bool,
    formatting: bool,
    jump: Option<(u32, u32)>,
    search: files::Search,
    navigator: navigation::Navigator,
    last_editor: Option<gpui::EntityId>,
    last_view: Option<View>,
    chat_visible: bool,
    drag: Option<Drag>,
    terminal_ratio: Option<f32>,
    no_motion: bool,
}

impl Session {
    fn can_restore_focus(&self, origin: View, active: View) -> bool {
        origin == active && self.focus_request.is_none() && self.jump.is_none()
    }
}

use std::sync::Arc;
use std::time::Duration;

actions!(
    forge,
    [
        ToggleCommandPalette,
        SwitchMissionControl,
        SwitchEditor,
        SwitchAi,
        SwitchCollaboration,
        SwitchModelCockpit,
        SwitchExtensions,
        NextSessionControl,
        PreviousSessionControl,
        NextExtensionControl,
        PreviousExtensionControl,
        ToggleTheme,
        ToggleGlassMode,
        ToggleLeftDock,
        ToggleRightDock,
        ToggleBottomDock,
        ToggleSplitPanel,
        NextPaletteItem,
        PrevPaletteItem,
        RunSelectedPaletteItem,
        FindReferences,
        RenameSymbol,
    ]
);

pub fn bind_default_keys(cx: &mut App) {
    // Keep Control shortcuts on every platform and mirror the workspace
    // bindings on Command on macOS, including when a text control is active.
    macro_rules! workbench {
        ($($chord:literal => $action:ident),* $(,)?) => {
            cx.bind_keys([$(KeyBinding::new(concat!("ctrl-", $chord), $action, None)),*]);
            if cx.platform_info().os == gpui::OperatingSystem::Mac {
                cx.bind_keys([$(KeyBinding::new(concat!("cmd-", $chord), $action, None)),*]);
            }
        };
    }
    workbench!(
        "k" => ToggleCommandPalette,
        "shift-p" => ToggleCommandPalette,
        "1" => SwitchMissionControl,
        "2" => SwitchEditor,
        "3" => SwitchAi,
        "4" => SwitchCollaboration,
        "5" => SwitchModelCockpit,
        "6" => SwitchExtensions,
        "shift-t" => ToggleTheme,
        "shift-g" => ToggleGlassMode,
        "b" => ToggleLeftDock,
        "shift-b" => ToggleRightDock,
        "j" => ToggleBottomDock,
        "\\" => ToggleSplitPanel,
    );
    cx.bind_keys([
        KeyBinding::new("tab", NextSessionControl, Some("LiveSessions")),
        KeyBinding::new("shift-tab", PreviousSessionControl, Some("LiveSessions")),
        KeyBinding::new("tab", NextExtensionControl, Some("Extensions")),
        KeyBinding::new("shift-tab", PreviousExtensionControl, Some("Extensions")),
        KeyBinding::new("down", NextPaletteItem, Some("CommandPalette")),
        KeyBinding::new("up", PrevPaletteItem, Some("CommandPalette")),
        KeyBinding::new("enter", RunSelectedPaletteItem, Some("CommandPalette")),
        KeyBinding::new("escape", ToggleCommandPalette, Some("CommandPalette")),
    ]);
}

pub struct ForgeShell {
    core: Arc<Mutex<AppCore>>,
    runtime: Arc<AsyncRuntimeBridge>,
    themes: ThemeRegistry,
    metrics: Arc<Mutex<StartupMetrics>>,
    focus_handle: FocusHandle,
    options_focus: FocusHandle,
    ui: Session,
    profile: profile::Profile,
    workspace: Workspace,
    manager: team::Manager,
    team: team::Team,
    parked_teams: team::Parked,
    project: project_tools::ProjectTools,
    language: language::Language,
    first_frame_logged: bool,
    _keyboard_listener: gpui::Subscription,
}

impl ForgeShell {
    /// Select a file in the newly opened project using the editor's ordinary
    /// path checks and saved pane layout, before the first frame is rendered.
    pub fn open_startup_file(&mut self, relative: &std::path::Path) {
        self.workspace.select(relative, false);
        self.workspace.reveal_current();
    }

    pub fn new(
        core: Arc<Mutex<AppCore>>,
        runtime: Arc<AsyncRuntimeBridge>,
        metrics: Arc<Mutex<StartupMetrics>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let workspace = Workspace::from_core(&core);
        cx.on_release(|shell, _| shell.workspace.save(&shell.core))
            .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1800))
                    .await;
                if this
                    .update(cx, |s, cx| {
                        let view = s.core.lock().layout().active_environment;
                        if view == View::Collaboration {
                            s.sync_team(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let themes_dir = core.lock().paths().themes_dir.clone();
        let listener = cx.listener(Self::intercept_keyboard);
        let keyboard_listener = cx.intercept_keystrokes(listener);
        let (wrap, no_motion, prefs) = {
            let state = core.lock();
            (
                state.config().word_wrap,
                state.config().reduce_motion,
                state.config().keyboard.clone(),
            )
        };
        let mut shell = Self {
            core,
            runtime,
            themes: ThemeRegistry::load(&themes_dir),
            metrics,
            focus_handle: cx.focus_handle(),
            options_focus: cx.focus_handle(),
            ui: Session {
                wrap,
                no_motion,
                keyboard: keyboard::Keyboard {
                    prefs,
                    ..Default::default()
                },
                permissions: [true, false],
                ..Default::default()
            },
            profile: profile::Profile::default(),
            workspace,
            manager: Default::default(),
            team: team::Team::default(),
            parked_teams: Default::default(),
            project: Default::default(),
            language: Default::default(),
            first_frame_logged: false,
            _keyboard_listener: keyboard_listener,
        };
        if shell.workspace.root.is_none() {
            shell.open(Some(Sheet::Projects));
        }
        shell.load_extensions(cx);
        shell
    }

    fn sierra_example(&self) -> bool {
        self.workspace
            .is_installed_sierra(&self.core.lock().paths().data_dir)
    }

    fn current_theme(&self) -> ForgeTheme {
        let core = self.core.lock();
        self.themes
            .resolve(&core.config().theme, core.is_glass_mode())
    }

    fn run_command(&mut self, command_id: &str, cx: &mut Context<Self>) {
        if command_id.starts_with("env.")
            || command_id.starts_with("layout.")
            || command_id == "workspace.open_current"
        {
            self.ui.browser = None;
            self.ui.preview_expanded = false;
        }
        let mut reveal = false;
        match command_id {
            "dock.toggle_left" if self.ui.last_view == Some(View::Extensions) => {
                self.ui.extensions.toggle_catalog();
                self.open(None);
                cx.notify();
                return;
            }
            "dock.toggle_left" => {
                self.ui.prefer_right = false;
                reveal =
                    self.ui.docks.sidebar.is_none() && self.core.lock().layout().left_dock_open;
                self.ui.preview_expanded = false;
            }
            "dock.toggle_right" if self.ui.last_view == Some(View::Ai) => {
                self.ui.chats.context = !self.ui.chats.context;
                cx.notify();
                return;
            }
            "dock.toggle_right" => {
                self.ui.prefer_right = true;
                self.ui.preview_expanded = false;
                let core = self.core.lock();
                let layout = core.layout();
                reveal = layout.active_environment == View::Editor
                    && !layout.split_active
                    && self.ui.browser.is_none()
                    && layout.right_dock_open
                    && self.ui.docks.right.is_none();
            }
            "dock.toggle_bottom" => self.ui.preview_expanded = false,
            "layout.preset.editor" => {
                self.ui.show_assistant = false;
                self.ui.prefer_right = true;
            }
            _ => {}
        }
        if command_id == "palette.toggle" {
            self.open((self.ui.sheet != Some(Sheet::Palette)).then_some(Sheet::Palette));
            cx.notify();
            return;
        }
        self.open(None);
        match command_id {
            "env.ai" if self.agent_review_label().is_some() => self.ui.show_chat(),
            "env.ai" => self.ui.focus_assistant(),
            "env.editor" => self.ui.focus_request = Some(FocusTarget::Editor),
            _ => {}
        }
        if reveal {
            cx.notify();
            return;
        }
        if command_id == "diagnostics.ping_task" {
            self.open(Some(Sheet::Logs));
            self.trigger_health_check(cx);
            return;
        }
        if command_id == "language.support" {
            self.open(Some(Sheet::LanguageSupport));
            cx.notify();
            return;
        }
        if command_id == "workspace.open_current" {
            if self.block_switch() {
                cx.notify();
                return;
            }
            self.workspace.save(&self.core);
        }
        let result = if command_id == "theme.toggle" {
            let light = self.current_theme().appearance == crate::ThemeAppearance::Light;
            self.core.lock().toggle_theme_from(light).map(|()| true)
        } else {
            self.core.lock().execute_command(command_id)
        };
        if command_id == "workspace.open_current" && result.is_ok() {
            self.workspace = Workspace::from_core(&self.core);
            // The previous composer or editor may be parked or dropped.
            // Keep shortcuts routed through this shell after the picker closes.
            self.ui.sheet_origin = None;
            self.ui.restore_shell_focus = true;
            if self.ui.last_view == Some(View::Ai) {
                self.ui.focus_assistant();
            }
        }
        self.workspace
            .set_split(self.core.lock().layout().split_active);
        if let Err(error) = result {
            self.open(Some(Sheet::Notifications));
            self.core.lock().push_notification(
                NotificationLevel::Error,
                format!("Command failed: {command_id}"),
                Some(error.to_string()),
            );
        }
        cx.notify();
    }

    fn trigger_health_check(&mut self, cx: &mut Context<Self>) {
        let task_id = self
            .core
            .lock()
            .start_background_task("Runtime health check");
        let core = Arc::clone(&self.core);
        let runtime = Arc::clone(&self.runtime);
        cx.spawn(async move |this, cx| {
            let result = runtime
                .spawn_delay(Duration::from_millis(120))
                .await
                .map(|()| forge_telemetry::read_current_rss_kib());
            {
                let mut state = core.lock();
                match result {
                    Ok(rss) => {
                        state.update_background_task(task_id, BackgroundTaskStatus::Completed);
                        let detail = rss
                            .map(|kib| {
                                format!(
                                    "Runtime responsive · {:.1} MiB resident",
                                    kib as f64 / 1024.0
                                )
                            })
                            .unwrap_or_else(|| "Runtime responsive".into());
                        state.push_notification(
                            NotificationLevel::Success,
                            "Health check passed",
                            Some(detail),
                        );
                    }
                    Err(error) => state.update_background_task(
                        task_id,
                        BackgroundTaskStatus::Failed(error.to_string()),
                    ),
                }
            }
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    fn open(&mut self, sheet: Option<Sheet>) {
        // Transfer focus once on entry and exit. Sheets with their own
        // sets of fields manage subsequent focus changes themselves.
        if [self.ui.sheet, sheet]
            .into_iter()
            .any(|kind| matches!(kind, Some(Sheet::Connection | Sheet::Map | Sheet::Hub)))
        {
            self.ui.restore_shell_focus = true;
        }
        if self.ui.sheet == Some(Sheet::Map) {
            self.ui.map.finish_drag();
        }
        if self.ui.sheet == Some(Sheet::Connection) {
            self.ui.connection = None;
        }
        if self.ui.sheet == Some(Sheet::SharePrompt) {
            self.ui.models.pending = None;
        }
        self.language.close_sheet();
        if self.ui.sheet == Some(Sheet::LiveSessions) {
            self.manager.dismiss();
            self.ui.restore_shell_focus = true;
        }
        if self.ui.sheet == Some(Sheet::Profile) || sheet == Some(Sheet::Profile) {
            self.profile.reset();
        }
        if sheet.is_some() {
            self.ui.chats.menu = false;
        }
        self.ui.navigator = Default::default();
        self.ui.search = Default::default();
        // A picker may lead to a non-text surface (an image, an empty
        // editor or a settings page) with no other input to take focus.
        if self.ui.field.take().is_some() {
            self.ui.restore_shell_focus = true;
        }
        let closing_agent = matches!(
            self.ui.sheet,
            Some(Sheet::Agent(_) | Sheet::Sessions | Sheet::ModelId | Sheet::Connection)
        ) && sheet.is_none();
        self.ui.missions.error = None;
        self.ui.project_path_error = None;
        if sheet == Some(Sheet::Missions) {
            self.reload_missions();
        }
        self.ui.sheet = sheet;
        self.ui.draft.clear();
        self.ui.selected = 0;
        self.ui.picker_scroll = Default::default();
        self.ui.shortcut_scroll = Default::default();
        self.ui.keyboard.reset_sheet();
        self.ui.focus_request = closing_agent.then_some(FocusTarget::AssistantOptions);
        self.core
            .lock()
            .set_palette_open(sheet == Some(Sheet::Palette));
    }
    fn resize(&self, u: &Ui, edge: Edge, value: f32, cx: &mut Context<Self>) -> Div {
        let horizontal = matches!(edge, Edge::Bottom);
        let drag = div()
            .absolute()
            .when(horizontal, |d| {
                d.top(u.p(-3.))
                    .w_full()
                    .h(u.p(7.))
                    .cursor(gpui::CursorStyle::ResizeRow)
            })
            .when(!horizontal, |d| {
                d.left(u.p(-3.))
                    .h_full()
                    .w(u.p(7.))
                    .cursor(gpui::CursorStyle::ResizeColumn)
            })
            .hover(|s| s.bg(u.accent_primary.opacity(0.24)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &gpui::MouseDownEvent, _, cx| {
                    if matches!(edge, Edge::Split(_) | Edge::Terminal(_)) && e.click_count == 2 {
                        s.persist_resize(edge, 0.5, cx);
                        return;
                    }
                    let start = if horizontal {
                        e.position.y
                    } else {
                        e.position.x
                    };
                    s.ui.drag = Some(Drag {
                        edge,
                        start: start.into(),
                        value,
                        current: value,
                    });
                }),
            );
        div()
            .flex_none()
            .relative()
            .bg(u.border_subtle)
            .when(horizontal, |d| d.w_full().h(u.p(GUTTER)))
            .when(!horizontal, |d| d.h_full().w(u.p(GUTTER)))
            .child(gpui::deferred(drag).with_priority(1))
    }
    fn workbench(&self, u: &Ui, l: &LayoutState, cx: &mut Context<Self>) -> Div {
        let active = l.active_environment;
        let editor = active == View::Editor && self.ui.browser.is_none();
        let split = l.split_active && editor;
        let Docks {
            sidebar,
            available,
            right,
        } = self.ui.docks;
        let mut top = row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden();
        top = match active {
            View::Extensions => return self.extensions_workspace(u, cx),
            View::Settings | View::ModelCockpit => top.child(self.preferences(u, active, cx)),
            View::MissionControl => top.child(self.mission_control(u, available, cx)),
            View::Collaboration => top.child(self.team_view(u, cx)),
            View::Ai => top.child(self.assistant(u, true, available, cx)),
            View::Editor if self.ui.browser.is_some() => {
                top.child(self.file_browser(u, available, cx))
            }
            View::Editor => {
                let mut code = col().flex_1().h_full().bg(u.bg_canvas);
                let mut panes = row().flex_1().min_h_0().w_full();
                if split {
                    let area = SplitArea::new(u.width, sidebar);
                    let ratio = area.ratio(l.split_ratio);
                    let left = self.editor(u, Pane::Left, area.0 * ratio, cx);
                    panes = panes
                        .child(
                            row()
                                .flex_none()
                                .h_full()
                                .w(u.p(area.0 * ratio))
                                .child(left),
                        )
                        .child(self.resize(u, Edge::Split(area), ratio, cx))
                        .child(self.editor(u, Pane::Right, area.0 * (1. - ratio), cx));
                } else {
                    let width = available - right.map_or(0., |w| w + GUTTER);
                    panes = panes.child(self.editor(u, Pane::Left, width, cx));
                }
                code = code.child(panes);
                if l.bottom_dock_open {
                    let h = dock_height(u, l);
                    code = code
                        .child(self.resize(u, Edge::Bottom, h, cx))
                        .child(self.tools(u, h, cx));
                }
                if let Some(w) = right {
                    let expand = self.ui.preview_expanded && !self.ui.show_assistant;
                    if !expand {
                        top = top.child(code).child(self.resize(u, Edge::Right, w, cx));
                    }
                    top.child(self.right_panel(u, if expand { available } else { w }, cx))
                } else {
                    top.child(code)
                }
            }
        };
        let mut root = row().size_full().min_h_0().min_w_0();
        if let Some(w) = sidebar {
            root = root
                .child(self.sidebar(u, active, w, cx))
                .child(self.resize(u, Edge::Left, w, cx));
        }
        if matches!(active, View::Collaboration | View::Ai) {
            return root.child(top.h_full());
        }
        let context = HeaderLayout {
            available,
            sidebar: sidebar.is_some(),
            right: right.is_some(),
            bottom: l.bottom_dock_open && editor,
            editor,
        };
        root.child(
            col()
                .flex_1()
                .h_full()
                .child(self.header(u, context, cx))
                .child(top)
                .child(self.status(u, available, cx)),
        )
    }
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.ui.drag.take() else { return };
        if d.current != d.value {
            self.persist_resize(d.edge, d.current, cx);
        }
    }
    fn persist_resize(&mut self, edge: Edge, value: f32, cx: &mut Context<Self>) {
        let mut core = self.core.lock();
        let result = match edge {
            Edge::Left => {
                let old = core.layout().left_dock_width_px;
                core.adjust_left_dock_width(value - old)
            }
            Edge::Right => {
                let old = core.layout().right_dock_width_px;
                core.adjust_right_dock_width(value - old)
            }
            Edge::Bottom => {
                let old = core.layout().bottom_dock_height_px;
                core.adjust_bottom_dock_height(value - old)
            }
            Edge::Split(_) => core.set_split_ratio(value),
            Edge::Terminal(_) => {
                // Like the PTYs, this split only lives for the current window.
                self.ui.terminal_ratio = Some(value);
                Ok(())
            }
        };
        if let Err(e) = result {
            core.push_notification(NotificationLevel::Error, e.to_string(), None);
        }
        cx.notify()
    }
}

impl Focusable for ForgeShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
impl Render for ForgeShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            self.metrics.lock().record_first_frame();
        }
        self.release_profile_images(window);
        self.reset_tools(cx);
        self.sync_missions();
        let size = window.viewport_size();
        let insets = gpui_component::window_paddings(window);
        let mut u = Ui::new(
            self.current_theme(),
            (size.width - insets.left - insets.right).into(),
            (size.height - insets.top - insets.bottom).into(),
        );
        let (mut l, typography) = {
            let c = self.core.lock();
            (c.layout().clone(), c.config().typography.clone())
        };
        u.reduced_motion = self.ui.no_motion || cx.reduce_motion();
        u.type_scale = (typography.ui_font_size_px / 13.5).clamp(0.9, 1.3);
        // Follow the new default on installations with the original generated config.
        let font = match typography.ui_font_family.as_str() {
            "Noto Sans" | "" => "Inter".to_owned(),
            _ => typography.ui_font_family,
        };
        if let Some(d) = &self.ui.drag {
            match d.edge {
                Edge::Left => l.left_dock_width_px = d.current,
                Edge::Right => l.right_dock_width_px = d.current,
                Edge::Bottom => l.bottom_dock_height_px = d.current,
                Edge::Split(_) => l.split_ratio = d.current,
                Edge::Terminal(_) => {}
            }
        }
        let editor = l.active_environment == View::Editor && self.ui.browser.is_none();
        self.ui.docks = Docks::resolve(u.width, &l, editor, self.ui.prefer_right);
        // Give the conversation more room than the preview while respecting
        // explicit dock sizes and the minimum editor width.
        if self.ui.show_assistant
            && l.right_dock_width_px == LayoutState::default().right_dock_width_px
            && let Some(w) = &mut self.ui.docks.right
        {
            *w = (*w).max(
                (self.ui.docks.available * 0.397)
                    .min(438.)
                    .min(self.ui.docks.available - 434.),
            );
        }
        if self.ui.docks.right.is_none() {
            self.ui.preview_expanded = false;
        }
        u.apply_appearance(window, cx);
        // The component frame rounds client-decorated, untiled edges only.
        // Match its inner surfaces because GPUI's content mask is rectangular.
        u.corners = gpui_component::window_corner_radii(window, cx);
        let chat = l.active_environment == View::Collaboration
            && !self.team.in_meeting()
            && self.ui.sheet.is_none();
        // Keep the original input through nested sheets. A picker may instead
        // open a file, change the workspace or request another focus target.
        if self.ui.sheet.is_some() && self.ui.sheet_origin.is_none() {
            let origin = window
                .focused(cx)
                .unwrap_or_else(|| self.focus_handle.clone());
            self.ui.sheet_origin = Some((l.active_environment, origin.downgrade()));
        }
        if self.ui.last_view != Some(l.active_environment)
            || self.ui.chat_visible != chat
            || self.ui.restore_shell_focus
        {
            if self.ui.last_view != Some(l.active_environment) {
                if self.ui.last_view.is_none() && l.active_environment == View::Ai {
                    self.ui.focus_assistant();
                }
                self.ui.chats.menu = false;
                if l.active_environment == View::ModelCockpit
                    || self.ui.last_view == Some(View::ModelCockpit)
                {
                    self.ui.chats.option = None;
                    self.ui.chats.options_scroll.scroll_to_item(0);
                }
                self.ui.chats.find = self.ui.chats.history;
            }
            self.focus_handle.focus(window, cx);
            self.ui.restore_shell_focus = false;
            self.ui.last_view = Some(l.active_environment);
        }
        if self.ui.sheet.is_none()
            && let Some((view, origin)) = self.ui.sheet_origin.take()
            && self.ui.can_restore_focus(view, l.active_environment)
            && let Some(handle) = origin.upgrade()
            && handle != self.focus_handle
            && handle.is_rendered(window)
        {
            handle.focus(window, cx);
            // Keep the selected channel or thread input rather than choosing
            // the default composer again on return from a sheet.
            self.ui.chat_visible = chat;
        }
        if l.active_environment == View::Collaboration {
            self.prepare_team(window, cx);
        }
        self.ui.chat_visible = chat;
        if editor
            && l.bottom_dock_open
            && self.workspace.root.is_some()
            && !self.ui.preview_expanded
            && matches!(
                self.ui.dock,
                project_tools::Dock::Terminal | project_tools::Dock::Tasks
            )
        {
            if self.ui.dock == project_tools::Dock::Terminal {
                self.prepare_pty(&u, dock_height(&u, &l), window, cx);
            } else {
                self.prepare_terminal(window, cx);
            }
        } else if self.terminal_focused(window, cx) {
            self.focus_handle.focus(window, cx);
            self.ui.last_editor = None;
        }
        self.prepare_composer(l.active_environment, &u, window, cx);
        self.prepare_editors(l.active_environment, &u, window, cx);
        self.dispatch_pending_editor_command(window, cx);
        self.ui.focus_request = None;
        self.prepare_extensions(l.active_environment, &u, window, cx);
        self.prepare_field(window, cx);
        self.prepare_navigation(cx);
        self.prepare_outline(cx);
        self.prepare_language(window, cx);
        let scale = u.scale;
        let mut root = col()
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(font)
            .bg(u.bg_rail)
            .rounded_tl(u.corners.top_left)
            .rounded_tr(u.corners.top_right)
            .rounded_bl(u.corners.bottom_left)
            .rounded_br(u.corners.bottom_right)
            .text_color(u.text_primary)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &menus::MinimizeForge, window, _| {
                window.minimize_window();
            }))
            .capture_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(move |s, e: &gpui::MouseMoveEvent, _, cx| {
                if let Some(d) = &mut s.ui.drag {
                    if !e.dragging() {
                        s.end_drag(cx);
                        return;
                    }
                    let pos = if matches!(d.edge, Edge::Bottom) {
                        e.position.y
                    } else {
                        e.position.x
                    };
                    let diff = (f32::from(pos) - d.start) / scale;
                    d.current = match d.edge {
                        Edge::Left => (d.value + diff).clamp(180., 460.),
                        Edge::Right => (d.value - diff).clamp(270., 520.),
                        Edge::Bottom => (d.value - diff).clamp(120., 420.),
                        Edge::Split(area) => area.ratio(d.value + diff / area.0),
                        Edge::Terminal(area) => area.terminal_ratio(d.value + diff / area.0),
                    };
                    cx.notify()
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, cx| s.end_drag(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, cx| s.end_drag(cx)));
        // A sheet may contain an unsaved draft or a confirmation. Its key
        // handler owns navigation until it closes, even for GPUI actions.
        if self.ui.sheet.is_none() {
            macro_rules! bind {
                ($($event:ty => $id:literal),* $(,)?) => {
                    $(root = root.on_action(cx.listener(|s, _: &$event, _, cx| s.run_command($id, cx)));)*
                };
            }
            bind!(
                menus::ShowSettings => "env.settings",
                ToggleCommandPalette => "palette.toggle",
                SwitchMissionControl => "env.mission_control",
                SwitchEditor => "env.editor",
                SwitchAi => "env.ai",
                SwitchCollaboration => "env.collaboration",
                SwitchModelCockpit => "env.model_cockpit",
                SwitchExtensions => "env.extensions",
                ToggleTheme => "theme.toggle",
                ToggleGlassMode => "theme.toggle_glass",
                ToggleLeftDock => "dock.toggle_left",
                ToggleBottomDock => "dock.toggle_bottom",
                ToggleRightDock => "dock.toggle_right",
                ToggleSplitPanel => "layout.toggle_split",
            );
            root = root
                .on_action(cx.listener(|s, _: &FindReferences, window, cx| {
                    s.language_command("editor.references", window, cx)
                }))
                .on_action(cx.listener(|s, _: &RenameSymbol, window, cx| {
                    s.language_command("editor.rename", window, cx)
                }))
                .on_action(cx.listener(|s, _: &menus::OpenProject, _, cx| {
                    s.open(Some(Sheet::Projects));
                    cx.notify();
                }))
                .on_action(cx.listener(|s, _: &menus::FindProjectFile, _, cx| {
                    s.switch_picker(Sheet::Files);
                    cx.notify();
                }))
                .on_action(cx.listener(|s, _: &menus::ShowShortcuts, _, cx| {
                    s.open(Some(Sheet::Shortcuts));
                    cx.notify();
                }));
        } else if self.ui.sheet.is_some_and(Sheet::is_picker) {
            root = root
                .key_context("CommandPalette")
                .on_action(cx.listener(|s, _: &NextPaletteItem, _, cx| s.move_picker("down", cx)))
                .on_action(cx.listener(|s, _: &PrevPaletteItem, _, cx| s.move_picker("up", cx)))
                .on_action(cx.listener(|s, _: &RunSelectedPaletteItem, _, cx| {
                    s.submit(cx);
                    cx.notify();
                }))
                .on_action(cx.listener(|s, _: &ToggleCommandPalette, _, cx| {
                    s.run_command("palette.toggle", cx)
                }));
        }
        if l.active_environment == View::Extensions && self.ui.sheet.is_none() {
            root = root
                .key_context("Extensions")
                .on_action(
                    cx.listener(|s, _: &NextExtensionControl, _, cx| s.extension_tab(false, cx)),
                )
                .on_action(
                    cx.listener(|s, _: &PreviousExtensionControl, _, cx| s.extension_tab(true, cx)),
                );
        }
        if self.ui.sheet == Some(Sheet::LiveSessions) {
            root = root
                .key_context("LiveSessions")
                .on_action(
                    cx.listener(|s, _: &NextSessionControl, w, cx| s.session_tab(false, w, cx)),
                )
                .on_action(
                    cx.listener(|s, _: &PreviousSessionControl, w, cx| s.session_tab(true, w, cx)),
                );
        }
        root = root.child(self.workbench(&u, &l, cx));
        if let Some(sheet) = self.ui.sheet {
            root = root.child(self.overlay(&u, sheet, cx))
        }
        // Client-decorated windows already have resize handles on untiled
        // edges. Leave those to the frame, including its rounded corners.
        if !window.is_maximized()
            && !window.is_fullscreen()
            && matches!(window.window_decorations(), gpui::Decorations::Server)
        {
            use gpui::{CursorStyle::*, ResizeEdge::*};
            for (edge, cursor, d) in [
                (Left, ResizeLeftRight, div().left_0().h_full().w(px(4.))),
                (Right, ResizeLeftRight, div().right_0().h_full().w(px(4.))),
                (Top, ResizeUpDown, div().top_0().w_full().h(px(4.))),
                (Bottom, ResizeUpDown, div().bottom_0().w_full().h(px(4.))),
                (
                    TopLeft,
                    ResizeUpLeftDownRight,
                    div().top_0().left_0().size(px(10.)),
                ),
                (
                    TopRight,
                    ResizeUpRightDownLeft,
                    div().top_0().right_0().size(px(10.)),
                ),
                (
                    BottomLeft,
                    ResizeUpRightDownLeft,
                    div().bottom_0().left_0().size(px(10.)),
                ),
                (
                    BottomRight,
                    ResizeUpLeftDownRight,
                    div().right_0().bottom_0().size(px(10.)),
                ),
            ] {
                root = root.child(
                    d.absolute()
                        .cursor(cursor)
                        .on_mouse_down(MouseButton::Left, move |_, w, _| {
                            w.start_window_resize(edge)
                        }),
                )
            }
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_focus_never_overrides_navigation_or_an_explicit_destination() {
        let mut ui = Session::default();
        for origin in [
            View::Editor,
            View::Ai,
            View::Extensions,
            View::Collaboration,
        ] {
            assert!(ui.can_restore_focus(origin, origin));
            assert!(!ui.can_restore_focus(origin, View::MissionControl));
            ui.focus_request = Some(FocusTarget::Editor);
            assert!(!ui.can_restore_focus(origin, origin));
            ui.focus_request = None;
        }
        ui.jump = Some((12, 3));
        assert!(!ui.can_restore_focus(View::Editor, View::Editor));
    }

    #[test]
    fn choosing_a_dock_at_minimum_width_preserves_the_other_dock_preference() {
        let layout = LayoutState::default();
        let width = 820. / 0.92;
        let left = Docks::resolve(width, &layout, true, false);
        let right = Docks::resolve(width, &layout, true, true);
        assert!(left.sidebar.is_some() && left.right.is_none());
        assert!(right.sidebar.is_none() && right.right.is_some());
        let wide = Docks::resolve(1448., &layout, true, true);
        assert_eq!((wide.sidebar, wide.right), (Some(262.), Some(372.)));
        for w in 895..1700 {
            let d = Docks::resolve(w as f32, &layout, true, false);
            assert!(d.available - d.right.unwrap_or(0.) - GUTTER >= 432.);
            assert!(d.sidebar.is_some());
        }
    }

    #[test]
    fn divider_tracks_available_width_and_protects_narrow_panes() {
        let full = SplitArea::new(1672., None);
        let docked = SplitArea::new(1672., Some(226.));
        assert_eq!(full.0, 1671.);
        assert_eq!(docked.0, 1444.);
        assert_eq!(docked.ratio(0.65), 0.65);

        let compact = SplitArea::new(1025., Some(226.));
        assert_eq!(compact.ratio(0.) * compact.0, 280.);
        assert_eq!(compact.ratio(1.), 1. - compact.ratio(0.));
        assert_eq!(SplitArea::new(500., None).ratio(0.7), 0.5);
    }
}
