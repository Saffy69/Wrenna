//! Native GPUI design system and application shell for Wrenna.

pub mod sample;
pub mod shell;
pub mod theme;

pub use shell::{
    ForgeShell, NextPaletteItem, PrevPaletteItem, RunSelectedPaletteItem, SwitchAi,
    SwitchCollaboration, SwitchEditor, SwitchExtensions, SwitchMissionControl, SwitchModelCockpit,
    ToggleBottomDock, ToggleCommandPalette, ToggleGlassMode, ToggleLeftDock, ToggleRightDock,
    ToggleSplitPanel, ToggleTheme,
};
pub use theme::{ForgeTheme, ThemeAppearance, ThemeRegistry};

pub use gpui_component::{Root, init as init_components};
