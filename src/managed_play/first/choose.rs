//! The build a profile without one starts with.
use super::*;
use crate::{
    backend::{installation::exact_release, Release},
    instances::Instance,
};

/// Why no build could be chosen, as shown to the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceError(String);

impl std::fmt::Display for ChoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<ChoiceError> for String {
    fn from(error: ChoiceError) -> Self {
        error.0
    }
}

#[derive(Debug)]
enum Choice<'a> {
    Installed(&'a str),
    Listed(&'a Release),
    Unlisted(Box<Release>),
}

impl FirstBuild {
    /// `target` if installed, else its `listed` release, else `profile`'s pin by its exact tag (a request, so off the UI thread).
    pub fn choose(
        profile: &Instance,
        target: Option<&str>,
        listed: Option<&Release>,
        absent: String,
    ) -> Result<Self, ChoiceError> {
        let installed = |tag: &str| backend::installed().iter().any(|found| found == tag);
        let pin = profile.version.as_deref();
        match choice(pin, target, listed, installed, exact_release)
            .map_err(|error| ChoiceError(error.into()))?
        {
            Some(Choice::Installed(tag)) => Self::installed(tag),
            Some(Choice::Listed(release)) => Self::download(release),
            Some(Choice::Unlisted(release)) => Self::download(&release),
            None => Err(absent),
        }
        .map_err(ChoiceError)
    }
}

fn choice<'a, E>(
    pin: Option<&'a str>,
    target: Option<&'a str>,
    listed: Option<&'a Release>,
    installed: impl FnOnce(&str) -> bool,
    exact: impl FnOnce(&str) -> Result<Option<Release>, E>,
) -> Result<Option<Choice<'a>>, E> {
    let wanted = target.or(pin);
    if let Some(tag) = wanted.filter(|tag| installed(tag)) {
        return Ok(Some(Choice::Installed(tag)));
    }
    if let Some(release) = listed {
        return Ok(Some(Choice::Listed(release)));
    }
    // The release list leaves older builds out, so a pin missing from it can still be published.
    let Some(pin) = pin.filter(|pin| wanted == Some(*pin)) else {
        return Ok(None);
    };
    Ok(exact(pin)?.map(|release| Choice::Unlisted(Box::new(release))))
}

#[cfg(test)]
mod tests;
