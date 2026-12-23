// @author kongweiguang
#![deny(unsafe_code)]

//! Modal and keymap interception result contract.

use super::identity::CommandId;

/// A normalized key event offered to an input interceptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputEvent {
    /// Stable key spelling normalized by the platform adapter.
    pub key: String,
    /// Platform-neutral modifier bit mask.
    pub modifiers: u8,
}

/// The result of one modal or keymap interception attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDisposition {
    /// The provider handled the event and propagation stops.
    Consumed,
    /// The provider does not claim the event and later handlers may inspect it.
    Continue,
    /// The provider has a partial chord and awaits another event.
    Pending,
    /// The provider requests normal host dispatch of a namespaced command.
    Dispatch(CommandId),
}

/// Intercepts normalized input without owning the platform event loop.
pub trait InputInterceptor: core::fmt::Debug + Send + Sync {
    /// Returns a disposition; `Pending` must not dispatch until the chord resolves.
    fn intercept(&self, event: &InputEvent) -> InputDisposition;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct FixedInterceptor(InputDisposition);

    impl InputInterceptor for FixedInterceptor {
        /// Returns the configured disposition for this contract fixture.
        fn intercept(&self, _event: &InputEvent) -> InputDisposition {
            self.0.clone()
        }
    }

    /// Confirms all four interception outcomes remain distinct and typed.
    #[test]
    fn interceptor_dispositions_are_preserved() {
        let event = InputEvent {
            key: "k".to_owned(),
            modifiers: 2,
        };
        let outcomes = [
            InputDisposition::Consumed,
            InputDisposition::Continue,
            InputDisposition::Pending,
            InputDisposition::Dispatch(CommandId::new("editor.open")),
        ];
        for outcome in outcomes {
            let interceptor = FixedInterceptor(outcome.clone());
            assert_eq!(interceptor.intercept(&event), outcome);
        }
    }
}
