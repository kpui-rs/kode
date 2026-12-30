// @author kongweiguang
#![deny(unsafe_code)]

//! Default keyboard shortcut bindings for Kode, loaded from the bundled Windows keymap JSONC asset.

pub(crate) mod default_windows;

pub(crate) use default_windows::{
    IdeaAction, IdeaBinding, IdeaChord, IdeaKey, IdeaMods, all_bindings, command_id_for_action,
    conflicts, default_effective_keymap, effective_shortcut_for_command, lookup, shortcut_label,
};
