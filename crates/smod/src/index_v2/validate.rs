use super::{
    Build, Category, Collection, Index, LEGACY_GAME_LINE, MAX_PROJECT_CATEGORIES, Project, Release,
    Revoked, SCHEMA_V3, VerifyError, valid_mod_id,
};
use std::collections::{HashMap, HashSet};

fn malformed(message: impl Into<String>) -> VerifyError {
    VerifyError::Malformed(message.into())
}

pub(super) fn check_index(index: &Index, expected_schema: u32) -> Result<(), VerifyError> {
    if index.schema != expected_schema {
        return Err(malformed(format!(
            "unsupported registry index schema {}, expected {expected_schema}",
            index.schema
        )));
    }
    parse_rfc3339_utc(&index.generated).map_err(|e| malformed(format!("generated: {e}")))?;

    let v3 = expected_schema == SCHEMA_V3;
    check_builds(&index.builds, v3)?;
    let declared_categories = check_categories(&index.categories)?;
    let seen_projects = check_projects(&index.projects, &declared_categories, v3)?;
    check_collections(&index.collections, &seen_projects, index)?;
    check_revoked(&index.revoked)?;
    Ok(())
}

fn check_builds(builds: &[Build], v3: bool) -> Result<(), VerifyError> {
    let mut seen_builds = HashSet::new();
    for build in builds {
        let valid_id = if v3 {
            valid_build_id_v3(&build.id)
        } else {
            valid_build_id_v2(&build.id)
        };
        if !valid_id {
            return Err(malformed(format!(
                "invalid offered build id {:?}",
                build.id
            )));
        }
        if !crate::manifest::revision(&build.commit) {
            return Err(malformed(format!(
                "build {:?}: invalid commit {:?}",
                build.id, build.commit
            )));
        }
        if (build.id.starts_with("nightly-") || build.id.starts_with("dev-"))
            && build
                .id
                .rsplit_once('-')
                .is_none_or(|(_, short)| !build.commit.starts_with(short))
        {
            return Err(malformed(format!(
                "build {:?}: commit {:?} does not match build id",
                build.id, build.commit
            )));
        }
        if v3 {
            check_build_game_v3(build)?;
        }
        if !seen_builds.insert(build.id.as_str()) {
            return Err(malformed(format!(
                "duplicate offered build id {:?}",
                build.id
            )));
        }
    }
    Ok(())
}

fn check_build_game_v3(build: &Build) -> Result<(), VerifyError> {
    let Some(game) = build.game.as_deref() else {
        return Err(malformed(format!(
            "build {:?}: missing required game line in schema {SCHEMA_V3}",
            build.id
        )));
    };
    if !is_game_version(game) {
        return Err(malformed(format!(
            "build {:?}: invalid game version {:?}",
            build.id, game
        )));
    }
    if build_game_line(&build.id) != Some(game) {
        return Err(malformed(format!(
            "build {:?}: game {:?} does not match build id",
            build.id, game
        )));
    }
    Ok(())
}

fn check_categories(categories: &[Category]) -> Result<HashMap<&str, &Category>, VerifyError> {
    let mut declared = HashMap::new();
    for category in categories {
        if !valid_slug(&category.id) {
            return Err(malformed(format!("invalid category id {:?}", category.id)));
        }
        if declared.insert(category.id.as_str(), category).is_some() {
            return Err(malformed(format!(
                "duplicate category id {:?}",
                category.id
            )));
        }
        if !valid_slug(&category.icon) {
            return Err(malformed(format!(
                "category {:?}: invalid icon {:?}",
                category.id, category.icon
            )));
        }
    }
    Ok(declared)
}

fn check_projects<'a>(
    projects: &'a [Project],
    declared_categories: &HashMap<&str, &Category>,
    v3: bool,
) -> Result<HashSet<&'a str>, VerifyError> {
    let mut seen_projects = HashSet::new();
    let mut seen_slugs = HashSet::new();
    let mut seen_repo_paths = HashSet::new();
    for project in projects {
        check_project(
            project,
            declared_categories,
            &mut seen_projects,
            &mut seen_slugs,
            &mut seen_repo_paths,
            v3,
        )?;
    }
    Ok(seen_projects)
}

fn check_project<'a>(
    project: &'a Project,
    declared_categories: &HashMap<&str, &Category>,
    seen_projects: &mut HashSet<&'a str>,
    seen_slugs: &mut HashSet<&'a str>,
    seen_repo_paths: &mut HashSet<(u64, &'a str)>,
    v3: bool,
) -> Result<(), VerifyError> {
    if !valid_project_id(&project.id) {
        return Err(malformed(format!("invalid project id {:?}", project.id)));
    }
    if !seen_projects.insert(project.id.as_str()) {
        return Err(malformed(format!("duplicate project id {:?}", project.id)));
    }
    if !valid_slug(&project.slug) {
        return Err(malformed(format!(
            "{}: invalid slug {:?}",
            project.id, project.slug
        )));
    }
    if !seen_slugs.insert(project.slug.as_str()) {
        return Err(malformed(format!(
            "duplicate project slug {:?}",
            project.slug
        )));
    }
    if !valid_mod_id(&project.mod_id) {
        return Err(malformed(format!(
            "{}: invalid mod id {:?}",
            project.id, project.mod_id
        )));
    }
    if project.name.trim().is_empty()
        || project.summary.trim().is_empty()
        || project.description.trim().is_empty()
        || project.license.trim().is_empty()
    {
        return Err(malformed(format!(
            "{}: name, summary, description, and license must be non-empty",
            project.id
        )));
    }
    check_project_links_and_media(project)?;
    check_project_categories(project, declared_categories)?;
    check_project_repository(project, seen_repo_paths)?;
    check_project_releases(project, v3)
}

fn check_project_links_and_media(project: &Project) -> Result<(), VerifyError> {
    for (field, url) in [
        ("homepage", &project.homepage),
        ("issues", &project.issues),
        ("source", &project.source),
    ] {
        if let Some(url) = url {
            check_http_url(url).map_err(|e| malformed(format!("{}: {field}: {e}", project.id)))?;
        }
    }
    check_page_path(&project.id, &project.icon)
        .map_err(|e| malformed(format!("{}: icon: {e}", project.id)))?;
    if project.screenshots.is_empty() {
        return Err(malformed(format!(
            "{}: project must have at least one screenshot",
            project.id
        )));
    }
    for screenshot in &project.screenshots {
        check_page_path(&project.id, &screenshot.path)
            .map_err(|e| malformed(format!("{}: screenshot: {e}", project.id)))?;
    }
    Ok(())
}

fn check_project_categories(
    project: &Project,
    declared_categories: &HashMap<&str, &Category>,
) -> Result<(), VerifyError> {
    if project.categories.len() > MAX_PROJECT_CATEGORIES {
        return Err(malformed(format!(
            "{}: at most {MAX_PROJECT_CATEGORIES} categories are allowed",
            project.id
        )));
    }
    let mut seen = HashSet::new();
    for category in &project.categories {
        if !seen.insert(category.as_str()) {
            return Err(malformed(format!(
                "{}: duplicate category {category:?}",
                project.id
            )));
        }
        let Some(declared) = declared_categories.get(category.as_str()) else {
            return Err(malformed(format!(
                "{}: undeclared category {category:?}",
                project.id
            )));
        };
        if !declared.kinds.contains(&project.kind) {
            return Err(malformed(format!(
                "{}: category {category:?} does not apply to kind {:?}",
                project.id,
                project.kind.name()
            )));
        }
    }
    Ok(())
}

fn check_project_repository<'a>(
    project: &'a Project,
    seen_repo_paths: &mut HashSet<(u64, &'a str)>,
) -> Result<(), VerifyError> {
    if project.repository.id == 0 {
        return Err(malformed(format!(
            "{}: repository.id must be positive",
            project.id
        )));
    }
    check_repo_name(&project.repository.name)
        .map_err(|e| malformed(format!("{}: repository.name: {e}", project.id)))?;
    check_package_path(&project.repository.path)
        .map_err(|e| malformed(format!("{}: repository.path: {e}", project.id)))?;
    if !seen_repo_paths.insert((project.repository.id, project.repository.path.as_str())) {
        return Err(malformed(format!(
            "{}: duplicate repository ({}, {:?})",
            project.id, project.repository.id, project.repository.path
        )));
    }
    if !valid_token(&project.workflow) || project.workflow.contains('@') {
        return Err(malformed(format!(
            "{}: invalid workflow {:?}",
            project.id, project.workflow
        )));
    }
    Ok(())
}

fn check_project_releases(project: &Project, v3: bool) -> Result<(), VerifyError> {
    if project.releases.is_empty() {
        return Err(malformed(format!(
            "{}: project must have at least one release",
            project.id
        )));
    }
    let mut seen_versions = HashSet::new();
    for release in &project.releases {
        check_release(&project.id, &project.workflow, release, v3)?;
        if !seen_versions.insert(release.version.as_str()) {
            return Err(malformed(format!(
                "{}: duplicate release version {:?}",
                project.id, release.version
            )));
        }
    }
    Ok(())
}

fn check_collections(
    collections: &[Collection],
    seen_projects: &HashSet<&str>,
    index: &Index,
) -> Result<(), VerifyError> {
    let mut seen_collections = HashSet::new();
    for collection in collections {
        let id = &collection.id;
        if !valid_project_id(id) || seen_projects.contains(id.as_str()) {
            return Err(malformed(format!("invalid collection id {id:?}")));
        }
        if !seen_collections.insert(id.as_str()) {
            return Err(malformed(format!("duplicate collection id {id:?}")));
        }
        if collection.name.trim().is_empty() || collection.summary.trim().is_empty() {
            return Err(malformed(format!(
                "collection {id}: name and summary must be non-empty"
            )));
        }
        check_page_path(id, &collection.icon)
            .map_err(|e| malformed(format!("collection {id}: icon: {e}")))?;
        if collection.members.len() < 2 || !collection.members.iter().any(|m| m.default) {
            return Err(malformed(format!(
                "collection {id}: needs at least two members and one picked by default"
            )));
        }
        let mut members = HashSet::new();
        for member in &collection.members {
            let Some(project) = index.project(&member.project) else {
                return Err(malformed(format!(
                    "collection {id}: member {:?} is not a listed project",
                    member.project
                )));
            };
            if !members.insert(member.project.as_str()) {
                return Err(malformed(format!(
                    "collection {id}: member {:?} is listed twice",
                    member.project
                )));
            }
            let owner = project
                .repository
                .name
                .split_once('/')
                .map(|(owner, _)| owner);
            if owner != Some(collection.publisher.as_str()) {
                return Err(malformed(format!(
                    "collection {id}: member {} is not published by {:?}",
                    member.project, collection.publisher
                )));
            }
        }
    }
    Ok(())
}

fn check_revoked(revoked: &[Revoked]) -> Result<(), VerifyError> {
    let mut seen_revoked = HashSet::new();
    for row in revoked {
        if !valid_project_id(&row.project) {
            return Err(malformed(format!(
                "revoked: invalid project id {:?}",
                row.project
            )));
        }
        if let Some(hash) = &row.sha256 {
            check_hex64(hash)
                .map_err(|e| malformed(format!("revoked {}: sha256: {e}", row.project)))?;
        }
        if row.reason.trim().is_empty() {
            return Err(malformed(format!(
                "revoked {}: reason must be non-empty",
                row.project
            )));
        }
        check_date(&row.date)
            .map_err(|e| malformed(format!("revoked {}: date: {e}", row.project)))?;
        if !seen_revoked.insert((row.project.as_str(), row.sha256.as_deref())) {
            return Err(malformed(format!(
                "revoked {}: duplicate takedown row",
                row.project
            )));
        }
    }
    Ok(())
}

fn check_release(
    project_id: &str,
    project_workflow: &str,
    release: &Release,
    v3: bool,
) -> Result<(), VerifyError> {
    let at = |msg: String| malformed(format!("{project_id} {}: {msg}", release.version));
    let valid_build = if v3 {
        valid_build_id_v3
    } else {
        valid_build_id_v2
    };
    semver::Version::parse(&release.version).map_err(|e| {
        malformed(format!(
            "{project_id}: invalid release version {:?}: {e}",
            release.version
        ))
    })?;
    check_date(&release.published).map_err(|e| at(format!("published: {e}")))?;
    if !valid_build(&release.sunrise) {
        return Err(at(format!("invalid sunrise build {:?}", release.sunrise)));
    }
    check_release_workflow(project_workflow, &release.workflow)
        .map_err(|e| at(format!("workflow: {e}")))?;
    if release.repository == Some(0) {
        return Err(at("repository must be positive".into()));
    }
    check_release_verdicts(release, valid_build, &at)?;
    check_https_url(&release.file.url).map_err(|e| at(format!("file.url: {e}")))?;
    if release.file.size == 0 {
        return Err(at("file.size must be positive".into()));
    }
    check_hex64(&release.file.sha256).map_err(|e| at(format!("file.sha256: {e}")))?;
    check_https_url(&release.file.attestation).map_err(|e| at(format!("file.attestation: {e}")))?;
    for dep in &release.dependencies {
        if !valid_mod_id(&dep.mod_id) {
            return Err(at(format!("dependency: invalid mod id {:?}", dep.mod_id)));
        }
        if let Some(provider) = &dep.project
            && !valid_project_id(provider)
        {
            return Err(at(format!("dependency: invalid project id {provider:?}")));
        }
    }
    Ok(())
}

fn check_release_verdicts(
    release: &Release,
    valid_build: fn(&str) -> bool,
    at: &impl Fn(String) -> VerifyError,
) -> Result<(), VerifyError> {
    let mut seen_verdicts = HashSet::new();
    for build in &release.fits {
        if !valid_build(build) {
            return Err(at(format!("invalid fits entry {build:?}")));
        }
        if !seen_verdicts.insert(build.as_str()) {
            return Err(at(format!("duplicate fits entry {build:?}")));
        }
    }
    for build in &release.does_not_fit {
        if !valid_build(build) {
            return Err(at(format!("invalid does_not_fit entry {build:?}")));
        }
        if !seen_verdicts.insert(build.as_str()) {
            return Err(at(format!("duplicate or conflicting fit entry {build:?}")));
        }
    }
    for entry in &release.dependency_unavailable {
        if !valid_build(&entry.build) {
            return Err(at(format!(
                "invalid dependency_unavailable build {:?}",
                entry.build
            )));
        }
        if !valid_mod_id(&entry.mod_id) {
            return Err(at(format!(
                "dependency_unavailable: invalid mod id {:?}",
                entry.mod_id
            )));
        }
    }
    Ok(())
}

/// True for a canonical 2- or 3-part Minecraft game version (`26.3`, `26.4`, `26.4.1`) with no leading zeros.
pub fn is_game_version(text: &str) -> bool {
    let mut parts = text.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(second) = parts.next() else {
        return false;
    };
    let third = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let canonical = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    canonical(first) && canonical(second) && third.is_none_or(canonical)
}

/// Extracts the Minecraft game line implied by a valid Sunrise build ID across v2 and v3 formats.
pub fn build_game_line(id: &str) -> Option<&str> {
    for channel in ["nightly", "dev"] {
        if let Some(rest) = id.strip_prefix(channel).and_then(|r| r.strip_prefix('-')) {
            if is_date_and_commit(rest) {
                return Some(LEGACY_GAME_LINE);
            }
            let (game, tail) = rest.split_once('-')?;
            if is_game_version(game) && is_date_and_commit(tail) {
                return Some(game);
            }
            return None;
        }
    }
    let (game, version) = id.split_once('-')?;
    if is_game_version(game)
        && semver::Version::parse(version)
            .is_ok_and(|semver| semver.pre.is_empty() && semver.build.is_empty())
    {
        return Some(game);
    }
    None
}

/// True for an 8-character ASCII base62 project ID (`0-9`, `A-Z`, `a-z`).
pub fn valid_project_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// True for a valid project slug (`a-z`, `0-9`, `-`, `_`, non-empty).
pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// True for a schema-2 Sunrise build ID (stable or legacy unversioned Nightly/Dev).
pub fn valid_build_id(id: &str) -> bool {
    valid_build_id_v2(id)
}

/// True for a schema-2 Sunrise build ID: stable or legacy unversioned Nightly/Dev only.
pub fn valid_build_id_v2(id: &str) -> bool {
    is_legacy_channel_build(id, "nightly")
        || is_legacy_channel_build(id, "dev")
        || is_stable_build_v2(id)
}

/// True for a schema-3 Sunrise build ID: stable, legacy Nightly/Dev, or versioned Nightly/Dev.
pub fn valid_build_id_v3(id: &str) -> bool {
    build_game_line(id).is_some()
}

fn is_legacy_channel_build(id: &str, channel: &str) -> bool {
    id.strip_prefix(channel)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(is_date_and_commit)
}

fn is_date_and_commit(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    if bytes.len() < 12 || bytes[10] != b'-' {
        return false;
    }
    let date = &bytes[..10];
    let commit = &bytes[11..];
    check_date_bytes(date).is_ok()
        && (7..=40).contains(&commit.len())
        && commit
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_stable_build_v2(id: &str) -> bool {
    let Some((game, version)) = id.split_once('-') else {
        return false;
    };
    // Shipped v2 consumers parse each game-version component as u64.
    is_game_version(game)
        && game.split('.').all(|part| part.parse::<u64>().is_ok())
        && semver::Version::parse(version)
            .is_ok_and(|semver| semver.pre.is_empty() && semver.build.is_empty())
}

/// Parses an RFC 3339 timestamp into UTC Unix seconds.
pub fn parse_rfc3339_utc(text: &str) -> Result<i64, String> {
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(format!("invalid RFC 3339 timestamp {text:?}"));
    }
    let year = i64::from(parse_ascii_digits(&bytes[0..4]).map_err(|e| e.to_string())?);
    let month = parse_ascii_digits(&bytes[5..7]).map_err(|e| e.to_string())?;
    let day = parse_ascii_digits(&bytes[8..10]).map_err(|e| e.to_string())?;
    let hour = parse_ascii_digits(&bytes[11..13]).map_err(|e| e.to_string())?;
    let minute = parse_ascii_digits(&bytes[14..16]).map_err(|e| e.to_string())?;
    let second = parse_ascii_digits(&bytes[17..19]).map_err(|e| e.to_string())?;

    validate_calendar_date(year, month, day).map_err(|e| e.to_string())?;
    if hour > 23 || minute > 59 || second > 60 {
        return Err(format!("invalid time in timestamp {text:?}"));
    }
    let offset_secs = parse_rfc3339_offset(&bytes[19..], text).map_err(|e| e.to_string())?;
    let days = days_from_civil(year, month, day);
    days.checked_mul(86_400)
        .and_then(|d| {
            d.checked_add(
                i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second.min(59)),
            )
        })
        .and_then(|t| t.checked_sub(offset_secs))
        .ok_or_else(|| format!("timestamp out of range: {text:?}"))
}

fn parse_rfc3339_offset(mut rest: &[u8], text: &str) -> Result<i64, VerifyError> {
    if let Some(after_dot) = rest.strip_prefix(b".") {
        let frac_len = after_dot.iter().take_while(|b| b.is_ascii_digit()).count();
        if frac_len == 0 {
            return Err(malformed(format!(
                "empty fractional seconds in timestamp {text:?}"
            )));
        }
        rest = &after_dot[frac_len..];
    }
    match rest {
        b"Z" | b"z" => Ok(0),
        r if r.len() == 6 && matches!(r[0], b'+' | b'-') && r[3] == b':' => {
            let off_h = i64::from(parse_ascii_digits(&r[1..3])?);
            let off_m = i64::from(parse_ascii_digits(&r[4..6])?);
            if off_h > 23 || off_m > 59 {
                return Err(malformed(format!(
                    "out-of-range timezone offset in timestamp {text:?}"
                )));
            }
            let total = off_h * 3600 + off_m * 60;
            Ok(if r[0] == b'+' { total } else { -total })
        }
        _ => Err(malformed(format!(
            "invalid timezone offset in timestamp {text:?}"
        ))),
    }
}

fn check_release_workflow(
    project_workflow: &str,
    release_workflow: &str,
) -> Result<(), VerifyError> {
    let Some((path, reference)) = release_workflow.split_once('@') else {
        return Err(malformed(format!(
            "expected {project_workflow:?} at refs/tags/release-v<number>, got {release_workflow:?}"
        )));
    };
    if path != project_workflow {
        return Err(malformed(format!(
            "workflow path {path:?} does not match project workflow {project_workflow:?}"
        )));
    }
    let Some(version_num) = reference.strip_prefix("refs/tags/release-v") else {
        return Err(malformed(format!(
            "expected refs/tags/release-v<number>, got {reference:?}"
        )));
    };
    if version_num.is_empty() || !version_num.bytes().all(|b| b.is_ascii_digit()) {
        return Err(malformed(format!(
            "expected numeric release-v<number> tag, got {reference:?}"
        )));
    }
    Ok(())
}

fn valid_token(s: &str) -> bool {
    !s.is_empty()
        && !s
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
}

fn check_https_url(url: &str) -> Result<(), VerifyError> {
    parse_web_url(url, true)
}

fn check_http_url(url: &str) -> Result<(), VerifyError> {
    parse_web_url(url, false)
}

fn parse_web_url(text: &str, https_only: bool) -> Result<(), VerifyError> {
    if text.contains('\\') || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(malformed(format!("invalid characters in URL {text:?}")));
    }
    // Reject empty authority, empty user, and empty port that `url::Url::parse` forgives.
    let authority = text
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    if authority.is_empty() {
        return Err(malformed(format!("URL {text:?} is missing a host")));
    }
    if authority.contains('@') {
        return Err(malformed(format!(
            "URL {text:?} must not contain credentials"
        )));
    }
    if authority.ends_with(':') {
        return Err(malformed(format!("URL {text:?} has an invalid port")));
    }
    let url = url::Url::parse(text).map_err(|e| malformed(format!("invalid URL {text:?}: {e}")))?;
    match url.scheme() {
        "https" => (),
        "http" if !https_only => (),
        _ if https_only => {
            return Err(malformed(format!("expected an https:// URL, got {text:?}")));
        }
        _ => {
            return Err(malformed(format!(
                "expected an http(s):// URL, got {text:?}"
            )));
        }
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(malformed(format!("URL {text:?} is missing a host")));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(malformed(format!(
            "URL {text:?} must not contain credentials"
        )));
    }
    Ok(())
}

pub(super) fn check_hex64(value: &str) -> Result<(), VerifyError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(malformed(format!(
            "expected 64 lowercase hex characters, got {value:?}"
        )));
    }
    Ok(())
}

fn check_repo_name(name: &str) -> Result<(), VerifyError> {
    let Some((owner, repo)) = name.split_once('/') else {
        return Err(malformed(format!("expected owner/repo, got {name:?}")));
    };
    if owner.is_empty()
        || repo.is_empty()
        || repo.contains('/')
        || owner == "."
        || owner == ".."
        || repo == "."
        || repo == ".."
        || !valid_token(name)
    {
        return Err(malformed(format!("invalid owner/repo {name:?}")));
    }
    Ok(())
}

fn check_package_path(path: &str) -> Result<(), VerifyError> {
    if path == "." {
        return Ok(());
    }
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.bytes().any(|b| b.is_ascii_control())
    {
        return Err(malformed(format!("invalid package path {path:?}")));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(malformed(format!("invalid package path {path:?}")));
        }
    }
    Ok(())
}

pub(super) fn is_safe_relative_url_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains('?')
        || path.contains('#')
        || path.contains("://")
        || path
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return false;
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return false;
        }
        let lower = segment.to_ascii_lowercase();
        if lower.contains("%2f")
            || lower.contains("%5c")
            || matches!(lower.as_str(), "%2e" | "%2e%2e" | ".%2e" | "%2e.")
        {
            return false;
        }
    }
    true
}

fn check_page_path(project_id: &str, path: &str) -> Result<(), VerifyError> {
    let expected_prefix = format!("pages/{project_id}/");
    if !path.starts_with(&expected_prefix) || !is_safe_relative_url_path(path) {
        return Err(malformed(format!(
            "expected a relative path under {expected_prefix:?}, got {path:?}"
        )));
    }
    Ok(())
}

fn check_date(text: &str) -> Result<(), VerifyError> {
    check_date_bytes(text.as_bytes()).map_err(|e| malformed(format!("{e} in {text:?}")))
}

fn check_date_bytes(bytes: &[u8]) -> Result<(), VerifyError> {
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(malformed("expected YYYY-MM-DD date"));
    }
    let year = i64::from(parse_ascii_digits(&bytes[0..4])?);
    let month = parse_ascii_digits(&bytes[5..7])?;
    let day = parse_ascii_digits(&bytes[8..10])?;
    validate_calendar_date(year, month, day)
}

fn parse_ascii_digits(bytes: &[u8]) -> Result<u32, VerifyError> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(malformed("expected ASCII digits"));
    }
    let mut value = 0u32;
    for &b in bytes {
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u32::from(b - b'0')))
            .ok_or_else(|| malformed("integer overflow"))?;
    }
    Ok(value)
}

fn validate_calendar_date(year: i64, month: u32, day: u32) -> Result<(), VerifyError> {
    if !(1..=12).contains(&month) {
        return Err(malformed(format!("month {month} out of range")));
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => unreachable!(),
    };
    if day == 0 || day > max_day {
        return Err(malformed(format!(
            "day {day} out of range for {year:04}-{month:02}"
        )));
    }
    Ok(())
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_stable_build_id_keeps_shipped_u64_bounds_while_v3_allows_canonical_mc() {
        let max_u64 = format!("{}.1-0.1.0", u64::MAX);
        assert!(valid_build_id_v2(&max_u64));
        assert!(valid_build_id_v3(&max_u64));

        let above_u64 = "18446744073709551616.1-0.1.0";
        assert!(!valid_build_id_v2(above_u64));
        assert!(!valid_build_id(above_u64));
        assert!(valid_build_id_v3(above_u64));
        assert_eq!(build_game_line(above_u64), Some("18446744073709551616.1"));
    }
}
