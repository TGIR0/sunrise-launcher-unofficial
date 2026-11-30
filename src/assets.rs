//! The launcher's assets: the bundled pictures, the banner layers, downloaded launcher marks,
//! and the icons served to `svg()` as `icons/<name>.svg` and `icons/line/<name>.svg`.
use gpui::SharedString;
use std::borrow::Cow;

/// The assets, handed to GPUI's `with_assets`.
pub struct Assets;

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path == "banner-light.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/media/banner-light.svg"
            ))));
        }
        if let Some(bytes) = crate::profile_dialog::launcher_logo_asset(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(bytes) = crate::home::banner_art_asset(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if path == "dawn.webp" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/media/dawn.webp"
            ))));
        }
        if let Some(name) = path
            .strip_prefix("icons/line/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            return Ok(sunrise_launcher_theme::line_icons::get(name).map(Cow::Borrowed));
        }
        let name = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"));
        Ok(name
            .and_then(sunrise_launcher_theme::icons::get)
            .map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(sunrise_launcher_theme::icons::ALL
            .iter()
            .map(|(name, _)| format!("icons/{name}.svg").into())
            .chain(
                sunrise_launcher_theme::line_icons::ALL
                    .iter()
                    .map(|(name, _)| format!("icons/line/{name}.svg").into()),
            )
            .collect())
    }
}
