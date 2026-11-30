//! The game's default skins (Steve, Alex and the rest), read from the Minecraft client jar the
//! launcher has downloaded: nothing of Mojang's is part of the launcher. The jar is read once,
//! off the UI thread, and its skins kept for every page; one is chosen and saved like any other
//! skin (its picture uploaded with its arms), and never added to the saved skins by choosing it.
use super::*;
use std::io::{Read, Seek};

/// Where a client jar keeps the default skins since 1.19.3: each in both arms.
const PLAYER_TEXTURES: &str = "assets/minecraft/textures/entity/player";
/// Where older versions keep their two: Steve with wide arms, Alex with slim ones.
const OLD_TEXTURES: &str = "assets/minecraft/textures/entity";

/// A default skin as a client jar has it: its name, its arms (slim or not) and its picture.
pub(super) type JarSkin = (String, bool, Vec<u8>);

/// The default skins in the client jar `jar`: [`DEFAULT_SKINS`] in both arms in the current
/// layout, else Steve (wide) and Alex (slim) in the old one. A picture bigger than a skin is
/// left out; a jar with none has none.
pub(super) fn read_default_skins(jar: impl Read + Seek) -> Result<Vec<JarSkin>, String> {
    let mut zip = zip::ZipArchive::new(jar).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for name in DEFAULT_SKINS {
        for slim in [false, true] {
            let arms = if slim { "slim" } else { "wide" };
            let entry = format!("{PLAYER_TEXTURES}/{arms}/{name}.png");
            if let Some(png) = read_entry(&mut zip, &entry) {
                found.push((name.to_owned(), slim, png));
            }
        }
    }
    if found.is_empty() {
        for (name, slim) in [("steve", false), ("alex", true)] {
            if let Some(png) = read_entry(&mut zip, &format!("{OLD_TEXTURES}/{name}.png")) {
                found.push((name.to_owned(), slim, png));
            }
        }
    }
    Ok(found)
}

/// The entry `name` of `zip`, when it is there and no bigger than a skin may be.
fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let max = sunrise_launcher::account::skins::MAX_SKIN as u64;
    let file = zip.by_name(name).ok()?;
    if file.size() > max {
        return None;
    }
    let mut png = Vec::new();
    file.take(max + 1).read_to_end(&mut png).ok()?;
    (png.len() as u64 <= max).then_some(png)
}

/// Where Sunrise's own Minecraft store (`data/minecraft`) keeps version `version`'s client jar.
/// None for a version that can't name a folder.
pub(super) fn client_jar(data: &Path, version: &str) -> Option<PathBuf> {
    let plain = !version.is_empty()
        && version != "."
        && version != ".."
        && !version.contains(['/', '\\', ':']);
    plain.then(|| {
        data.join("minecraft")
            .join("versions")
            .join(version)
            .join(format!("{version}.jar"))
    })
}

/// One default skin, with the pictures the jar has for it.
#[derive(Clone)]
pub(super) struct DefaultSkin {
    pub(super) name: &'static str,
    wide: Option<Rc<Vec<u8>>>,
    slim: Option<Rc<Vec<u8>>>,
}

impl DefaultSkin {
    /// Its picture for arms `slim`: the one drawn for them, else the only one there is.
    pub(super) fn png(&self, slim: bool) -> Option<Rc<Vec<u8>>> {
        let (own, other) = if slim {
            (&self.slim, &self.wide)
        } else {
            (&self.wide, &self.slim)
        };
        own.clone().or_else(|| other.clone())
    }

    /// The arms it comes with when it comes with one pair only (an older version's two).
    pub(super) fn only_arms(&self) -> Option<bool> {
        match (&self.wide, &self.slim) {
            (Some(_), None) => Some(false),
            (None, Some(_)) => Some(true),
            _ => None,
        }
    }

    /// The jar's pictures, one skin each, in [`DEFAULT_SKINS`]' order.
    pub(super) fn gather(read: Vec<JarSkin>) -> Vec<DefaultSkin> {
        let mut skins: Vec<DefaultSkin> = Vec::new();
        for (name, slim, png) in read {
            let Some(name) = DEFAULT_SKINS.into_iter().find(|known| *known == name) else {
                continue;
            };
            let at = match skins.iter().position(|s| s.name == name) {
                Some(at) => at,
                None => {
                    skins.push(DefaultSkin {
                        name,
                        wide: None,
                        slim: None,
                    });
                    skins.len() - 1
                }
            };
            let png = Some(Rc::new(png));
            if slim {
                skins[at].slim = png;
            } else {
                skins[at].wide = png;
            }
        }
        skins.sort_by_key(|s| DEFAULT_SKINS.iter().position(|known| *known == s.name));
        skins
    }
}

/// What the page knows of the default skins now.
pub(super) enum Defaults {
    /// No client jar has been downloaded yet.
    None,
    /// The jar is being read.
    Reading,
    /// The jar read, and the skins it has.
    Read(PathBuf, Rc<[DefaultSkin]>),
}

/// The default skins for every page: the jar they are looked for in, and what it had.
#[derive(Default)]
pub(crate) struct DefaultSkins {
    /// The build played and the builds installed the jar was looked for with, and the jar.
    looked: Option<(Option<String>, Vec<String>, Option<PathBuf>)>,
    /// The jar read last or being read, and its skins once read.
    read: Option<(PathBuf, Option<Rc<[DefaultSkin]>>)>,
    /// A jar to read, asked for while the page was drawn.
    wanted: Option<PathBuf>,
}

impl Launcher {
    /// The client jar the default skins come from: that of the version the selected profile
    /// plays when it is downloaded, else of the first installed version whose is. Looked for
    /// again only when the build played or the builds installed change.
    fn default_skins_jar(&self) -> Option<PathBuf> {
        let selected = self.selected().cloned();
        if let Some((played, installed, jar)) = &self.skins.defaults.borrow().looked {
            if *played == selected && *installed == self.installed {
                return jar.clone();
            }
        }
        let data = backend::data_dir();
        let jar = selected
            .iter()
            .chain(self.installed.iter())
            .filter_map(|tag| {
                let version = backend::game_version(&backend::resources_owner(tag));
                client_jar(&data, &version)
            })
            .find(|jar| jar.is_file());
        self.skins.defaults.borrow_mut().looked =
            Some((selected, self.installed.clone(), jar.clone()));
        jar
    }

    /// The default skins, once read: a jar not read yet is asked for, and read once the page
    /// has been drawn ([`Launcher::skins_read_defaults`]).
    pub(super) fn default_skins(&self) -> Defaults {
        let Some(jar) = self.default_skins_jar() else {
            return Defaults::None;
        };
        let mut defaults = self.skins.defaults.borrow_mut();
        let known = match &defaults.read {
            Some((read, skins)) if *read == jar => Some(skins.clone()),
            _ => None,
        };
        match known {
            Some(Some(skins)) => Defaults::Read(jar, skins),
            Some(None) => Defaults::Reading,
            None => {
                defaults.read = Some((jar.clone(), None));
                defaults.wanted = Some(jar);
                Defaults::Reading
            }
        }
    }

    /// Reads the jar asked for while the page was drawn, on the reads queue. Refused now, it is
    /// asked for again at the next drawing.
    pub(super) fn skins_read_defaults(&mut self) {
        let Some(jar) = self.skins.defaults.get_mut().wanted.take() else {
            return;
        };
        let (tx, path) = (self.tx.clone(), jar.clone());
        let job = Box::new(move || {
            answer(
                &tx,
                || {
                    let read = std::fs::File::open(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|file| read_default_skins(std::io::BufReader::new(file)));
                    if let Err(why) = &read {
                        eprintln!("{}: default skins not read: {why}", path.display());
                    }
                    Msg::DefaultSkins(path.clone(), read.unwrap_or_default())
                },
                || Msg::DefaultSkins(path.clone(), Vec::new()),
            )
        });
        match self.skins.reads.push("skins-files", job) {
            Ok(()) => {}
            Err(Refused::Full) => self.skins.defaults.get_mut().read = None,
            Err(Refused::NoThread) => {
                self.skins.defaults.get_mut().read = Some((jar, Some(Rc::from(Vec::new()))));
            }
        }
    }

    /// The default skins of client jar `jar` were read (`Msg::DefaultSkins`).
    pub(crate) fn skins_defaults_read(&mut self, jar: PathBuf, read: Vec<JarSkin>) {
        let defaults = self.skins.defaults.get_mut();
        if matches!(&defaults.read, Some((asked, None)) if *asked == jar) {
            defaults.read = Some((jar, Some(DefaultSkin::gather(read).into())));
        }
    }

    /// The Default skins group under the saved skins: a tile each, or, before the game is
    /// downloaded, why there are none yet. Nothing while the jar is read, or if it has none.
    pub(super) fn default_skins_group(
        &self,
        uuid: &str,
        chosen: &SkinPick,
        chosen_slim: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let title = crate::i18n::tr_key("Default skins");
        let group = div().flex().flex_col().gap(px(12.));
        match self.default_skins() {
            Defaults::None => Some(group.child(Self::section(
                title,
                crate::i18n::tr_key("Default skins appear once the game is downloaded."),
            ))),
            Defaults::Read(_, skins) if !skins.is_empty() => Some(
                group
                    .child(Self::section(title, ""))
                    .child(self.default_tiles(uuid, &skins, chosen, chosen_slim, cx)),
            ),
            _ => None,
        }
    }

    /// The game's default skins, each a tile. One with both arms is drawn with the arms chosen
    /// and keeps them; one with a single pair is drawn with it, and choosing it takes them.
    fn default_tiles(
        &self,
        uuid: &str,
        skins: &[DefaultSkin],
        chosen: &SkinPick,
        chosen_slim: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut grid = div().flex().flex_wrap().gap(px(8.));
        for default in skins {
            let name = default.name;
            let skin = SkinPick::Default(name);
            let arms = default.only_arms();
            let title: String = name[..1].to_uppercase() + &name[1..];
            let on = *chosen == skin;
            grid = grid.child(
                self.tile(
                    SharedString::from(format!("skin-default-{name}")),
                    self.skin_thumb(uuid, &skin, arms.unwrap_or(chosen_slim)),
                    title.into(),
                    on,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.pick_skin(skin.clone(), arms);
                    cx.notify();
                })),
            );
        }
        grid
    }
}
