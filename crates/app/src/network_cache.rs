//! Directory snapshots shared by panes, expanded folders and parent columns.

use std::sync::Arc;

use arke_core::net::FailKind;
use arke_core::network_cache::NetworkCache;
use rust_i18n::t;

pub(crate) fn cached_notice(failure: Option<FailKind>) -> String {
    match failure {
        Some(FailKind::Offline) => t!("info.cached_offline").into_owned(),
        Some(_) => t!("info.cached_refresh_failed").into_owned(),
        None => t!("info.cached_refreshing").into_owned(),
    }
}

pub(crate) fn shared() -> Arc<NetworkCache> {
    #[cfg(not(test))]
    {
        static CACHE: std::sync::OnceLock<Arc<NetworkCache>> = std::sync::OnceLock::new();
        Arc::clone(
            CACHE.get_or_init(|| Arc::new(NetworkCache::new(crate::paths::network_dirs_dir()))),
        )
    }
    #[cfg(test)]
    {
        // No profile I/O or state shared between tests. Integration tests inject their own store.
        Arc::new(NetworkCache::default())
    }
}
