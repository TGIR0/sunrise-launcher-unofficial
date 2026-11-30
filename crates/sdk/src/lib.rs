//! A Sunrise SDK release as the launcher reads it: the signed `sdk.json` and its verified slices.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    io::Read,
    path::{Path, PathBuf},
};

/// The index's file name, in the release and in an unpacked SDK folder.
pub const INDEX: &str = "sdk.json";
/// The index schema this reader knows.
pub const SCHEMA: u32 = 1;
/// The prebuilt package's layout number, guarded against the game's `sdk/package-format`.
pub const PACKAGE_FORMAT: u32 = 6;

/// `sdk.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Index {
    pub schema: u32,
    pub build: Build,
    pub package_format: u64,
    pub toolchain: Toolchain,
    /// The content manifest's version.
    pub content_api: String,
    pub surface: Surface,
    pub mixins: Mixins,
    /// Every asset of the release but the index itself, by file name.
    pub assets: BTreeMap<String, Asset>,
    /// The files each route needs, named before any work starts.
    pub inputs: Inputs,
}

/// Which game build an index describes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    /// The game's full commit sha: the build id.
    pub commit: String,
    /// The vanilla version.
    pub game: String,
    /// The commit's date, `YYYY-MM-DD` (UTC).
    pub date: String,
    /// The Nightly name that ships this build, when one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nightly: Option<String>,
}

/// The Rust release everything in the SDK was compiled with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toolchain {
    pub rust: String,
}

/// The stable surface (`surface.json`) this build offers, and how it differs from the last SDK.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surface {
    /// The surface document's own `hash`: equal hashes, equal surface.
    pub hash: String,
    /// The build id of the SDK this one is compared with: the newest published before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// The comparison in one word: its worst change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Verdict>,
    /// The ids of the records that changed, in the diff's order (breaking first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    /// The change notes attached to them, once each, in the notes files' own shape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ChangeNote>,
}

/// One change note: the ids it explains, why they changed, and how a mod moves on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeNote {
    /// The changed records it names (those of them this comparison found changed).
    pub ids: Vec<String>,
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrate: Option<String>,
}

/// A surface comparison's verdict (`sunrise-stage surface-diff`'s `verdict`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Identical,
    Additive,
    Conditional,
    Breaking,
}

/// The pinned horizon-mixins tool, which keeps its own release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mixins {
    pub rev: String,
    /// The SHA-256 of the carried patch.
    pub patch: String,
}

/// One release asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Asset {
    pub sha256: String,
    pub size: u64,
    pub kind: Kind,
    pub codec: Codec,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
}

/// What an asset holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// `surface.json`: what an API-only mod can name.
    Surface,
    /// `build-data.tar.xz`: `internals.json`, `loops.json`, `functions.json`.
    BuildData,
    /// The API crates with their generated code written out.
    ApiSource,
    /// The game's libraries, the API route's executable and its stub mods library, its identity.
    Runtime,
    /// What an API-only mod builds against: API metadata, point data, the mods library's template.
    Api,
    /// Every other file of the prebuilt game, for the engine route.
    Engine,
    /// `cargo-sunrise-mod` for one computer: its `native-build` compiles native mods as the launcher does.
    Tool,
    /// What the player folder holds besides the game program (`xtask package`'s companion
    /// programs, exporters, prepare sources and licences), so the `runtime` slice's game runs
    /// installed from the SDK alone.
    Programs,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Surface,
        Kind::BuildData,
        Kind::ApiSource,
        Kind::Runtime,
        Kind::Api,
        Kind::Engine,
        Kind::Tool,
        Kind::Programs,
    ];

    /// The kind `sdk.json` writes as `name`, if this reader knows it.
    fn named(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The name `sdk.json` writes.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Surface => "surface",
            Kind::BuildData => "build-data",
            Kind::ApiSource => "api-source",
            Kind::Runtime => "runtime",
            Kind::Api => "api",
            Kind::Engine => "engine",
            Kind::Tool => "tool",
            Kind::Programs => "programs",
        }
    }

    /// Whether its assets exist once per target.
    pub fn per_target(self) -> bool {
        matches!(
            self,
            Kind::Runtime | Kind::Api | Kind::Engine | Kind::Tool | Kind::Programs
        )
    }

    /// Whether its assets also exist once per side: the tool serves both.
    pub fn per_side(self) -> bool {
        matches!(
            self,
            Kind::Runtime | Kind::Api | Kind::Engine | Kind::Programs
        )
    }
}

/// How an asset's bytes are packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    /// The file as it is.
    None,
    /// A tar archive, xz-compressed.
    Xz,
}

/// Which game a per-target asset is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Client,
    Server,
}

impl Asset {
    /// A runtime host name, also used by the native release archives.
    pub fn host_name(target: &str, side: Side) -> String {
        match side {
            Side::Client => target.to_owned(),
            Side::Server => format!("{target}-server"),
        }
    }

    /// The kind, codec, target and side an asset's name states; `None` unless it is a plain name.
    pub fn parts_of(name: &str) -> Option<(Kind, Codec, Option<String>, Option<Side>)> {
        if name == "surface.json" {
            return Some((Kind::Surface, Codec::None, None, None));
        }
        let stem = name.strip_suffix(".tar.xz")?;
        let kind = Kind::ALL.into_iter().find(|kind| {
            if kind.per_target() {
                stem.starts_with(&format!("{}-", kind.name()))
            } else {
                stem == kind.name()
            }
        })?;
        if !kind.per_target() {
            return Some((kind, Codec::Xz, None, None));
        }
        let rest = &stem[kind.name().len() + 1..];
        let (target, side) = match (kind.per_side(), rest.strip_suffix("-server")) {
            (false, _) => (rest, None),
            (true, Some(target)) => (target, Some(Side::Server)),
            (true, None) => (rest, Some(Side::Client)),
        };
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
        (!target.is_empty() && target.chars().all(plain))
            .then(|| (kind, Codec::Xz, Some(target.to_owned()), side))
    }

    /// A per-target asset's file name, as [`Asset::parts_of`] reads it; `side` names only a per-side kind's.
    pub fn name(kind: Kind, target: &str, side: Side) -> String {
        let host = Self::host_name(target, if kind.per_side() { side } else { Side::Client });
        format!("{}-{host}.tar.xz", kind.name())
    }
}

/// The files each route needs (the game's `sdk/inputs.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WrittenInputs")]
pub struct Inputs {
    pub routes: BTreeMap<String, Route>,
    /// How to make each listed file, by its name.
    pub how: BTreeMap<String, String>,
    /// The files each compiled slice must hold, by its kind's name, as paths in the slice.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<String, Vec<String>>,
    /// Routes left out because they need an asset kind this reader does not know, with that kind:
    /// a newer SDK's route, refused only when it is asked for.
    #[serde(skip)]
    pub unknown: BTreeMap<String, String>,
}

/// The input list as written, before each route's kinds are checked.
#[derive(Deserialize)]
struct WrittenInputs {
    routes: BTreeMap<String, WrittenRoute>,
    how: BTreeMap<String, String>,
    #[serde(default)]
    members: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct WrittenRoute {
    #[serde(default)]
    program: Vec<String>,
    #[serde(default)]
    checkout: Vec<String>,
    #[serde(default)]
    sdk: Vec<String>,
}

impl From<WrittenInputs> for Inputs {
    fn from(written: WrittenInputs) -> Self {
        let mut routes = BTreeMap::new();
        let mut unknown = BTreeMap::new();
        for (name, route) in written.routes {
            let sdk: Result<Vec<Kind>, String> = route
                .sdk
                .into_iter()
                .map(|kind| Kind::named(&kind).ok_or(kind))
                .collect();
            match sdk {
                Ok(sdk) => {
                    routes.insert(
                        name,
                        Route {
                            program: route.program,
                            checkout: route.checkout,
                            sdk,
                        },
                    );
                }
                Err(kind) => {
                    unknown.insert(name, kind);
                }
            }
        }
        Inputs {
            routes,
            how: written.how,
            members: written.members,
            unknown,
        }
    }
}

/// What one route needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    /// Files beside the game program the route starts from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub program: Vec<String>,
    /// Files in the game checkout, relative to its root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkout: Vec<String>,
    /// SDK asset kinds, one asset each for the host's target and side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sdk: Vec<Kind>,
}

impl Inputs {
    /// The route named `name`; the list may be downloaded, so an unknown name is a refusal.
    pub fn route(&self, name: &str) -> Result<&Route, Refusal> {
        if let Some(kind) = self.unknown.get(name) {
            return Err(Refusal::Kind {
                route: name.to_owned(),
                kind: kind.clone(),
            });
        }
        self.routes
            .get(name)
            .ok_or_else(|| Refusal::Route(name.to_owned()))
    }
}

/// Why an SDK index, asset or input set was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// The index is not JSON of the expected form.
    Malformed(String),
    /// The index's schema is one this reader does not know.
    Schema(u64),
    /// The index describes another build than the one asked for.
    Build { expected: String, found: String },
    /// The package layout is one this reader does not know.
    PackageFormat(u64),
    /// The pinned horizon-mixins revision is not a full commit sha.
    MixinsRev(String),
    /// A route asks for an asset kind this reader does not know.
    Kind { route: String, kind: String },
    /// An asset names a codec this reader does not know.
    Codec { asset: String, codec: String },
    /// An asset's name is not a plain file name, or does not say what the entry claims.
    AssetName(String),
    /// Listed assets that are not there.
    Missing(Vec<String>),
    /// A file that the index does not list.
    Unlisted(String),
    /// An asset's size differs from the index's.
    Size {
        asset: String,
        expected: u64,
        found: u64,
    },
    /// An asset's SHA-256 differs from the index's.
    Checksum { asset: String },
    /// An asset unpacks to more than its limit.
    TooLarge { asset: String, limit: u64 },
    /// An asset's archive is damaged or holds something other than files and folders.
    Archive { asset: String, why: String },
    /// Reading or writing failed.
    Io(String),
    /// The input list has no such route.
    Route(String),
    /// Another unpack to the same folder holds its lock.
    Busy(String),
    /// The file system holding this folder does not support file locks (some network shares).
    NoLocks(String),
    /// The folder an asset would unpack into already exists.
    Exists(String),
    /// The unpacked folder could not be moved into place.
    Rename { to: String, why: String },
    /// Files a route needs are not there; how to make each.
    MissingInputs {
        missing: Vec<String>,
        how: Vec<String>,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(why) => write!(f, "{INDEX} is not a valid SDK index: {why}"),
            Self::Schema(schema) if *schema > u64::from(SCHEMA) => write!(
                f,
                "{INDEX} has schema {schema}; this program reads schema {SCHEMA}, so this program is older than this SDK. Update it (`cargo sunrise-mod`: run the install block of the book's \"Install the mod tool\" page), or use the tool in this SDK's own release"
            ),
            Self::Schema(schema) => write!(
                f,
                "{INDEX} has schema {schema}; this program reads schema {SCHEMA}, so this SDK is older than this program. Use the tool in that SDK's own release, or pin a newer SDK (`cargo sunrise-mod pin`)"
            ),
            Self::Build { expected, found } => {
                write!(f, "{INDEX} is for build {found}, not {expected}")
            }
            Self::PackageFormat(format) if *format > u64::from(PACKAGE_FORMAT) => write!(
                f,
                "{INDEX} has package format {format}; this program reads format {PACKAGE_FORMAT}, so this program is older than this SDK. Update it (`cargo sunrise-mod`: run the install block of the book's \"Install the mod tool\" page), or use the tool in this SDK's own release"
            ),
            Self::PackageFormat(format) => write!(
                f,
                "{INDEX} has package format {format}; this program reads format {PACKAGE_FORMAT}, so this SDK is older than this program. Use the tool in that SDK's own release, or pin a newer SDK (`cargo sunrise-mod pin`)"
            ),
            Self::MixinsRev(rev) => write!(
                f,
                "{INDEX}'s mixins revision {rev:?} is not a full commit sha (40 lowercase hex digits)"
            ),
            Self::Kind { route, kind } => write!(
                f,
                "the SDK's {route} route needs asset kind {kind:?}, which this program doesn't know. Update it to use this SDK"
            ),
            Self::Codec { asset, codec } => write!(f, "{asset}: unknown codec {codec:?}"),
            Self::AssetName(asset) => write!(f, "{asset:?} is not a valid SDK asset name"),
            Self::Missing(assets) => write!(f, "missing SDK assets: {}", assets.join(", ")),
            Self::Unlisted(asset) => write!(f, "{asset} is not listed in {INDEX}"),
            Self::Size {
                asset,
                expected,
                found,
            } => write!(
                f,
                "{asset} is {found} bytes; {INDEX} lists {expected}. Download it again"
            ),
            Self::Checksum { asset } => write!(
                f,
                "{asset} does not match its checksum in {INDEX}. Download it again"
            ),
            Self::TooLarge { asset, limit } => {
                write!(f, "{asset} unpacks to more than {limit} bytes")
            }
            Self::Archive { asset, why } => write!(f, "{asset}: damaged archive: {why}"),
            Self::Io(why) => f.write_str(why),
            Self::Route(route) => write!(f, "the SDK's input list has no route {route}"),
            Self::Exists(path) => write!(f, "{path} already exists"),
            Self::Busy(path) => write!(f, "another program is unpacking into {path}; try again"),
            Self::NoLocks(path) => write!(
                f,
                "{path}: this folder's file system does not support file locks: move the \
                 launcher's cache to a local disk"
            ),
            Self::Rename { to, why } => write!(f, "could not move the unpacked SDK to {to}: {why}"),
            Self::MissingInputs { missing, how } => {
                write!(f, "missing required inputs: {}", missing.join(", "))?;
                for line in how {
                    write!(f, "\n  {line}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// The index as written, before its kinds and codecs are checked.
#[derive(Deserialize)]
struct Written {
    build: Build,
    package_format: u64,
    toolchain: Toolchain,
    content_api: String,
    surface: Surface,
    mixins: Mixins,
    /// Kept as written until each entry's kind is known ([`Index::read`]): a newer SDK's entry
    /// may carry fields this reader cannot decode, and a known one is decoded from its own text.
    assets: BTreeMap<String, Box<serde_json::value::RawValue>>,
    inputs: Inputs,
}

#[derive(Deserialize)]
struct WrittenAsset {
    sha256: String,
    size: u64,
    codec: String,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    side: Option<Side>,
}

// The game's source-pin form (`sunrise-mod-package::manifest::revision`).
fn revision(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Index {
    /// `sdk.json`'s text: pretty, sorted, ending in a newline.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("an index serializes") + "\n"
    }

    /// The build an index names, only its schema checked: a game release's copy names its build.
    pub fn build_of(bytes: &[u8]) -> Result<Build, Refusal> {
        #[derive(Deserialize)]
        struct Named {
            build: Build,
        }
        Self::schema(bytes)?;
        serde_json::from_slice::<Named>(bytes)
            .map(|named| named.build)
            .map_err(|error| Refusal::Malformed(error.to_string()))
    }

    /// Refuses a document that is not JSON with a `schema`, or whose schema is not [`SCHEMA`].
    fn schema(bytes: &[u8]) -> Result<(), Refusal> {
        #[derive(Deserialize)]
        struct Schema {
            schema: u64,
        }
        let Schema { schema } =
            serde_json::from_slice(bytes).map_err(|error| Refusal::Malformed(error.to_string()))?;
        if schema != u64::from(SCHEMA) {
            return Err(Refusal::Schema(schema));
        }
        Ok(())
    }

    /// Read `sdk.json` for build `commit`: its schema, build, package format and every asset's
    /// codec and name, and the mixins revision, are checked here, once. An asset of a kind this
    /// reader does not know is left out.
    pub fn read(bytes: &[u8], commit: &str) -> Result<Index, Refusal> {
        Self::read_with_format(bytes, commit, Some(u64::from(PACKAGE_FORMAT)))
    }

    /// Read the index for a fit comparison, which never opens compiled packages.
    /// All index checks except compiled package format compatibility still apply.
    pub fn read_for_fit(bytes: &[u8], commit: &str) -> Result<Index, Refusal> {
        Self::read_with_format(bytes, commit, None)
    }

    fn read_with_format(
        bytes: &[u8],
        commit: &str,
        expected_format: Option<u64>,
    ) -> Result<Index, Refusal> {
        Self::schema(bytes)?;
        let written: Written =
            serde_json::from_slice(bytes).map_err(|error| Refusal::Malformed(error.to_string()))?;
        if written.build.commit != commit {
            return Err(Refusal::Build {
                expected: commit.to_owned(),
                found: written.build.commit,
            });
        }
        if expected_format.is_some_and(|expected| expected != written.package_format) {
            return Err(Refusal::PackageFormat(written.package_format));
        }
        if !revision(&written.mixins.rev) {
            return Err(Refusal::MixinsRev(written.mixins.rev));
        }
        #[derive(Deserialize)]
        struct Named {
            kind: String,
        }
        let mut assets = BTreeMap::new();
        for (name, asset) in written.assets {
            let entry_error =
                |error: serde_json::Error| Refusal::Malformed(format!("{name}: {error}"));
            // A struct also decodes from a JSON array, which no entry is.
            if !asset.get().starts_with('{') {
                return Err(Refusal::Malformed(format!("{name} is not an object")));
            }
            // A kind added after this reader is a newer SDK's: left out before the rest of its
            // entry is decoded (its fields may be new too), and refused only by a route that asks
            // for it ([`Inputs::route`]), so older launchers keep reading the rest. Its other
            // fields are skipped unread; a missing, repeated or non-string `kind` is refused.
            let Named { kind } = serde_json::from_str(asset.get()).map_err(entry_error)?;
            let Some(kind) = Kind::named(&kind) else {
                continue;
            };
            // Decoded from the entry's own text, so a repeated field is refused here too.
            let asset: WrittenAsset = serde_json::from_str(asset.get()).map_err(entry_error)?;
            let codec = match asset.codec.as_str() {
                "none" => Codec::None,
                "xz" => Codec::Xz,
                _ => {
                    return Err(Refusal::Codec {
                        asset: name,
                        codec: asset.codec,
                    });
                }
            };
            let entry = Asset {
                sha256: asset.sha256,
                size: asset.size,
                kind,
                codec,
                target: asset.target,
                side: asset.side,
            };
            // A plain file name that says what the entry claims is safe to join to a folder.
            if Asset::parts_of(&name) != Some((kind, codec, entry.target.clone(), entry.side)) {
                return Err(Refusal::AssetName(name));
            }
            assets.insert(name, entry);
        }
        Ok(Index {
            schema: SCHEMA,
            build: written.build,
            package_format: written.package_format,
            toolchain: written.toolchain,
            content_api: written.content_api,
            surface: written.surface,
            mixins: written.mixins,
            assets,
            inputs: written.inputs,
        })
    }

    /// The listed asset `name`, or why there is none.
    pub fn asset(&self, name: &str) -> Result<&Asset, Refusal> {
        self.assets
            .get(name)
            .ok_or_else(|| Refusal::Unlisted(name.to_owned()))
    }

    /// The asset names `route` needs on `target` and `side`, refusing with every missing one.
    pub fn route_assets(
        &self,
        route: &str,
        target: &str,
        side: Side,
    ) -> Result<Vec<String>, Refusal> {
        let route = self.inputs.route(route)?;
        let names: Vec<String> = route
            .sdk
            .iter()
            .map(|&kind| Asset::name(kind, target, side))
            .collect();
        let missing: Vec<String> = names
            .iter()
            .filter(|name| !self.assets.contains_key(*name))
            .cloned()
            .collect();
        if missing.is_empty() {
            Ok(names)
        } else {
            Err(Refusal::Missing(missing))
        }
    }

    /// Check `body` against the listed asset `name`: its size, then its SHA-256.
    pub fn verify(&self, name: &str, body: impl Read) -> Result<(), Refusal> {
        let asset = self.asset(name)?;
        let mut body = body.take(asset.size.saturating_add(1));
        let mut hash = Sha256::new();
        let mut size = 0u64;
        let mut buffer = [0u8; 1 << 16];
        loop {
            let read = body
                .read(&mut buffer)
                .map_err(|error| Refusal::Io(format!("{name}: {error}")))?;
            if read == 0 {
                break;
            }
            size += read as u64;
            hash.update(&buffer[..read]);
        }
        if size != asset.size {
            return Err(Refusal::Size {
                asset: name.to_owned(),
                expected: asset.size,
                found: size,
            });
        }
        if format!("{:x}", hash.finalize()) != asset.sha256 {
            return Err(Refusal::Checksum {
                asset: name.to_owned(),
            });
        }
        Ok(())
    }
}

/// The largest xz dictionary [`unpack`] decodes with (`xz -9`'s); asking for more is damage.
pub const DICTIONARY_LIMIT: usize = 64 << 20;

/// The largest tar extension entry (a GNU long name or link, a PAX header) [`unpack`] reads.
pub const EXTENSION_LIMIT: u64 = 64 << 10;

/// Beside the destination: the file [`unpack`] holds an exclusive lock on while it unpacks.
pub const LOCK_SUFFIX: &str = ".lock";

/// Beside the destination: the folder [`unpack`] writes first; a leftover one is a crash's.
pub const PARTIAL_SUFFIX: &str = ".partial";

/// Verify the listed archive `name` at `file`, then unpack it all or nothing into a new `into`.
pub fn unpack(
    index: &Index,
    name: &str,
    file: &Path,
    into: &Path,
    limit: u64,
) -> Result<(), Refusal> {
    use std::io::{Seek, SeekFrom};
    let io = |path: &Path| {
        let path = path.display().to_string();
        move |error: std::io::Error| Refusal::Io(format!("{path}: {error}"))
    };
    let _lock = lock(into, std::fs::File::try_lock)?;
    if into.symlink_metadata().is_ok() {
        return Err(Refusal::Exists(into.display().to_string()));
    }
    let mut body = std::fs::File::open(file).map_err(io(file))?;
    index.verify(name, &mut body)?;
    if index.asset(name)?.codec != Codec::Xz {
        return Err(Refusal::Archive {
            asset: name.to_owned(),
            why: "not an archive".into(),
        });
    }
    body.seek(SeekFrom::Start(0)).map_err(io(file))?;
    let mut partial = into.as_os_str().to_owned();
    partial.push(PARTIAL_SUFFIX);
    let partial = Partial(PathBuf::from(partial));
    partial.clear().map_err(io(&partial.0))?;
    std::fs::create_dir(&partial.0).map_err(io(&partial.0))?;
    extract(name, body, &partial.0, limit)?;
    rename_retrying(
        &partial.0,
        into,
        std::time::Duration::from_millis(100),
        busy,
        |from, to| std::fs::rename(from, to),
    )
}

/// The OS lock on `<into>.lock`, held until the file drops; busy for a second is [`Refusal::Busy`].
fn lock(
    into: &Path,
    try_lock: impl Fn(&std::fs::File) -> Result<(), std::fs::TryLockError>,
) -> Result<std::fs::File, Refusal> {
    let mut path = into.as_os_str().to_owned();
    path.push(LOCK_SUFFIX);
    let path = PathBuf::from(path);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| Refusal::Io(format!("{}: {error}", path.display())))?;
    for _ in 0..20 {
        match try_lock(&file) {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            Err(std::fs::TryLockError::Error(error)) if no_locks(&error) => {
                return Err(Refusal::NoLocks(into.display().to_string()));
            }
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(Refusal::Io(format!("{}: {error}", path.display())));
            }
        }
    }
    Err(Refusal::Busy(into.display().to_string()))
}

/// Whether a failed lock means the file system has no file locks.
fn no_locks(error: &std::io::Error) -> bool {
    let codes: &[i32] = if cfg!(windows) {
        &[1, 50]
    } else if cfg!(target_vendor = "apple") {
        &[45, 102, 77]
    } else {
        &[95, 37]
    };
    error.kind() == std::io::ErrorKind::Unsupported
        || error
            .raw_os_error()
            .is_some_and(|code| codes.contains(&code))
}

/// Rename `from` to `to`, retrying with doubling waits five times while [`busy`].
fn rename_retrying(
    from: &Path,
    to: &Path,
    mut delay: std::time::Duration,
    busy: impl Fn(&std::io::Error) -> bool,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), Refusal> {
    let mut tries = 0;
    loop {
        match rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if busy(&error) && tries < 5 => {
                tries += 1;
                std::thread::sleep(delay);
                delay *= 2;
            }
            Err(error) => {
                return Err(Refusal::Rename {
                    to: to.display().to_string(),
                    why: error.to_string(),
                });
            }
        }
    }
}

/// Whether a failed rename is another process briefly holding a file (Windows only).
fn busy(error: &std::io::Error) -> bool {
    cfg!(windows)
        && (error.kind() == std::io::ErrorKind::PermissionDenied
            || error.raw_os_error() == Some(32))
}

/// Decode the xz tar `body` into the existing folder `into`, counting decoded bytes as they come.
fn extract(name: &str, body: impl Read + 'static, into: &Path, limit: u64) -> Result<(), Refusal> {
    use std::{cell::Cell, rc::Rc};
    /// A reader that fails once more than `limit` bytes came through it.
    struct Capped<R> {
        inner: R,
        read: Rc<Cell<u64>>,
        limit: u64,
    }
    impl<R: Read> Read for Capped<R> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read = self.inner.read(buffer)?;
            self.read.set(self.read.get() + read as u64);
            if self.read.get() > self.limit {
                return Err(std::io::Error::other("over the limit"));
            }
            Ok(read)
        }
    }
    let decoder = xz4rust::XzDecoder::in_heap_with_alloc_dict_size(1 << 20, DICTIONARY_LIMIT);
    let buffer = std::num::NonZeroUsize::new(1 << 16).expect("non-zero");
    let read = Rc::new(Cell::new(0));
    let capped = Capped {
        inner: xz4rust::XzReader::new_with_buffer_size_and_decoder(body, buffer, decoder),
        read: read.clone(),
        limit,
    };
    untar(name, capped, into).map_err(|refusal| match refusal {
        Refusal::Archive { .. } if read.get() > limit => Refusal::TooLarge {
            asset: name.to_owned(),
            limit,
        },
        other => other,
    })
}

/// The PAX records [`untar`] accepts: `path`, and metadata it does not use.
const PAX_KEYS: [&str; 10] = [
    "path", "linkpath", "mtime", "atime", "ctime", "uid", "gid", "uname", "gname", "comment",
];

/// Unpack the tar stream `body` into `into`: only files and folders, at plain paths.
fn untar(name: &str, body: impl Read, into: &Path) -> Result<(), Refusal> {
    let damaged = |why: String| Refusal::Archive {
        asset: name.to_owned(),
        why,
    };
    let error = |error: std::io::Error| damaged(error.to_string());
    let mut archive = tar::Archive::new(body);
    let mut long_name: Option<Vec<u8>> = None;
    for entry in archive.entries().map_err(error)?.raw(true) {
        let mut entry = entry.map_err(error)?;
        let kind = entry.header().entry_type();
        let size = entry.header().entry_size().map_err(error)?;
        if kind.is_gnu_longname()
            || kind.is_gnu_longlink()
            || kind.is_pax_local_extensions()
            || kind.is_pax_global_extensions()
        {
            if size > EXTENSION_LIMIT {
                return Err(damaged(format!(
                    "a tar extension entry of {size} bytes, over {EXTENSION_LIMIT}"
                )));
            }
            let mut data = Vec::with_capacity(size as usize);
            entry.read_to_end(&mut data).map_err(error)?;
            if kind.is_gnu_longname() {
                long_name = Some(data.split(|b| *b == 0).next().unwrap_or_default().to_vec());
            } else if kind.is_pax_local_extensions() || kind.is_pax_global_extensions() {
                for extension in tar::PaxExtensions::new(&data) {
                    let extension = extension.map_err(error)?;
                    let key = extension.key().unwrap_or("");
                    if !PAX_KEYS.contains(&key) {
                        return Err(damaged(format!("a tar PAX record {key:?}")));
                    }
                    if key == "path" {
                        if kind.is_pax_global_extensions() {
                            return Err(damaged("a global tar PAX path".into()));
                        }
                        long_name = Some(extension.value_bytes().to_vec());
                    }
                }
            }
            continue;
        }
        let path = match long_name.take() {
            Some(bytes) => bytes,
            None => entry.path_bytes().into_owned(),
        };
        let shown = String::from_utf8_lossy(&path).into_owned();
        if !kind.is_file() && !kind.is_dir() {
            return Err(damaged(format!("{shown} is not a file or folder")));
        }
        let target = entry_target(into, &path)
            .ok_or_else(|| damaged(format!("{shown} is not a plain path inside the folder")))?;
        if kind.is_dir() {
            std::fs::create_dir_all(&target).map_err(error)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(error)?;
        }
        let mut file = std::fs::File::create(&target).map_err(error)?;
        std::io::copy(&mut entry, &mut file).map_err(error)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = entry.header().mode().map_err(error)? & 0o755;
            file.set_permissions(std::fs::Permissions::from_mode(mode | 0o600))
                .map_err(error)?;
        }
    }
    if long_name.is_some() {
        return Err(damaged("a long name with no entry after it".into()));
    }
    Ok(())
}

/// Where the archive path `path` goes under `into`, or `None` unless it is plain on every OS.
fn entry_target(into: &Path, path: &[u8]) -> Option<PathBuf> {
    let path = std::str::from_utf8(path).ok()?;
    if path.starts_with('/') {
        return None;
    }
    let mut target = into.to_path_buf();
    for part in path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem.split_at_checked(3).is_some_and(|(port, number)| {
            matches!(port, "COM" | "LPT")
                && matches!(
                    number,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
        });
        if part == ".." || part.contains([':', '\\', '\0']) || device || part.ends_with(['.', ' '])
        {
            return None;
        }
        target.push(part);
    }
    // The backstop: whatever the component rules miss, nothing is written outside `into`.
    let inside = target.strip_prefix(into).ok()?;
    inside
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
        .then_some(target)
}

/// The folder an unpack writes before its rename, removed when dropped.
struct Partial(PathBuf);

impl Partial {
    /// Remove what a crashed unpack left here.
    fn clear(&self) -> std::io::Result<()> {
        match std::fs::symlink_metadata(&self.0) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&self.0),
            Ok(_) => std::fs::remove_file(&self.0),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        // After the rename there is nothing here to remove.
        let _ = self.clear();
    }
}

#[cfg(test)]
#[path = "sdk/tests.rs"]
mod tests;
