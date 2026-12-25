// @author kongweiguang
#![deny(unsafe_code)]

//! Default keyboard shortcut bindings for Kode (100% `IntelliJ` IDEA Windows keymap).

pub(crate) mod idea_windows;

pub(crate) use idea_windows::{
    IdeaAction, IdeaBinding, IdeaChord, IdeaKey, IdeaMods, all_bindings, conflicts, lookup,
    shortcut_label,
};
