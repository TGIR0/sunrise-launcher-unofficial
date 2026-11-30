//! Central hardcoded project configuration for Sunrise Launcher: public app IDs,
//! signing keys, repositories, and service endpoints.

/// Built-in outside service addresses (re-exported from `sunrise-launcher-addresses`).
pub use sunrise_launcher_addresses as addresses;

// ------------------------------------------------------------------------------------------------
// Microsoft sign-in
// ------------------------------------------------------------------------------------------------

/// Sunrise's Mojang-approved Microsoft Azure public OAuth client ID.
pub const MSA_CLIENT_ID: &str = "e5ea1623-1966-4115-b1ff-5cb77f7dc36b";

/// Microsoft's consumer end-session URL for signing out in the player's browser.
pub const MICROSOFT_LOGOUT_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/logout";

// ------------------------------------------------------------------------------------------------
// Project repositories and documentation
// ------------------------------------------------------------------------------------------------

/// Repository where game releases, Nightlies, Dev builds, and mod SDKs are published.
pub const GAME_REPO: &str = "sunrise-org/sunrise";

/// Repository where launcher releases and links.json are published.
pub const LAUNCHER_REPO: &str = "sunrise-org/sunrise-launcher";

/// Launcher README on GitHub.
pub const README_URL: &str = "https://github.com/sunrise-org/sunrise-launcher/blob/main/README.md";

// ------------------------------------------------------------------------------------------------
// Mod registry and attestation policy
// ------------------------------------------------------------------------------------------------

/// Minisign public key trusted to sign Sunrise's v2 mod registry index.
pub const MOD_REGISTRY_KEY: &str = "RWTNJaFJ4AekHG/RgVrgmJpvy9B2EaeqbdSNuseKUx2XPxaOZkChLV0q";

/// Shared Sunrise release workflow path trusted for registry release attestations.
pub const MOD_RELEASE_WORKFLOW_PATH: &str =
    "sunrise-org/sunrise-mods/.github/workflows/release.yml";

/// Required git ref prefix on [`MOD_RELEASE_WORKFLOW_PATH`] (`refs/tags/release-v<number>`).
pub const MOD_RELEASE_WORKFLOW_REF_PREFIX: &str = "refs/tags/release-v";

/// Legacy GitHub Releases host for registry mod files before the org move.
pub const LEGACY_MOD_FILE_HOST: &str =
    "https://github.com/ludovic111/sunrise-mods/releases/download/";

// ------------------------------------------------------------------------------------------------
// External service endpoints
// ------------------------------------------------------------------------------------------------

/// Minecraft EULA page shown when creating a hosted server.
pub const MINECRAFT_EULA_URL: &str = "https://aka.ms/MinecraftEULA";

/// Mojang's version metadata host used to fetch pinned version manifests.
pub const MOJANG_PISTON_META: &str = "https://piston-meta.mojang.com";

/// Modrinth public API base URL.
pub const MODRINTH_API: &str = "https://api.modrinth.com/v2";

/// Modrinth website base URL.
pub const MODRINTH_SITE: &str = "https://modrinth.com";

/// Modrinth CDN host for pack and jar downloads.
pub const MODRINTH_CDN: &str = "https://cdn.modrinth.com/";

/// Public IPv4 lookup endpoint used on demand when detecting a host's public address.
pub const PUBLIC_IP_LOOKUP_URL: &str = "https://api.ipify.org";
