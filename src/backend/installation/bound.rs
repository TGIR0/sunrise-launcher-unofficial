//! The game image a deferred first Play resolved before any full download.
use super::{
    super::*, InstallIntent, InstallOutcome, LockMode, LockRelease, ReceiptFailure, Registry,
};
use crate::{
    managed_play::Artifact,
    native_mods::sdk_cache::{stage_game, Base, Refusal},
};
use std::sync::Arc;
use sunrise_launcher_domain::GameLine;
#[cfg(test)]
use sunrise_launcher_release_verify::NIGHTLY;
use sunrise_launcher_release_verify::{
    parse_build, parse_nightly_tag, requires_release_file, Channel, PublicKey, SIGNATURE,
    SIGNATURE_V2, SUMS,
};
use sunrise_launcher_sdk::INDEX;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameDownload {
    source: String,
    file: String,
    size: u64,
    requested: Option<GameArchitecture>,
    time: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    published_at: String,
}

/// Both digests come from the same verified checksum list. The `archive` field in the saved
/// proof binds either the player archive or the SDK index, according to the bound download.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GameProof {
    archive: String,
    facts: Option<String>,
}

/// An installed, verified rolling build whose separate newest-Nightly record could not be saved.
#[derive(Debug)]
pub struct NightlyReceiptWarning {
    tag: String,
    download: GameDownload,
    proof: GameProof,
    failure: ReceiptFailure,
}

impl NightlyReceiptWarning {
    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn message(&self) -> String {
        let build = crate::nightly::display_name(&self.tag)
            .unwrap_or_else(|| crate::i18n::tr("Nightly").to_owned());
        crate::i18n::trf(
            "{build} is installed, but Sunrise couldn't record it as the newest Nightly.",
            &[("build", &build)],
        )
    }

    pub fn detail(&self) -> String {
        crate::i18n::trf(
            "Could not save the rolling receipt for {tag}: {error}",
            &[
                ("tag", &self.tag),
                ("error", &self.failure.error.to_string()),
            ],
        )
    }

    /// Retry just the record, using the signed proof from the install that produced this warning.
    /// A different cache image cannot be selected, and there is no download or reinstallation.
    pub fn retry(&self) -> Result<(), String> {
        let registry = Registry::with_release(&data_dir(), LockRelease::Close)
            .map_err(|e| crate::native_mods::cache_error(e.into()))?;
        let _publication = registry
            .publication(LockMode::Exclusive)
            .map_err(|e| crate::native_mods::cache_error(e.into()))?;
        self.download.installed_at(
            &version_dir(&self.tag),
            &self.tag,
            &self.proof,
            InstallIntent::Exact,
        )?;
        let versions = versions_dir();
        let line = GameLine::of_tag(&self.tag).unwrap_or_default();
        if crate::nightly::current_receipt_for_line(&versions, &line)
            .as_deref()
            .is_some_and(|current| {
                current == self.tag || Some(current) != self.failure.previous.as_deref()
            })
        {
            return Ok(());
        }
        super::save_nightly_receipt(&versions, &self.tag)
            .map_or(Ok(()), |failure| Err(failure.error.to_string()))
    }
}

impl std::fmt::Display for NightlyReceiptWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\n{}", self.message(), self.detail())
    }
}

impl GameProof {
    pub(crate) fn archive(&self) -> &str {
        &self.archive
    }

    pub(crate) fn saved(value: serde_json::Value) -> Result<Self, String> {
        let proof: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let valid = super::valid_archive_digest;
        if !valid(&proof.archive) || proof.facts.as_deref().is_some_and(|s| !valid(s)) {
            return Err(crate::i18n::tr("The saved game download proof is invalid.").into());
        }
        Ok(proof)
    }
}

/// The selected Windows archive and its saved proof, distinct from the cache marker's
/// requested preference. An ARM64 selection can bind the same x64 archive as x64 directly.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundVariant {
    download: GameDownload,
    proof: GameProof,
}

impl BoundVariant {
    pub(crate) fn architecture(&self) -> Option<InstalledGameArchitecture> {
        self.download.architecture()
    }

    pub(crate) fn verify(&self, tag: &str) -> Result<Artifact, String> {
        self.download.validate(tag)?;
        self.download
            .installed_at(&version_dir(tag), tag, &self.proof, InstallIntent::Exact)
    }
}

impl GameDownload {
    pub(crate) fn source(&self) -> &str {
        &self.source
    }

    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    pub(crate) fn requested(&self) -> Option<GameArchitecture> {
        self.requested
    }

    pub(crate) fn with_dated_source(
        &self,
        dated_source: &str,
        tag: &str,
    ) -> Result<Self, ProveError> {
        let valid_pair = parse_nightly_tag(&self.source)
            .zip(parse_nightly_tag(dated_source))
            .is_some_and(|(src, dated)| {
                src.date.is_none() && dated.date.is_some() && src.game == dated.game
            });
        if !valid_pair {
            return Err(ProveError(crate::i18n::trf(
                "No exact download matches the saved build {version}.",
                &[("version", tag)],
            )));
        }
        let mut updated = self.clone();
        updated.source = dated_source.into();
        updated.validate(tag).map_err(ProveError)?;
        Ok(updated)
    }

    fn architecture(&self) -> Option<InstalledGameArchitecture> {
        let requested = self.requested?;
        let binary = if self.file == INDEX {
            GameArchitecture::X64
        } else {
            architecture_for_asset(&self.file)?
        };
        Some(InstalledGameArchitecture { requested, binary })
    }

    pub(crate) fn variant(&self, proof: &GameProof) -> Option<BoundVariant> {
        self.architecture()?;
        Some(BoundVariant {
            download: self.clone(),
            proof: proof.clone(),
        })
    }

    pub(crate) fn select(release: &Release) -> Result<Self, String> {
        let settings = Settings::load();
        let assets = game_assets_for(
            std::env::consts::OS,
            native_windows_architecture(),
            std::env::consts::ARCH,
            settings.game_architecture,
        );
        let (asset, fallback) = assets.map_or((ASSET, GAME_FALLBACK), |(asset, fallback)| {
            (Some(asset), fallback)
        });
        let tag = &release.tag;
        let requested = selected_game_architecture(&settings);
        let file = asset_installed(release, asset, fallback)
            .or_else(|| {
                let (url, _) = release.asset.as_ref()?;
                (url.rsplit('/').next() == Some(INDEX)).then_some(INDEX)
            })
            .ok_or_else(|| {
                crate::i18n::trf(
                    "{tag} has no build for the selected game architecture.",
                    &[("tag", tag)],
                )
            })?;
        let source = release.nightly.as_deref().unwrap_or(tag);
        if release.nightly.is_some()
            && crate::signed::title_version(source, &release.name).as_deref() != Some(tag.as_str())
        {
            let message = if Channel::of(source) == Some(Channel::Dev) {
                crate::i18n::tr_key("This Dev build's title ({title}) doesn't name its date and commit as Sunrise signs them, so it can't be checked: it was not installed.")
            } else {
                crate::i18n::tr_key("This Nightly's title ({title}) doesn't name its date and commit as Sunrise signs them, so it can't be checked: it was not installed.")
            };
            return Err(crate::i18n::trf(
                message,
                &[("title", &format!("{:?}", release.name))],
            ));
        }
        check_release_commit(source, tag, release.target_commitish.as_deref())?;
        let size = release.asset.as_ref().expect("the selected asset").1;
        let binding = Self {
            source: source.into(),
            file: file.into(),
            size,
            requested,
            time: release.time.clone(),
            published_at: release.published_at.clone(),
        };
        binding.validate(tag)?;
        Ok(binding)
    }

    pub(crate) fn validate(&self, tag: &str) -> Result<(), String> {
        let tag_ok = match Channel::of(&self.source) {
            None => self.source == tag && is_game_tag(tag),
            Some(Channel::Dev) => parse_build(Channel::Dev, tag).is_some() && self.source == tag,
            Some(Channel::Nightly) => parse_build(Channel::Nightly, tag)
                .zip(parse_nightly_tag(&self.source))
                .is_some_and(|(build, src)| {
                    src.game == build.game && (src.date.is_none() || src.date == Some(build.date))
                }),
        };
        let asset_ok = if self.file == INDEX {
            sdk_target(self.requested).is_some()
        } else {
            game_assets_for(
                std::env::consts::OS,
                native_windows_architecture(),
                std::env::consts::ARCH,
                self.requested.unwrap_or_default(),
            )
            .is_some_and(|(primary, fallback)| self.file == primary || fallback == Some(&self.file))
        };
        let platform_ok = if cfg!(windows) {
            matches!(
                self.requested,
                Some(GameArchitecture::X64 | GameArchitecture::Arm64)
            )
        } else {
            self.requested.is_none()
        };
        if !tag_ok || !asset_ok || !platform_ok {
            return Err(crate::i18n::trf(
                "No exact download matches the saved build {version}.",
                &[("version", tag)],
            ));
        }
        Ok(())
    }

    pub(crate) fn prove_cancellable(
        &self,
        tag: &str,
        expected_commit: Option<&str>,
        stop: Option<&crate::native_mods::Cancellation>,
    ) -> Result<GameProof, String> {
        let expected_commit =
            if !requires_release_file(&self.source, tag) && Channel::of(&self.source).is_none() {
                expected_commit.filter(|tc| release_selection::full_commit(tc))
            } else {
                expected_commit
            };
        let keys = sunrise_launcher_release_verify::trusted_keys_for(GAME_REPO);
        if self.file == INDEX {
            let base = Base::from_env();
            let fetch = |name: &str| {
                if let Some(stop) = stop {
                    stop.check()?;
                }
                base.release_file(&self.source, tag, name)
                    .map_err(|error| error.to_string())
            };
            prove_release_files_verified(
                &self.source,
                tag,
                &self.file,
                true,
                expected_commit,
                &keys,
                fetch,
            )
            .map(|(proof, _)| proof)
            .map_err(Into::into)
        } else {
            let fetch = |name: &str| {
                fetch_small_cancellable(&crate::signed::asset_url(&self.source, name), stop)
            };
            prove_release_files_verified(
                &self.source,
                tag,
                &self.file,
                false,
                expected_commit,
                &keys,
                fetch,
            )
            .map(|(proof, _)| proof)
            .map_err(Into::into)
        }
    }

    #[cfg(test)]
    fn prove_with(
        &self,
        tag: &str,
        keys: &[PublicKey],
        fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<GameProof, String> {
        prove_release_files(
            &self.source,
            tag,
            &self.file,
            self.file == INDEX,
            keys,
            fetch,
        )
    }

    #[cfg(test)]
    pub(crate) fn prove_with_commit(
        &self,
        tag: &str,
        expected_commit: Option<&str>,
        keys: &[PublicKey],
        fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<GameProof, String> {
        prove_release_files_verified(
            &self.source,
            tag,
            &self.file,
            self.file == INDEX,
            expected_commit,
            keys,
            fetch,
        )
        .map(|(proof, _)| proof)
        .map_err(Into::into)
    }

    pub(crate) fn install(
        &self,
        tag: &str,
        proof: &GameProof,
        progress: impl Fn(f32),
    ) -> Result<(), String> {
        let outcome = self.publish(
            tag,
            proof,
            InstallIntent::Exact,
            |phase| {
                if let InstallPhase::Downloading(fraction) = phase {
                    progress(fraction);
                }
            },
            crate::signed::asset_url,
        )?;
        if let Some(warning) = outcome.receipt_warning() {
            crate::elog!("{}", warning.message());
        }
        if matches!(outcome, InstallOutcome::Installed(_)) {
            for (build, error) in version_storage::prune_old_versions(&[], tag) {
                crate::elog!(
                    "Could not remove old game build {build}: {}",
                    crate::launcher_log::safe_error(&error.to_string())
                );
            }
        }
        Ok(())
    }

    pub(in crate::backend) fn repair_cancellable(
        &self,
        tag: &str,
        proof: &GameProof,
        stop: Option<&crate::native_mods::Cancellation>,
        progress: impl Fn(InstallPhase),
    ) -> Result<InstallOutcome, String> {
        self.publish_cancellable(
            tag,
            proof,
            InstallIntent::Repair,
            stop,
            progress,
            crate::signed::asset_url,
        )
    }

    fn receipt_warning(
        &self,
        tag: &str,
        proof: &GameProof,
        failure: ReceiptFailure,
    ) -> Arc<NightlyReceiptWarning> {
        Arc::new(NightlyReceiptWarning {
            tag: tag.to_owned(),
            download: self.clone(),
            proof: proof.clone(),
            failure,
        })
    }

    fn publish(
        &self,
        tag: &str,
        proof: &GameProof,
        intent: InstallIntent,
        progress: impl Fn(InstallPhase),
        asset_url: impl Fn(&str, &str) -> String,
    ) -> Result<InstallOutcome, String> {
        self.publish_cancellable(tag, proof, intent, None, progress, asset_url)
    }

    fn publish_cancellable(
        &self,
        tag: &str,
        proof: &GameProof,
        intent: InstallIntent,
        stop: Option<&crate::native_mods::Cancellation>,
        progress: impl Fn(InstallPhase),
        asset_url: impl Fn(&str, &str) -> String,
    ) -> Result<InstallOutcome, String> {
        self.publish_with(
            tag,
            proof,
            intent,
            super::Transfer { stop, progress },
            asset_url,
            (
                &Base::from_env(),
                &sunrise_launcher_release_verify::trusted_keys_for(GAME_REPO),
            ),
        )
    }

    fn publish_with(
        &self,
        tag: &str,
        proof: &GameProof,
        intent: InstallIntent,
        transfer: super::Transfer<'_, impl Fn(InstallPhase)>,
        asset_url: impl Fn(&str, &str) -> String,
        (base, keys): (&Base, &[PublicKey]),
    ) -> Result<InstallOutcome, String> {
        let super::Transfer { stop, progress } = transfer;
        if let Some(stop) = stop {
            stop.check()?;
        }
        // A saved binding can reuse an archive regardless of which preference previously
        // installed it. Repair is explicit: it must also prove the new request marker.
        if intent == InstallIntent::Exact && self.is_installed(tag, proof) {
            return Ok(InstallOutcome::AlreadyInstalled(None));
        }
        let home = version_dir(tag);
        if intent == InstallIntent::Repair
            && parse_nightly_tag(&self.source).is_some_and(|n| n.date.is_none())
            && super::completion_marker(&home).is_ok_and(|complete| complete)
        {
            let registry = Registry::with_release(&data_dir(), LockRelease::Close)
                .map_err(|e| crate::native_mods::cache_error(e.into()))?;
            let _publication = registry
                .publication(LockMode::Exclusive)
                .map_err(|e| crate::native_mods::cache_error(e.into()))?;
            // A proved cache hit needs neither the archive nor a new image. A stale
            // receipt alone isn't a failed install: only a noted failure makes the
            // operation a receipt-only retry rather than an ordinary Install or Update.
            if self.installed_at(&home, tag, proof, intent).is_ok() {
                // An explicit download or repair also protects a matching automatic install.
                intent.download().mark(&home)?;
                let versions = versions_dir();
                let outcome = if crate::nightly::has_current_receipt(&versions, tag) {
                    InstallOutcome::AlreadyInstalled(None)
                } else {
                    let retry = crate::nightly::failed_install_receipt(&versions, tag);
                    progress(InstallPhase::Finishing);
                    let warning = super::save_nightly_receipt(&versions, tag)
                        .map(|failure| self.receipt_warning(tag, proof, failure));
                    if retry {
                        InstallOutcome::ReceiptOnly(warning)
                    } else {
                        InstallOutcome::AlreadyInstalled(warning)
                    }
                };
                return Ok(outcome);
            }
        }
        let release = Release {
            tag: tag.into(),
            name: String::new(),
            body: String::new(),
            date: String::new(),
            time: self.time.clone(),
            published_at: self.published_at.clone(),
            asset: (self.file != INDEX).then(|| (asset_url(&self.source, &self.file), self.size)),
            prerelease: false,
            nightly: Channel::of(&self.source).map(|_| self.source.clone()),
            target_commitish: None,
        };
        let sdk_file = |name| {
            base.release_file(&self.source, tag, name)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("{name}: {}", std::io::ErrorKind::NotFound))
        };
        let receipt_failure = if self.file == INDEX {
            let triple = sdk_target(self.requested).expect("the target of a validated download");
            let facts_sha = proof.facts.as_deref().ok_or_else(|| {
                crate::i18n::tr("The saved game download proof is invalid.").to_owned()
            })?;
            super::install_image(
                &release,
                tag,
                intent,
                stop,
                |target| self.installed_at(target, tag, proof, intent).is_ok(),
                |stage| {
                    if let Some(stop) = stop {
                        stop.check()?;
                    }
                    let game_index = sdk_file(INDEX)?;
                    sunrise_launcher_release_verify::check(
                        INDEX,
                        &proof.archive,
                        &sunrise_launcher_release_verify::sha256_hex(&game_index),
                    )?;
                    let facts = sdk_file(RELEASE_FILE)?;
                    sunrise_launcher_release_verify::check(
                        RELEASE_FILE,
                        facts_sha,
                        &sunrise_launcher_release_verify::sha256_hex(&facts),
                    )?;
                    let verified_facts =
                        release_selection::verify_release_facts(&self.source, tag, &facts, None)?;
                    let (top, slices) = stage_game(
                        stage,
                        tag,
                        triple,
                        (&game_index, &proof.archive, &verified_facts),
                        (base, keys),
                        (stop, &progress),
                    )
                    .map_err(|error| match error {
                        Refusal::Host => crate::i18n::trf(
                            "{tag} has no build for the selected game architecture.",
                            &[("tag", tag)],
                        ),
                        other => other.to_string(),
                    })?;
                    super::finish_image(&top, self.architecture(), Some((&facts, facts_sha)))?;
                    Artifact::record_sdk(&top, tag, slices)?;
                    Ok(top)
                },
            )?
        } else {
            let facts = if let Some(sha) = proof.facts.as_deref() {
                let bytes = fetch_small_cancellable(&asset_url(&self.source, RELEASE_FILE), stop)?
                    .ok_or_else(|| {
                        crate::i18n::trf(
                            "{file}: signed build facts are missing",
                            &[("file", RELEASE_FILE)],
                        )
                    })?;
                Some((bytes, sha))
            } else {
                None
            };
            super::install_as_cancellable(
                &release,
                tag,
                &proof.archive,
                self.requested,
                facts.as_ref().map(|(bytes, sha)| (bytes.as_slice(), *sha)),
                intent,
                super::Transfer { stop, progress },
            )?
        };
        self.installed_at(&home, tag, proof, intent)?;
        Ok(InstallOutcome::Installed(
            receipt_failure.map(|failure| self.receipt_warning(tag, proof, failure)),
        ))
    }

    pub(crate) fn is_installed(&self, tag: &str, proof: &GameProof) -> bool {
        self.installed_at(&version_dir(tag), tag, proof, InstallIntent::Exact)
            .is_ok()
    }

    fn installed_at(
        &self,
        home: &Path,
        tag: &str,
        proof: &GameProof,
        intent: InstallIntent,
    ) -> Result<Artifact, String> {
        let regular = |name: &str| {
            fs::symlink_metadata(home.join(name))
                .is_ok_and(|meta| meta.is_file() && !crate::native_cache::linked(&meta))
        };
        let image = if self.file == INDEX {
            if proof.facts.is_none() {
                return Err(super::existing_build(tag));
            }
            Artifact::from_sdk(home, tag, &proof.archive)?
        } else {
            Artifact::from_archive(home, tag, &proof.archive)?
        };
        let facts_match = proof.facts.as_deref().is_none_or(|sha| {
            regular(RELEASE_FILE)
                && fs::read(home.join(RELEASE_FILE))
                    .is_ok_and(|bytes| sunrise_launcher_release_verify::sha256_hex(&bytes) == sha)
        });
        // A cache-only download may have reached the same signed archive as a native
        // request falling back to x64. Its preference is not part of binary identity.
        let binary_matches = self.architecture().is_none_or(|architecture| {
            if !regular(GAME_BUILD_ARCHITECTURE) {
                return false;
            }
            fs::read(home.join(GAME_BUILD_ARCHITECTURE))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<InstalledGameArchitecture>(&bytes).ok())
                .is_some_and(|actual| {
                    actual.binary == architecture.binary
                        && (intent == InstallIntent::Exact
                            || actual.requested == architecture.requested)
                })
        });
        if !facts_match || !binary_matches {
            return Err(super::existing_build(tag));
        }
        Ok(image)
    }
}

/// Error returned by [`prove_release_files_verified`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProveError(String);

impl std::fmt::Display for ProveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<ProveError> for String {
    fn from(error: ProveError) -> Self {
        error.0
    }
}

fn check_release_commit(
    source: &str,
    tag: &str,
    target_commitish: Option<&str>,
) -> Result<(), ProveError> {
    let invalid = || {
        ProveError(crate::i18n::trf(
            "No exact download matches the saved build {version}.",
            &[("version", tag)],
        ))
    };
    let required = requires_release_file(source, tag);
    match target_commitish {
        Some(tc) => {
            if let Some(channel) = Channel::of(source) {
                let ok = parse_build(channel, tag).is_some_and(|build| {
                    release_selection::full_commit(tc) && tc.starts_with(build.commit)
                });
                if !ok {
                    return Err(invalid());
                }
            } else if required && !release_selection::full_commit(tc) {
                return Err(invalid());
            }
        }
        None if required => return Err(invalid()),
        None => {}
    }
    Ok(())
}

/// Verifies signed `SHA256SUMS` digests and S3 `sunrise-release.json` facts when required or listed.
pub(crate) fn prove_release_files_verified<E: Into<String>>(
    source: &str,
    tag: &str,
    file: &str,
    require_facts: bool,
    expected_commit: Option<&str>,
    keys: &[PublicKey],
    fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, E>,
) -> Result<(GameProof, Option<release_selection::VerifiedReleaseFacts>), ProveError> {
    use sunrise_launcher_release_verify as verify;
    if requires_release_file(source, tag)
        && !expected_commit.is_some_and(release_selection::full_commit)
    {
        return Err(ProveError(format!(
            "{tag} is missing its full release commit, so it can't be verified."
        )));
    }
    let channel = Channel::of(source);
    let sums = fetch(SUMS).map_err(|e| ProveError(e.into()))?;
    let signature = fetch(if channel.is_some() {
        SIGNATURE_V2
    } else {
        SIGNATURE
    })
    .map_err(|e| ProveError(e.into()))?
    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let digest = |name: &str| match channel {
        Some(channel) => verify::build_digest(
            channel,
            tag,
            name,
            sums.as_deref(),
            signature.as_deref(),
            keys,
        ),
        None => verify::signed_digest(tag, name, sums.as_deref(), signature.as_deref(), keys),
    };
    let archive = digest(file).map_err(ProveError)?;
    let must_have_facts = require_facts || requires_release_file(source, tag);
    let facts_digest = if must_have_facts {
        Some(digest(RELEASE_FILE).map_err(ProveError)?)
    } else {
        digest(RELEASE_FILE).ok()
    };
    let verified_facts = if let Some(expected_sha) = facts_digest.as_deref() {
        let bytes = fetch(RELEASE_FILE)
            .map_err(|e| ProveError(e.into()))?
            .ok_or_else(|| {
                ProveError(crate::i18n::trf(
                    "{file}: signed build facts are missing",
                    &[("file", RELEASE_FILE)],
                ))
            })?;
        verify::check(RELEASE_FILE, expected_sha, &verify::sha256_hex(&bytes))
            .map_err(ProveError)?;
        Some(
            release_selection::verify_release_facts(source, tag, &bytes, expected_commit)
                .map_err(|e| ProveError(e.into()))?,
        )
    } else {
        None
    };
    Ok((
        GameProof {
            archive,
            facts: facts_digest,
        },
        verified_facts,
    ))
}

/// Verify the signed `SHA256SUMS` digest for `file` and `sunrise-release.json` when required or listed.
#[cfg(test)]
pub(crate) fn prove_release_files(
    source: &str,
    tag: &str,
    file: &str,
    require_facts: bool,
    keys: &[PublicKey],
    fetch: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
) -> Result<GameProof, String> {
    prove_release_files_verified(source, tag, file, require_facts, None, keys, fetch)
        .map(|(proof, _)| proof)
        .map_err(Into::into)
}

pub(in crate::backend) fn sdk_target(requested: Option<GameArchitecture>) -> Option<&'static str> {
    sdk_target_for(
        std::env::consts::OS,
        native_windows_architecture(),
        std::env::consts::ARCH,
        requested,
    )
}

/// Resolve the SDK client-slice target using the same Windows compatibility rules as player
/// archives: x64 runs natively on x64 and under emulation on Windows ARM64, both when x64 is
/// explicitly selected and as the ARM64-to-x64 fallback.
fn sdk_target_for(
    os: &str,
    windows_arch: Option<&str>,
    arch: &str,
    requested: Option<GameArchitecture>,
) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("windows", _) => {
            let requested = requested.unwrap_or_default();
            let (primary, fallback) = game_assets_for("windows", windows_arch, arch, requested)?;
            let allows_x64 = architecture_for_asset(primary) == Some(GameArchitecture::X64)
                || fallback.and_then(architecture_for_asset) == Some(GameArchitecture::X64);
            allows_x64.then_some(crate::rust_toolchain::WINDOWS_X64_TARGET)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod dated_recovery_tests {
    use super::*;

    #[test]
    fn with_dated_source_preserves_file_and_requested_arch_and_rejects_mismatches() {
        let requested = if cfg!(windows) {
            Some(GameArchitecture::Arm64)
        } else {
            None
        };
        let saved = GameDownload {
            source: "nightly-26.4".into(),
            file: INDEX.into(),
            size: 1234,
            requested,
            time: "2026-12-20T00:00:00Z".into(),
            published_at: "2026-12-20T00:00:00Z".into(),
        };
        let tag = "nightly-26.4-2026-12-20-1a2b3c4";
        let recovered = saved
            .with_dated_source("nightly-26.4-2026-12-20", tag)
            .unwrap();
        assert_eq!(recovered.source(), "nightly-26.4-2026-12-20");
        assert_eq!(recovered.file(), saved.file());
        assert_eq!(recovered.requested(), saved.requested());
        assert_eq!(recovered.size, saved.size);
        assert_eq!(recovered.time, saved.time);
        assert_eq!(recovered.published_at, saved.published_at);

        assert!(saved
            .with_dated_source("nightly-26.3-2026-12-20", tag)
            .is_err());
        assert!(saved
            .with_dated_source("nightly-26.4-2026-12-19", tag)
            .is_err());
        assert!(saved.with_dated_source("nightly-26.4", tag).is_err());
        assert!(saved
            .with_dated_source("nightly-26.4-2026-12-20", "nightly-26.3-2026-12-20-1a2b3c4")
            .is_err());
    }
}
