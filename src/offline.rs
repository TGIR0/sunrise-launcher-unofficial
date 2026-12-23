//! Isolated offline profile and local-only resource preparation support for this unofficial fork.
//!
//! Keeping fork-specific behavior inside `src/offline/` minimizes edits to upstream files so daily
//! merges from `sunrise-org/sunrise-launcher` stay low-conflict.

pub mod profile;
pub mod source;

pub use profile::{
    add_profile, add_profile_in, has_offline_account, is_account_offline, is_offline_uuid,
    is_offline_uuid_in, offline_status, offline_uuid, offline_uuids, remove_offline_record,
    validate_username,
};
pub use source::{
    auto_detect_sources, build_local_preparer_command, classify_local_source,
    collect_local_java_homes, detect_prism_root, find_local_java, has_minecraft_version,
    java_major_for, minecraft_version_for, LocalSource, LocalSourceKind,
};

/// Disables official Sunrise telemetry and heartbeats by default for this unofficial fork unless
/// the user explicitly configured `SUNRISE_TELEMETRY_URL`.
pub fn init_fork_defaults() {
    if std::env::var_os("SUNRISE_TELEMETRY_URL").is_none() {
        // SAFETY: called once at process startup before worker threads are spawned.
        unsafe {
            std::env::set_var("SUNRISE_TELEMETRY_URL", "off");
        }
    }
}
