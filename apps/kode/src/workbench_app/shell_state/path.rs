// @author kongweiguang

//! Additive string interning for lossless integer-only native click payloads.

use std::collections::BTreeMap;

/// Interned file location payload for line-and-column navigation routes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LocationTarget {
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) col: u64,
}

/// Additive string interning keeps click payloads integer-only without truncating path text.
#[derive(Clone, Debug, Default)]
pub(crate) struct PathInterner {
    ids: BTreeMap<String, u64>,
    paths: Vec<String>,
    location_ids: BTreeMap<LocationTarget, u64>,
    locations: Vec<LocationTarget>,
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

    /// Interns a `(path, line, col)` navigation target for line-aware click routes.
    pub(crate) fn intern_location(&mut self, path: &str, line: u64, col: u64) -> u64 {
        let target = LocationTarget {
            path: path.to_string(),
            line,
            col,
        };
        if let Some(id) = self.location_ids.get(&target) {
            return *id;
        }
        let id = self.locations.len() as u64 + 1;
        self.locations.push(target.clone());
        self.location_ids.insert(target, id);
        id
    }

    /// Resolves a previously interned `(path, line, col)` navigation target.
    pub(crate) fn get_location(&self, id: u64) -> Option<&LocationTarget> {
        id.checked_sub(1)
            .and_then(|index| self.locations.get(index as usize))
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
