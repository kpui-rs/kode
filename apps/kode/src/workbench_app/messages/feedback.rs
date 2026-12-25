// @author kongweiguang
#![deny(unsafe_code)]

//! Multiplexed Wave H routes for persistent `OutputHub`, `NotificationStore`, and `PluginHost` GUI.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::output::OutputChannel;

/// Typed actions for Output channel switching, Notifications drawer/toasts, and Plugin consent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackMsg {
    SwitchOutputChannel(OutputChannel),
    ClearOutputChannel,
    ToggleOutputWrap,
    ToggleOutputTail,
    ToggleNotificationsDrawer,
    DismissToast(u64),
    ClearNotifications,
    MarkNotificationsRead,
    RequestPluginEnable,
    ApprovePluginConsent,
    DenyPluginConsent,
    Noop,
}

impl FeedbackMsg {
    /// Losslessly packs a feedback message into a `u64` route payload.
    pub(crate) const fn encode(self) -> u64 {
        match self {
            Self::SwitchOutputChannel(ch) => 1 | ((ch as u64) << 8),
            Self::ClearOutputChannel => 2,
            Self::ToggleOutputWrap => 3,
            Self::ToggleOutputTail => 4,
            Self::ToggleNotificationsDrawer => 5,
            Self::DismissToast(id) => 6 | (id << 8),
            Self::ClearNotifications => 7,
            Self::MarkNotificationsRead => 8,
            Self::RequestPluginEnable => 9,
            Self::ApprovePluginConsent => 10,
            Self::DenyPluginConsent => 11,
            Self::Noop => 0,
        }
    }

    /// Decodes a `u64` route payload back into a typed [`FeedbackMsg`].
    pub(crate) const fn decode(raw: u64) -> Self {
        let tag = raw & 0xff;
        let arg = raw >> 8;
        match tag {
            1 => {
                let ch = match arg {
                    0 => OutputChannel::Git,
                    1 => OutputChannel::Lsp,
                    2 => OutputChannel::Search,
                    3 => OutputChannel::Tasks,
                    4 => OutputChannel::PluginHost,
                    _ => OutputChannel::System,
                };
                Self::SwitchOutputChannel(ch)
            }
            2 => Self::ClearOutputChannel,
            3 => Self::ToggleOutputWrap,
            4 => Self::ToggleOutputTail,
            5 => Self::ToggleNotificationsDrawer,
            6 => Self::DismissToast(arg),
            7 => Self::ClearNotifications,
            8 => Self::MarkNotificationsRead,
            9 => Self::RequestPluginEnable,
            10 => Self::ApprovePluginConsent,
            11 => Self::DenyPluginConsent,
            _ => Self::Noop,
        }
    }
}

/// Registers the single multiplexed feedback route into `AppSetup`.
pub(crate) fn register_feedback_route(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<Route<u64>, RegisterError> {
    setup.route(|raw| WorkbenchMsg::Feedback(FeedbackMsg::decode(raw)))
}

/// Applies one feedback action against persistent `ShellState` services.
pub(crate) fn reduce_feedback(state: &mut WorkbenchState, msg: FeedbackMsg) -> Result<(), String> {
    let now_ms = current_epoch_ms();
    match msg {
        FeedbackMsg::SwitchOutputChannel(ch) => {
            state.shell.output_hub.active_channel = ch;
            Ok(())
        }
        FeedbackMsg::ClearOutputChannel => {
            let ch = state.shell.output_hub.active_channel;
            if !state.shell.output_hub.clear_channel(ch) {
                state.shell.notice = Some(crate::workbench_app::i18n::tr(
                    "common-feedback-git-readonly",
                ));
            }
            Ok(())
        }
        FeedbackMsg::ToggleOutputWrap => {
            state.shell.output_hub.word_wrap = !state.shell.output_hub.word_wrap;
            Ok(())
        }
        FeedbackMsg::ToggleOutputTail => {
            state.shell.output_hub.tail_lock = !state.shell.output_hub.tail_lock;
            Ok(())
        }
        FeedbackMsg::ToggleNotificationsDrawer => {
            let open = !state.shell.notifications.drawer_open;
            state.shell.notifications.drawer_open = open;
            if open {
                state.shell.notifications.mark_all_read();
            }
            Ok(())
        }
        FeedbackMsg::DismissToast(id) => {
            let _ = state.shell.notifications.dismiss(id);
            Ok(())
        }
        FeedbackMsg::ClearNotifications => {
            state.shell.notifications.clear_history();
            Ok(())
        }
        FeedbackMsg::MarkNotificationsRead => {
            state.shell.notifications.mark_all_read();
            Ok(())
        }
        FeedbackMsg::RequestPluginEnable => {
            let _ = state
                .shell
                .plugin_gui
                .request_enable(&mut state.shell.output_hub, now_ms);
            Ok(())
        }
        FeedbackMsg::ApprovePluginConsent => {
            state
                .shell
                .plugin_gui
                .approve_consent(&mut state.shell.output_hub, now_ms);
            Ok(())
        }
        FeedbackMsg::DenyPluginConsent => {
            state
                .shell
                .plugin_gui
                .deny_consent(&mut state.shell.output_hub, now_ms);
            Ok(())
        }
        FeedbackMsg::Noop => Ok(()),
    }
}

/// Returns current Unix time in milliseconds (clamped safely on clock skew).
pub(crate) fn current_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
