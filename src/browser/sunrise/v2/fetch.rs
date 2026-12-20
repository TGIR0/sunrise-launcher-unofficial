use crate::i18n::{tr, trf};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::time::Duration;
use sunrise_launcher_smod::index_v2;

/// Structured outcome of fetching and framing a signed registry index file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FetchError {
    NotFound(String),
    Other(String),
    MissingSignature(String),
}

impl FetchError {
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::NotFound(msg) | Self::Other(msg) | Self::MissingSignature(msg) => msg,
        }
    }
}

/// Splits `index.signed` after its fourth line and verifies the signature lines are UTF-8.
pub(super) fn split_signed(mut bytes: Vec<u8>) -> Result<(Vec<u8>, Vec<u8>), FetchError> {
    let end = bytes
        .iter()
        .enumerate()
        .filter(|&(_, &b)| b == b'\n')
        .nth(3)
        .map(|(i, _)| i + 1)
        .ok_or_else(|| {
            FetchError::MissingSignature(tr("The mod registry file has no signature.").to_owned())
        })?;
    let index = bytes.split_off(end);
    if let Err(err) = std::str::from_utf8(&bytes) {
        return Err(FetchError::MissingSignature(format!(
            "invalid UTF-8 signature: {err}"
        )));
    }
    Ok((index, bytes))
}

pub(super) fn fetch_raw(source: &str) -> Result<(Vec<u8>, Vec<u8>), FetchError> {
    let loopback = is_debug_loopback(source);
    if source.starts_with("http://") && !loopback {
        return Err(FetchError::Other(
            tr("The mod registry requires HTTPS.").into(),
        ));
    }
    let max = index_v2::MAX_SIGNATURE + index_v2::MAX_INDEX;
    let too_large = || tr("The mod registry index is too large.").to_owned();
    let direct = source == super::INDEX_URL || source == super::INDEX_V3_URL;
    let bytes = if source.starts_with("https://") || loopback {
        fetch_http_bytes(source, loopback, direct, max, too_large())?
    } else {
        read_bounded_file(Path::new(source), max, too_large())?
    };
    split_signed(bytes)
}

fn is_debug_loopback(source: &str) -> bool {
    cfg!(any(test, debug_assertions))
        && url::Url::parse(source).is_ok_and(|parsed| {
            parsed.scheme() == "http"
                && parsed.host_str() == Some("127.0.0.1")
                && parsed.port().is_some()
                && parsed.username().is_empty()
                && parsed.password().is_none()
        })
}

fn fetch_http_bytes(
    url: &str,
    loopback: bool,
    direct: bool,
    max_bytes: u64,
    too_large: String,
) -> Result<Vec<u8>, FetchError> {
    let agent = if loopback {
        ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout(Duration::from_secs(2))
            .build()
    } else {
        let slot = if direct {
            "sunrise-index-v2-direct"
        } else {
            "sunrise-index-v2"
        };
        crate::proxy::agent(slot, url, |builder| {
            let builder = builder.https_only(true).timeout(Duration::from_secs(10));
            if direct {
                builder.redirects(0)
            } else {
                builder
            }
        })
        .map_err(FetchError::Other)?
    };

    let response = agent
        .get(url)
        .set("User-Agent", crate::proxy::USER_AGENT)
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(404, _) => {
                FetchError::NotFound(trf("The mod registry answered {code}.", &[("code", "404")]))
            }
            ureq::Error::Status(code, _) => FetchError::Other(trf(
                "The mod registry answered {code}.",
                &[("code", &code.to_string())],
            )),
            ureq::Error::Transport(transport) => FetchError::Other(trf(
                "The mod registry can't be reached: {error}",
                &[("error", &transport.to_string())],
            )),
        })?;
    if response.status() != 200 || response.header("Content-Range").is_some() {
        return Err(FetchError::Other(
            tr("The mod registry didn't send the full index.").into(),
        ));
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| FetchError::Other(e.to_string()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(FetchError::Other(too_large));
    }
    Ok(bytes)
}

pub(super) fn read_bounded_file(
    path: &Path,
    max_bytes: u64,
    too_large: String,
) -> Result<Vec<u8>, FetchError> {
    let file = fs::File::open(path).map_err(|e| {
        let msg = format!("{}: {e}", path.display());
        if e.kind() == ErrorKind::NotFound {
            FetchError::NotFound(msg)
        } else {
            FetchError::Other(msg)
        }
    })?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| FetchError::Other(format!("{}: {e}", path.display())))?;
    if bytes.len() as u64 > max_bytes {
        return Err(FetchError::Other(too_large));
    }
    Ok(bytes)
}

pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".sunrise-v2-")
        .tempfile_in(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    temp.write_all(bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    temp.as_file()
        .sync_all()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    temp.persist(path)
        .map_err(|e| format!("{}: {}", path.display(), e.error))?;
    Ok(())
}
