//! Per-option observers: callbacks run whenever an option is set or forgotten. They run even
//! with events off (and under a test's event fake), like the PHP twin's.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use futures_util::future::BoxFuture;

use crate::data::OptionChange;

/// An observer: receives the change and returns a future.
pub type Observer = Arc<dyn Fn(OptionChange) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync>;

/// Wraps an async closure as an [`Observer`].
///
/// ```ignore
/// options().await?.observe(&Theme::entry(), observer(|change| async move {
///     tracing::info!(key = change.key, "theme changed");
///     Ok(())
/// }));
/// ```
pub fn observer<F, Fut>(callback: F) -> Observer
where
    F: Fn(OptionChange) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = laravel::Result<()>> + Send + 'static,
{
    Arc::new(move |change| Box::pin(callback(change)))
}

/// The observer registry, shared by the manager and a test's fake. Observers run in the order
/// they were added.
#[derive(Clone, Default)]
pub struct OptionObservers {
    by_key: Arc<RwLock<HashMap<String, Vec<Observer>>>>,
}

impl std::fmt::Debug for OptionObservers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys: Vec<String> = self
            .by_key
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        formatter.debug_struct("OptionObservers").field("keys", &keys).finish()
    }
}

impl OptionObservers {
    /// The running application's observers; an empty set outside it.
    pub async fn current() -> Self {
        if laravel::context::Context::current().is_none() {
            return Self::default();
        }
        laravel::resolve::<Self>()
            .await
            .map_or_else(|_| Self::default(), |observers| (*observers).clone())
    }

    /// Adds an observer for the option key.
    pub fn observe(&self, key: &str, observer: Observer) {
        self.by_key
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.to_owned())
            .or_default()
            .push(observer);
    }

    /// Removes the key's observers.
    pub fn forget(&self, key: &str) {
        self.by_key.write().unwrap_or_else(PoisonError::into_inner).remove(key);
    }

    /// Removes every observer.
    pub fn flush(&self) {
        self.by_key.write().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Runs the change's observers, in order. The first failure stops the rest.
    pub async fn dispatch(&self, change: &OptionChange) -> laravel::Result<()> {
        let observers: Vec<Observer> = self
            .by_key
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&change.key)
            .cloned()
            .unwrap_or_default();
        for observer in observers {
            observer(change.clone()).await?;
        }
        Ok(())
    }
}
