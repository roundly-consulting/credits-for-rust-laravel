//! Owners: host models by `{type, id}`, and the credit parents that cap them.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::config::CreditsConfig;
use crate::error::{CreditsError, Result, identity};
use crate::keys::{self, HostKey};

/// The future a [`ParentResolver`] returns.
pub type ParentFuture = Pin<Box<dyn Future<Output = laravel::Result<Option<ModelRef>>> + Send>>;

/// Names an owner's credit parent, or `None` at the top of its chain.
pub type ParentResolver = Arc<dyn Fn(ModelRef) -> ParentFuture + Send + Sync>;

/// The owner's key as this build stores it ([`HostKey`], `CREDITS_KEY_TYPE`), in its canonical
/// spelling only: `"5"` names row 5, `"05"`, `"+5"` and `" 5"` name none; a UUID is lowercase, a
/// ULID uppercase.
pub(crate) fn owner_key(owner: &ModelRef) -> Result<HostKey> {
    keys::parse(&owner.id).ok_or_else(|| CreditsError::UnsupportedKey(owner.clone()))
}

/// One owner a hold or debit must fit: the owner the call was made for, one of its credit
/// parents, or an extra ceiling or one of its parents. `depth` is the owner's distance from the
/// top of its own chain (0 at the top), the key of the one global lock order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CreditLevel {
    pub owner: ModelRef,
    pub depth: usize,
    pub ceiling: bool,
}

/// Who caps whom (the PHP `CreditParents`): the resolver the application set with
/// `resolve_parents_using`, else the resolver registered for the owner's type
/// (`CreditsServiceProvider::parents_of`). Empty, the owner alone, while `CREDITS_PARENTS` is
/// off. One per application, in the container.
#[derive(Default)]
pub struct CreditParents {
    global: RwLock<Option<ParentResolver>>,
    by_type: RwLock<BTreeMap<String, ParentResolver>>,
}

impl std::fmt::Debug for CreditParents {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CreditParents").finish_non_exhaustive()
    }
}

impl CreditParents {
    /// The application's parents, or none outside a running application.
    pub(crate) async fn current() -> Arc<Self> {
        match package_toolkit_for_rust_laravel::app::resolve::<Self>().await {
            Ok(parents) => Arc::from(parents),
            Err(_) => Arc::new(Self::default()),
        }
    }

    /// One resolver for every owner, ahead of the per-type ones; `None` removes it.
    pub fn resolve_using(&self, resolver: Option<ParentResolver>) {
        if let Ok(mut global) = self.global.write() {
            *global = resolver;
        }
    }

    /// The resolver for owners of morph name `kind`.
    pub fn register(&self, kind: impl Into<String>, resolver: ParentResolver) {
        if let Ok(mut by_type) = self.by_type.write() {
            by_type.insert(kind.into(), resolver);
        }
    }

    async fn parent_of(&self, owner: &ModelRef) -> Result<Option<ModelRef>> {
        let global = self.global.read().ok().and_then(|global| global.clone());
        let resolver = match global {
            Some(resolver) => Some(resolver),
            None => self
                .by_type
                .read()
                .ok()
                .and_then(|by_type| by_type.get(&owner.kind).cloned()),
        };
        match resolver {
            Some(resolver) => Ok(resolver(owner.clone()).await?),
            None => Ok(None),
        }
    }

    /// The owner first, then each ancestor up to the top.
    ///
    /// # Errors
    ///
    /// A cycle, a chain deeper than the limit, or a resolver that failed.
    pub(crate) async fn chain(&self, owner: &ModelRef) -> Result<Vec<ModelRef>> {
        let config = CreditsConfig::current();
        if !config.parents_enabled {
            return Ok(vec![owner.clone()]);
        }
        let max = config.parents_max_depth.get();
        let mut chain = vec![owner.clone()];
        let mut seen: HashSet<String> = HashSet::from([identity(owner)]);
        let mut current = owner.clone();
        while let Some(parent) = self.parent_of(&current).await? {
            if !seen.insert(identity(&parent)) {
                return Err(CreditsError::ParentCycle { owner: identity(owner) });
            }
            if i64::try_from(chain.len()).unwrap_or(i64::MAX) > max {
                return Err(CreditsError::ParentTooDeep {
                    owner: identity(owner),
                    max,
                });
            }
            chain.push(parent.clone());
            current = parent;
        }
        Ok(chain)
    }

    /// Every owner a hold or debit on `owner` must fit: its chain, then each extra ceiling with
    /// its own parents, each owner once. Extra ceilings apply whether or not parents are on;
    /// their parents only while they are.
    pub(crate) async fn levels(&self, owner: &ModelRef, also_within: &[ModelRef]) -> Result<Vec<CreditLevel>> {
        let mut levels = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |chain: Vec<ModelRef>, ceiling: bool| {
            let top = chain.len().saturating_sub(1);
            for (index, level) in chain.into_iter().enumerate() {
                if seen.insert(identity(&level)) {
                    levels.push(CreditLevel {
                        owner: level,
                        depth: top - index,
                        ceiling,
                    });
                }
            }
        };
        add(self.chain(owner).await?, false);
        for ceiling in also_within {
            add(self.chain(ceiling).await?, true);
        }
        Ok(levels)
    }

    /// An owner's place in the lock order: its depth from the top of its chain.
    pub(crate) async fn depth_of(&self, owner: &ModelRef) -> Result<usize> {
        Ok(self.chain(owner).await?.len().saturating_sub(1))
    }
}

/// The one order every write takes owner locks in: nearest the top first (a parent before its
/// children), then by morph name and key. Two writes sharing owners always meet them in the
/// same order, so they queue instead of deadlocking.
pub(crate) fn lock_order(mut levels: Vec<CreditLevel>) -> Vec<CreditLevel> {
    levels.sort_by(|a, b| (a.depth, &a.owner.kind, &a.owner.id).cmp(&(b.depth, &b.owner.kind, &b.owner.id)));
    levels
}

#[cfg(all(test, not(any(feature = "uuid-keys", feature = "ulid-keys"))))]
mod tests {
    use super::*;

    fn level(id: impl Into<package_toolkit_for_rust_laravel::reference::RefKey>, depth: usize) -> CreditLevel {
        CreditLevel {
            owner: ModelRef::new("user", id),
            depth,
            ceiling: false,
        }
    }

    #[test]
    fn the_lock_order_follows_the_stored_key_whatever_its_spelling() {
        // `holds::lock_levels` sorts by (depth, type, stored key); a debit must meet owners in that order.
        let ordered = lock_order(vec![level(10, 0), level("9", 0), level("100", 1), level(11, 1)]);
        let keys: Vec<(usize, HostKey)> = ordered
            .iter()
            .map(|level| (level.depth, owner_key(&level.owner).unwrap_or_default()))
            .collect();
        assert_eq!(keys, vec![(0, 9), (0, 10), (1, 11), (1, 100)]);
    }
}
