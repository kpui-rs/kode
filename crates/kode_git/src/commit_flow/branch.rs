// @author kongweiguang

//! Branch listing (with ahead/behind and worktree occupation), creation, and safe checkout.

mod checkout;
mod list;
mod name;
mod preflight;
mod push_ops;
mod push_preview;
mod remote_ops;
mod stash_switch;
mod types;

#[cfg(test)]
mod flow_tests;

pub use self::checkout::{
    CreateBranchOutcome, checkout_branch, create_branch, create_branch_planned,
};
pub use self::list::list_branches;
pub use self::name::{BranchNameIssue, validate_branch_name};
pub use self::preflight::{CheckoutPreflight, preflight_checkout};
pub use self::push_ops::{PushBranchOutcome, push_branch_checked};
pub use self::push_preview::{PushPreviewPlan, build_push_preview};
pub use self::remote_ops::{UpdateBranchOutcome, fetch_prune, update_branch_ff_only};
pub use self::stash_switch::{StashSwitchOutcome, stash_and_switch_branch};
pub use self::types::{BranchEntry, BranchList};
