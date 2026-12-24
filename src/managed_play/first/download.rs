//! Proves and installs the download a first Play bound, also after a restart or a newer rolling Nightly.
use super::*;
use crate::backend::installation::exact_pins_for;

impl Profile {
    pub(super) fn prove_and_install_download(
        &mut self,
        home: &Path,
        bound: &mut Bound,
        pins: Option<ReleasePins>,
        progress: impl Fn(f32),
    ) -> Result<(), crate::managed_play::StartError> {
        let Selection::Download { archive } = &bound.selection else {
            return Ok(());
        };
        let mut recovered = None;
        if bound.proof.is_none() {
            let (proof, dated) = prove(
                archive,
                &bound.base,
                pins,
                exact_pins_for,
                published_dated,
                |archive, pins| archive.prove_cancellable(&bound.base, pins, None),
            )?;
            recovered = dated;
            let _references = ReferencePublication::begin(home)?;
            self.0
                .prove_bootstrap(|_| serde_json::to_value(&proof).map_err(|e| e.to_string()))?;
            bound.proof = Some(proof);
        }
        let proof = bound.proof.as_ref().expect("saved download proof");
        let installer = recovered.as_ref().unwrap_or(archive);
        if let Err(error) = installer.install(&bound.base, proof, &progress) {
            if recovered.is_none() {
                if let Some((dated, _)) = dated_copy(archive, &bound.base, published_dated) {
                    dated.install(&bound.base, proof, &progress)?;
                    return Ok(());
                }
            }
            return Err(error.into());
        }
        Ok(())
    }
}

/// The proof of `archive`, or of the dated copy of its build (returned too) once the rolling Nightly moved on.
fn prove<E>(
    archive: &GameDownload,
    tag: &str,
    pins: Option<ReleasePins>,
    look_up: impl FnOnce(&str, &str) -> Option<ReleasePins>,
    dated: impl FnOnce(&GameDownload, &str) -> Option<backend::Release>,
    check: impl Fn(&GameDownload, &ReleasePins) -> Result<GameProof, E>,
) -> Result<(GameProof, Option<GameDownload>), E> {
    // A restarted Play kept its selection, not what the release list said about it.
    let pins = pins
        .or_else(|| look_up(archive.source(), tag))
        .unwrap_or_else(|| {
            crate::elog!(
                "{tag}: its published commit and checksums are unknown; only its signed files are checked"
            );
            ReleasePins::default()
        });
    let error = match check(archive, &pins) {
        Ok(proof) => return Ok((proof, None)),
        Err(error) => error,
    };
    let Some((download, mut dated_pins)) = dated_copy(archive, tag, dated) else {
        return Err(error);
    };
    dated_pins.commit = pins.commit.or(dated_pins.commit);
    let proof = check(&download, &dated_pins)?;
    Ok((proof, Some(download)))
}

fn dated_copy(
    archive: &GameDownload,
    tag: &str,
    dated: impl FnOnce(&GameDownload, &str) -> Option<backend::Release>,
) -> Option<(GameDownload, ReleasePins)> {
    let release = dated(archive, tag)?;
    let download = archive
        .with_dated_source(release.nightly.as_deref()?, tag)
        .ok()?;
    Some((download, ReleasePins::of(&release)))
}

fn published_dated(archive: &GameDownload, tag: &str) -> Option<backend::Release> {
    backend::exact_dated_nightly(archive.source(), tag, archive.file(), archive.requested())
}

#[cfg(test)]
mod tests;
