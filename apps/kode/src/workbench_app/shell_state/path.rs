// @author kongweiguang

//! Additive string interning for lossless integer-only native click payloads.

use std::collections::BTreeMap;

/// Additive string interning keeps click payloads integer-only without truncating path text.
#[derive(Clone, Debug, Default)]
pub(crate) struct PathInterner {
    ids: BTreeMap<String, u64>,
    paths: Vec<String>,
}

impl PathInterner {
    /// Returns a stable one-based identity, allocating only on the first occurrence.
    pub(crate) fn intern(&mut self, path: &str) -> u64 {
        if let Some(id) = self.ids.get(path) {
            return *id;
        }
        let id = self.paths.len() as u64 + 1;
        self.paths.push(path.to_string());
        self.ids.insert(path.to_string(), id);
        id
    }

    /// Resolves an identity without panicking on stale or forged click payloads.
    pub(crate) fn get(&self, id: u64) -> Option<&str> {
        id.checked_sub(1)
            .and_then(|index| self.paths.get(index as usize))
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_interning_is_stable_and_rejects_unknown_ids() {
        let mut paths = PathInterner::default();
        let first = paths.intern("src/main.rs");
        assert_eq!(paths.intern("src/main.rs"), first);
        assert_eq!(paths.get(first), Some("src/main.rs"));
        assert_eq!(paths.get(0), None);
        assert_eq!(paths.get(u64::MAX), None);
    }
}
