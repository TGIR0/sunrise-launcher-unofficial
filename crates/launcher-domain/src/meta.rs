//! The player's saved choices about one instance (`instances.json`), and the tolerant readers that
//! keep one bad field from invalidating the rest.
use crate::icon::{is_texture_name, Icon};
use crate::{Channel, GameLine, Launch, Profile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The player's choices about one instance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "saved_icon",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Icon>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The Sunrise version this instance plays, kept when newer ones are installed. None: the
    /// launcher's own version, which follows updates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The builds "latest" means for it; missing is [`Channel::Nightly`].
    #[serde(
        default,
        deserialize_with = "saved_channel",
        skip_serializing_if = "Option::is_none"
    )]
    pub channel: Option<Channel>,
    /// The Minecraft game line this instance follows (`"26.3"`, `"26.4"`, `"26.4.1"`).
    #[serde(
        default,
        deserialize_with = "saved_game_line",
        skip_serializing_if = "Option::is_none"
    )]
    pub game_line: Option<GameLine>,
    /// The last committed switch build choice already reflected (or superseded) here.
    #[serde(
        default,
        deserialize_with = "saved_choice_id",
        skip_serializing_if = "Option::is_none"
    )]
    build_choice_applied: Option<[u8; 16]>,
    /// This instance's saved native build choice; missing or unknown starts at Optimized.
    #[serde(
        default,
        deserialize_with = "saved_profile",
        skip_serializing_if = "Option::is_none"
    )]
    pub native_profile: Option<Profile>,
    /// Seconds played in it, every run started by the launcher (the window or `play`) added up.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub played_secs: u64,
    /// When its last run ended, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played: Option<u64>,
    /// What runs around the game: a pre-launch command, a wrapper, variables (`launch`).
    #[serde(default, skip_serializing_if = "Launch::is_empty")]
    pub launch: Launch,
    /// Set by an earlier launcher for a Minecraft: Java Edition instance. This launcher no
    /// longer starts those: such an instance is not listed, and its record is kept exactly as it
    /// was, whatever it holds, whenever `instances.json` is saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<serde_json::Value>,
    /// The same earlier launcher's put-aside Java settings of an instance that played Sunrise
    /// meanwhile: kept as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_kept: Option<serde_json::Value>,
    #[serde(flatten)]
    other: BTreeMap<String, serde_json::Value>,
}

impl Meta {
    /// Whether the committed build choice `id` is already reflected here.
    pub fn reflects_build_choice(&self, id: [u8; 16]) -> bool {
        self.build_choice_applied == Some(id)
    }

    /// Records that the committed build choice `id` is now reflected here.
    pub fn note_build_choice(&mut self, id: [u8; 16]) {
        self.build_choice_applied = Some(id);
    }

    /// Resolves the Minecraft game line: explicit `game_line`, else `committed_base`, else pinned
    /// `version`, else [`GameLine::legacy`].
    pub fn effective_game_line(&self, committed_base: Option<&str>) -> GameLine {
        self.game_line
            .clone()
            .or_else(|| committed_base.and_then(GameLine::of_tag))
            .or_else(|| self.version.as_deref().and_then(GameLine::of_tag))
            .unwrap_or_else(GameLine::legacy)
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

// An unknown channel must not invalidate unrelated instance metadata.
fn saved_channel<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Channel>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

// A malformed game line must not invalidate unrelated instance metadata.
fn saved_game_line<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<GameLine>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

fn saved_choice_id<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<[u8; 16]>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

// A malformed preference must not invalidate unrelated instance metadata.
fn saved_profile<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Profile>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

// A saved icon is held to what the dialog and the command line take; one that isn't is no icon,
// and never a reason to lose the instance's other choices.
fn saved_icon<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Icon>, D::Error> {
    let saved: Option<Icon> =
        serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok();
    Ok(saved.filter(|icon| match icon {
        Icon::Texture(name) => is_texture_name(name),
        Icon::Colour(hex) => Icon::parse(hex).as_ref() == Ok(icon),
    }))
}

#[cfg(test)]
mod tests {
    use super::Meta;
    use crate::{Channel, GameLine};

    #[test]
    fn missing_game_line_derives_from_base_or_version_or_defaults_to_legacy() {
        let legacy: Meta = serde_json::from_str(
            r#"{"name":"Survival","channel":"nightly","version":"nightly-2026-12-20-0c02067"}"#,
        )
        .unwrap();
        assert_eq!(legacy.game_line, None);
        assert_eq!(legacy.effective_game_line(None).as_str(), "26.3");
        assert_eq!(
            legacy
                .effective_game_line(Some("nightly-26.4-2026-12-20-1a2b3c4"))
                .as_str(),
            "26.4"
        );

        let dev_legacy: Meta =
            serde_json::from_str(r#"{"version":"dev-2026-12-20-0c02067"}"#).unwrap();
        assert_eq!(dev_legacy.effective_game_line(None).as_str(), "26.3");

        let pinned_264: Meta = serde_json::from_str(r#"{"version":"26.4.1-0.1.0"}"#).unwrap();
        assert_eq!(pinned_264.effective_game_line(None).as_str(), "26.4.1");
        assert_eq!(
            pinned_264.effective_game_line(Some("v2026.10.19")).as_str(),
            "26.4.1"
        );

        let bare: Meta = serde_json::from_str(r#"{"version":"v2026.10.19"}"#).unwrap();
        assert_eq!(bare.effective_game_line(None).as_str(), "26.3");
    }

    #[test]
    fn valid_game_line_round_trips_and_wins_over_fallbacks() {
        for raw in ["26.3", "26.4", "26.4.1"] {
            let input = format!(r#"{{"name":"Main","channel":"stable","game_line":"{raw}"}}"#);
            let meta: Meta = serde_json::from_str(&input).unwrap();
            assert_eq!(meta.game_line, GameLine::parse(raw));
            assert_eq!(
                meta.effective_game_line(Some("nightly-26.3-2026-12-20-0c02067"))
                    .as_str(),
                raw
            );
            let saved = serde_json::to_string(&meta).unwrap();
            let reloaded: Meta = serde_json::from_str(&saved).unwrap();
            assert_eq!(reloaded, meta);
        }
        let without = Meta::default();
        assert!(!serde_json::to_string(&without)
            .unwrap()
            .contains("game_line"));
    }

    #[test]
    fn malformed_game_line_degrades_to_none_and_preserves_other_and_unknown_fields() {
        for bad in [
            r#""026.4""#,
            "42",
            r#""../26.4""#,
            r#""26.4.1.2""#,
            "null",
            "true",
        ] {
            let json = format!(
                r#"{{"name":"Keep","channel":"dev","version":"26.4-0.1.0","played_secs":99,"game_line":{bad},"future_flag":[1,2]}}"#
            );
            let meta: Meta = serde_json::from_str(&json).unwrap();
            assert_eq!(meta.game_line, None, "{bad}");
            assert_eq!(meta.name.as_deref(), Some("Keep"));
            assert_eq!(meta.channel, Some(Channel::Dev));
            assert_eq!(meta.version.as_deref(), Some("26.4-0.1.0"));
            assert_eq!(meta.played_secs, 99);
            assert_eq!(meta.effective_game_line(None).as_str(), "26.4");
            let value: serde_json::Value =
                serde_json::from_str(&serde_json::to_string(&meta).unwrap()).unwrap();
            assert_eq!(value["future_flag"], serde_json::json!([1, 2]));
            assert!(value.get("game_line").is_none());
        }
    }
}
