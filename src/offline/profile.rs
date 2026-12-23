//! Offline Minecraft profiles: username validation, standard v3 offline UUIDs, and a separate
//! registry file (`offline-accounts.json`) so upstream `Account` and `Accounts` structs stay intact.

use crate::account::{session, Account, Accounts};
use crate::i18n::{tr, trf};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

pub const REGISTRY_FILE: &str = "offline-accounts.json";

type RegistryCache = Option<(PathBuf, u64, Option<SystemTime>, BTreeSet<String>)>;
static REGISTRY_CACHE: Mutex<RegistryCache> = Mutex::new(None);

pub fn registry_path() -> PathBuf {
    crate::backend::data_dir().join(REGISTRY_FILE)
}

/// Validates a Minecraft offline username (3 to 16 ASCII letters, digits, or underscores).
pub fn validate_username(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(tr("Enter a player name.").into());
    }
    if name.len() < 3 || name.len() > 16 {
        return Err(tr("Player name must be 3 to 16 characters.").into());
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(
            tr("Player name may only contain English letters, numbers, and underscores.").into(),
        );
    }
    Ok(name.to_owned())
}

/// Computes vanilla Minecraft's standard offline UUID (version 3, MD5 of `OfflinePlayer:<name>`),
/// formatted as 32 lowercase hex digits without dashes (matching `Account.uuid`).
pub fn offline_uuid(name: &str) -> String {
    let mut input = Vec::with_capacity("OfflinePlayer:".len() + name.len());
    input.extend_from_slice(b"OfflinePlayer:");
    input.extend_from_slice(name.as_bytes());
    let mut digest = md5(&input);
    digest[6] = (digest[6] & 0x0f) | 0x30;
    digest[8] = (digest[8] & 0x3f) | 0x80;
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Formats an undashed 32-char hex UUID into standard 8-4-4-4-12 hyphenated display form.
pub fn format_uuid(undashed: &str) -> String {
    if undashed.len() != 32 {
        return undashed.to_owned();
    }
    format!(
        "{}-{}-{}-{}-{}",
        &undashed[0..8],
        &undashed[8..12],
        &undashed[12..16],
        &undashed[16..20],
        &undashed[20..32]
    )
}

fn load_registry_checked(path: &Path) -> Result<BTreeSet<String>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let list: Vec<String> = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid offline account registry {}: {e}", path.display()))?;
    Ok(list.into_iter().collect())
}

fn load_registry(path: &Path) -> BTreeSet<String> {
    let meta = std::fs::metadata(path).ok();
    let stamp = meta.as_ref().map(|m| (m.len(), m.modified().ok()));
    if let (Some((len, modified)), Ok(guard)) = (stamp, REGISTRY_CACHE.lock()) {
        if let Some((cached_path, cached_len, cached_mod, cached)) = guard.as_ref() {
            if cached_path == path && *cached_len == len && *cached_mod == modified {
                return cached.clone();
            }
        }
    }
    let loaded = load_registry_checked(path).unwrap_or_default();
    if let (Some((len, modified)), Ok(mut guard)) = (stamp, REGISTRY_CACHE.lock()) {
        *guard = Some((path.to_path_buf(), len, modified, loaded.clone()));
    }
    loaded
}

fn save_registry(path: &Path, uuids: &BTreeSet<String>) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let list: Vec<&str> = uuids.iter().map(String::as_str).collect();
    let mut text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    text.push('\n');
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    if let Ok(mut guard) = REGISTRY_CACHE.lock() {
        *guard = None;
    }
    Ok(())
}

pub fn offline_uuids() -> BTreeSet<String> {
    load_registry(&registry_path())
}

pub fn is_offline_uuid_in(path: &Path, uuid: &str) -> bool {
    load_registry(path).contains(uuid)
}

pub fn is_offline_uuid(uuid: &str) -> bool {
    is_offline_uuid_in(&registry_path(), uuid)
}

pub fn is_account_offline(account: &Account) -> bool {
    is_offline_uuid(&account.uuid)
}

pub fn has_offline_account(accounts: &Accounts) -> bool {
    let uuids = load_registry(&registry_path());
    if uuids.is_empty() {
        return false;
    }
    accounts
        .accounts
        .iter()
        .any(|account| uuids.contains(&account.uuid))
}

pub fn register_offline_in(path: &Path, uuid: &str) -> Result<(), String> {
    let mut uuids = load_registry_checked(path)?;
    if uuids.insert(uuid.to_owned()) {
        save_registry(path, &uuids)?;
    }
    Ok(())
}

pub fn unregister_offline_in(path: &Path, uuid: &str) -> Result<(), String> {
    let mut uuids = load_registry_checked(path)?;
    if uuids.remove(uuid) {
        save_registry(path, &uuids)?;
    }
    Ok(())
}

pub fn remove_offline_record(uuid: &str) {
    if let Err(e) = unregister_offline_in(&registry_path(), uuid) {
        eprintln!("Sunrise: could not update offline account registry: {e}");
    }
}

pub fn add_profile(raw_name: &str) -> Result<Account, String> {
    add_profile_in(&Accounts::path(), &registry_path(), raw_name)
}

pub fn add_profile_in(
    accounts_path: &Path,
    registry_path: &Path,
    raw_name: &str,
) -> Result<Account, String> {
    let name = validate_username(raw_name)?;
    let uuid = offline_uuid(&name);
    let mut uuids = load_registry_checked(registry_path)?;
    let already_offline = uuids.contains(&uuid);
    let mut accounts = Accounts::load_from(accounts_path);
    let account = Account {
        uuid: uuid.clone(),
        name: name.clone(),
        skin: None,
        cape: None,
    };
    if let Some(existing) = accounts.accounts.iter_mut().find(|a| a.uuid == uuid) {
        if !already_offline {
            return Err(trf(
                "{name} already exists as a signed-in account.",
                &[("name", &name)],
            ));
        }
        *existing = account.clone();
    } else {
        accounts.accounts.push(account.clone());
    }
    accounts.selected = Some(uuid.clone());
    if !already_offline {
        uuids.insert(uuid.clone());
        save_registry(registry_path, &uuids)?;
    }
    if let Err(e) = accounts.save_to(accounts_path) {
        if !already_offline {
            let _ = unregister_offline_in(registry_path, &uuid);
        }
        return Err(e);
    }
    Ok(account)
}

/// Public authentication status displayed for an offline profile without touching Microsoft/keychain.
pub fn offline_status() -> session::Status {
    session::Status {
        state: session::State::Ready,
        expires_at: None,
        message: tr("Offline profile").into(),
    }
}

/// Self-contained RFC 1321 MD5 (keeps `Cargo.toml` and `Cargo.lock` completely unchanged).
fn md5(data: &[u8]) -> [u8; 16] {
    const SHIFTS: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20,
        5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    for chunk in padded.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let off = i * 4;
            *word = u32::from_le_bytes([
                chunk[off],
                chunk[off + 1],
                chunk[off + 2],
                chunk[off + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(SHIFTS[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_vanilla_minecraft_vectors() {
        // Verified against Java's UUID.nameUUIDFromBytes("OfflinePlayer:Steve".getBytes(UTF_8))
        assert_eq!(offline_uuid("Steve"), "5627dd98e6be3c21b8a8e92344183641");
        assert_eq!(
            format_uuid(&offline_uuid("Steve")),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        // Version 3 and RFC 4122 variant bits are always set.
        let sample = offline_uuid("Alex_01");
        assert_eq!(sample.len(), 32);
        assert_eq!(sample.as_bytes()[12], b'3');
        assert!(matches!(sample.as_bytes()[16], b'8' | b'9' | b'a' | b'b'));
    }

    #[test]
    fn username_validation_rejects_invalid_and_accepts_valid_names() {
        assert_eq!(validate_username("  Steve_99 ").unwrap(), "Steve_99");
        assert_eq!(validate_username("abc").unwrap(), "abc");
        assert_eq!(validate_username("0123456789abcdef").unwrap(), "0123456789abcdef");
        for bad in ["", "   ", "ab", "0123456789abcdefg", "bad name", "bad-name", "آفلاین"] {
            assert!(validate_username(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn add_profile_persists_account_and_offline_registry() {
        let dir = tempfile::tempdir().unwrap();
        let accounts_path = dir.path().join("accounts.json");
        let registry_path = dir.path().join(REGISTRY_FILE);

        let added = add_profile_in(&accounts_path, &registry_path, "PlayerOne").unwrap();
        assert_eq!(added.name, "PlayerOne");
        assert_eq!(added.uuid, offline_uuid("PlayerOne"));
        assert!(is_offline_uuid_in(&registry_path, &added.uuid));

        let loaded = Accounts::load_from(&accounts_path);
        assert_eq!(loaded.accounts.len(), 1);
        assert_eq!(loaded.selected.as_deref(), Some(added.uuid.as_str()));

        unregister_offline_in(&registry_path, &added.uuid).unwrap();
        assert!(!is_offline_uuid_in(&registry_path, &added.uuid));
    }

    #[test]
    fn offline_game_session_applies_name_flag_without_session_file() {
        let mut cmd = std::process::Command::new("sunrise-client");
        let session = crate::account::GameSession {
            file: None,
            offline: None,
            offline_name: Some("PlayerOne".into()),
        };
        assert_eq!(session.apply(&mut cmd), None);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["--name", "PlayerOne"]);
    }

    #[test]
    fn corrupt_registry_refuses_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let registry_path = dir.path().join(REGISTRY_FILE);
        std::fs::write(&registry_path, "{broken").unwrap();

        assert!(register_offline_in(&registry_path, &offline_uuid("PlayerOne")).is_err());
        assert_eq!(std::fs::read_to_string(&registry_path).unwrap(), "{broken");
    }

    #[test]
    fn add_profile_rejects_existing_signed_in_account_with_same_uuid() {
        let dir = tempfile::tempdir().unwrap();
        let accounts_path = dir.path().join("accounts.json");
        let registry_path = dir.path().join(REGISTRY_FILE);
        let uuid = offline_uuid("PlayerOne");
        let existing = Accounts {
            accounts: vec![Account {
                uuid: uuid.clone(),
                name: "PlayerOne".into(),
                skin: None,
                cape: None,
            }],
            selected: Some(uuid),
        };
        existing.save_to(&accounts_path).unwrap();

        assert!(add_profile_in(&accounts_path, &registry_path, "PlayerOne").is_err());
        assert!(!registry_path.exists());
    }

    #[test]
    fn four_part_daily_launcher_tags_order_monotonically() {
        use crate::backend::compare_versions;
        use std::cmp::Ordering;
        assert_eq!(compare_versions("v1.4.1.1", "v1.4.1"), Ordering::Greater);
        assert_eq!(compare_versions("v1.4.1.2", "v1.4.1.1"), Ordering::Greater);
        assert_eq!(compare_versions("v1.4.2", "v1.4.1.999"), Ordering::Greater);
        assert_eq!(compare_versions("v1.4.2.1", "v1.4.2"), Ordering::Greater);
    }
}
