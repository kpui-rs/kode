// @author kongweiguang
#![deny(unsafe_code)]

//! Launch intent application after the native workbench has been assembled.

use super::host::HitTestHostExt;
use super::WorkbenchSession;
use crate::workbench_app::controller::cli_launch::LaunchIntent;

/// Starts background hydration after applying the launch intent to the active controller.
pub(super) fn apply_launch_and_hydrate<H: HitTestHostExt>(
    session: &WorkbenchSession<H>,
    intent: &LaunchIntent,
) {
    let opened = session
        .controller
        .try_borrow_mut()
        .map(|mut c| {
            let opened = c.apply_launch_intent(intent).unwrap_or(false);
            c.start_background_hydration();
            opened
        })
        .unwrap_or(false);
    if opened && let (Ok(c), Ok(st)) = (session.controller.try_borrow(), session.runtime.state()) {
        c.save_default_session(&st.0.shell, &st.0.w10);
    }
}
