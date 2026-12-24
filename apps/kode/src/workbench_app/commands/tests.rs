// @author kongweiguang
#![deny(unsafe_code)]

use super::*;

/// Builds a fully populated target for dispatch-scope regression tests.
fn target(raw: u64) -> CommandTarget {
    CommandTarget::new(
        Some(DocumentId::new(raw)),
        Some(ResourceId::new(raw + 100)),
        Some(ViewId::new(raw + 200)),
        Some(SourceGeneration::new(raw + 300)),
    )
}

/// Observes the dispatch slot after inner guards have restored their predecessors.
#[derive(Debug)]
struct Observer {
    observed: Arc<Mutex<Option<CommandTarget>>>,
}

impl Observer {
    /// Shares the observation slot with the thread joining this unwind probe.
    fn new(observed: Arc<Mutex<Option<CommandTarget>>>) -> Self {
        Self { observed }
    }
}

impl Drop for Observer {
    /// Records the restored target because this observer outlives the inner guard.
    fn drop(&mut self) {
        *lock_recover(&self.observed) = Some(current_dispatch_target());
    }
}

#[test]
fn concurrent_dispatch_targets_stay_thread_local() {
    let pending = Arc::new(Mutex::new(VecDeque::new()));
    let dispatch = Arc::new(Mutex::new(CommandDispatchState::default()));
    std::thread::scope(|scope| {
        let handles: Vec<_> = [11_u64, 22]
            .into_iter()
            .map(|raw| {
                let pending = Arc::clone(&pending);
                let dispatch = Arc::clone(&dispatch);
                scope.spawn(move || {
                    let _target_guard = DispatchTargetGuard::new(target(raw));
                    let result = enqueue_action(
                        &pending,
                        &dispatch,
                        WorkbenchAction::SaveActive,
                        Vec::new(),
                    );
                    result.unwrap_or_else(|error| panic!("concurrent enqueue failed: {error:?}"));
                })
            })
            .collect();
        for handle in handles {
            handle
                .join()
                .unwrap_or_else(|_| panic!("dispatch thread panicked"));
        }
    });

    let mut commands: Vec<_> = lock_recover(&pending).drain(..).collect();
    commands.sort_by_key(|command| command.target().document_id().map(DocumentId::raw));
    assert_eq!(commands.len(), 2);
    assert_ne!(commands[0].sequence(), commands[1].sequence());
    for command in &commands {
        let raw = command
            .target()
            .document_id()
            .map(DocumentId::raw)
            .unwrap_or_else(|| panic!("captured document missing"));
        assert!(raw == 11 || raw == 22);
        assert_eq!(
            command.target().resource_id().map(ResourceId::raw),
            Some(raw + 100)
        );
        assert_eq!(command.target().view_id().map(ViewId::raw), Some(raw + 200));
        assert_eq!(
            command
                .target()
                .source_generation()
                .map(SourceGeneration::raw),
            Some(raw + 300)
        );
    }
}

#[test]
fn nested_dispatch_restores_the_outer_target() {
    let outer = target(11);
    let inner = target(22);
    let outer_guard = DispatchTargetGuard::new(outer);
    assert_eq!(current_dispatch_target(), outer);
    {
        let _inner_guard = DispatchTargetGuard::new(inner);
        assert_eq!(current_dispatch_target(), inner);
    }
    assert_eq!(current_dispatch_target(), outer);
    drop(outer_guard);
    assert_eq!(current_dispatch_target(), CommandTarget::default());
}

#[test]
fn unwinding_dispatch_restores_the_previous_target() {
    let previous = target(11);
    let inner = target(22);
    let observed = Arc::new(Mutex::new(None));
    let thread_observed = Arc::clone(&observed);
    let handle = std::thread::Builder::new()
        .name("dispatch-unwind-test".into())
        .spawn(move || {
            let _previous_guard = DispatchTargetGuard::new(previous);
            {
                let _observer = Observer::new(thread_observed);
                let _inner_guard = DispatchTargetGuard::new(inner);
                panic!("simulated command panic");
            }
        })
        .unwrap_or_else(|error| panic!("unwind test thread could not start: {error}"));

    let result = handle.join();
    assert!(result.is_err(), "the injected panic did not unwind");
    assert_eq!(*lock_recover(&observed), Some(previous));
}
