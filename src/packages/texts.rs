use std::collections::{BTreeMap, BTreeSet};

use super::registry::{Mark, Trouble};
use super::{Kept, Told, Unread};
use crate::clean;
use crate::content::RepoPath;
use crate::texts::Lang;

const MENTIONED: usize = 5;

fn listed(names: impl ExactSizeIterator<Item = String>) -> String {
    let more = if names.len() > MENTIONED { ", …" } else { "" };
    names.take(MENTIONED).collect::<Vec<_>>().join(", ") + more
}

impl Lang {
    fn days_ago(self, days: u64) -> String {
        match days {
            0 => self.pick("hoy", "today").to_string(),
            1 => self.pick("hace 1 día", "1 day ago").to_string(),
            2..=364 => self.pick(format!("hace {days} días"), format!("{days} days ago")),
            _ => self.pick("hace más de un año", "more than a year ago").to_string(),
        }
    }

    pub(super) fn package(self, ecosystem: &str, name: &str, told: &Told) -> (String, String) {
        let name = clean::text(name);
        let first = |date: &str, days: u64| {
            let ago = self.days_ago(days);
            self.pick(
                format!("Lo más antiguo que hay de él en {ecosystem} es del {date} ({ago})."),
                format!("The oldest that {ecosystem} has of it is from {date} ({ago})."),
            )
        };
        match told {
            Told::Absent { near } => {
                let mut text = self.pick(
                    format!("{ecosystem} no tiene ningún paquete público llamado «{name}»."),
                    format!("{ecosystem} has no public package called \"{name}\"."),
                );
                text += self.pick(
                    " Si el nombre es inventado, quien lo registre decidirá qué se instala.",
                    " If the name is made up, whoever registers it will decide what is installed.",
                );
                let fix = match near {
                    Some(near) => self.pick(
                        format!("comprueba el nombre: hay uno muy conocido casi igual, «{near}»."),
                        format!(
                            "check the name: there is a well-known one almost equal, \"{near}\"."
                        ),
                    ),
                    None => self.pick(
                        "comprueba el nombre. Si es un paquete privado, indica en el proyecto de \
                         qué registro sale."
                            .to_string(),
                        "check the name. If it is a private package, say in the project which \
                         registry it comes from."
                            .to_string(),
                    ),
                };
                (text, fix)
            }
            Told::Recent { days, date } => (
                self.pick(
                    format!("«{name}» es muy reciente. {}", first(date, *days)),
                    format!("\"{name}\" is very recent. {}", first(date, *days)),
                ),
                self.pick(
                    "mira quién lo publica y si de verdad lo necesitas.",
                    "look at who publishes it and whether you really need it.",
                )
                .to_string(),
            ),
            Told::Similar { near, since, mark } => {
                let mut text = self.pick(
                    format!(
                        "«{name}» se escribe casi igual que «{near}», un paquete muy conocido de \
                         {ecosystem}, y es otro."
                    ),
                    format!(
                        "\"{name}\" is written almost like \"{near}\", a well-known package of \
                         {ecosystem}, and is a different one."
                    ),
                );
                text += &match since {
                    Some((days, date)) => format!(" {}", first(date, *days)),
                    None => self
                        .pick(
                            " No se sabe desde cuándo existe.",
                            " It is not known how long it has existed.",
                        )
                        .to_string(),
                };
                text += match mark {
                    Some(Mark::Withdrawn) => self.pick(
                        " Consta en el registro como suplantación o retirado por seguridad.",
                        " Its registry shows it as a typosquat or withdrawn for security.",
                    ),
                    Some(Mark::PointsToNear) => self.pick(
                        " Está en desuso, y su autor remite al conocido.",
                        " It is deprecated, and its author points to the well-known one.",
                    ),
                    None => "",
                };
                let fix = self.pick(
                    format!("comprueba si querías «{near}»."),
                    format!("check whether you wanted \"{near}\"."),
                );
                (text, fix)
            }
        }
    }

    pub(super) fn not_asked(self, unread: &Unread, names: &BTreeSet<String>) -> String {
        let why = match unread {
            Unread::NotUnderstood => self.pick(
                "no se entiende qué paquetes pide",
                "there is no way to tell which packages it asks for",
            ),
            Unread::OddName => self.pick(
                "el nombre no es válido en su registro, y no se ha consultado",
                "the name is not valid in its registry, and was not looked up",
            ),
            Unread::NotAsked(trouble) => match trouble {
                Trouble::NoCurl => self
                    .pick("falta «curl» para consultarlos", "\"curl\" is needed to look them up"),
                Trouble::NoConnection => {
                    self.pick("no hay conexión con el registro", "the registry cannot be reached")
                }
                Trouble::Busy => self.pick(
                    "el registro no acepta más consultas por ahora",
                    "the registry does not accept more requests for now",
                ),
                Trouble::Odd => self.pick(
                    "el registro ha dado una respuesta inesperada",
                    "the registry gave an unexpected answer",
                ),
                Trouble::TooLarge => self.pick(
                    "la respuesta del registro es demasiado grande",
                    "the answer of the registry is too large",
                ),
                Trouble::TooMany => self.pick(
                    "hay demasiados para una sola revisión",
                    "there are too many for a single review",
                ),
                Trouble::Slow => self.pick("se ha acabado el tiempo", "time ran out"),
            },
        };
        let start = self.pick("paquetes nuevos sin revisar", "new packages not reviewed");
        let names = listed(names.iter().map(|name| clean::text(name)));
        let names = if names.is_empty() { names } else { format!(": {names}") };
        format!("{start}: {why}{names}")
    }

    pub(super) fn kept_private(
        self,
        why: Kept,
        ecosystem: &str,
        names: &BTreeSet<String>,
    ) -> String {
        let names = listed(names.iter().map(|name| clean::text(name)));
        let why = match why {
            Kept::Elsewhere => self
                .pick("no salen del registro público", "they do not come from the public registry"),
            Kept::OtherRegistry => self.pick(
                "el proyecto o este equipo usan otro registro",
                "the project or this computer uses another registry",
            ),
            Kept::MaybePrivate => {
                self.pick("su ámbito puede ser privado", "their scope may be private")
            }
            Kept::Unclear => self.pick(
                "su catálogo no deja claro de dónde salen",
                "their catalog does not make clear where they come from",
            ),
            Kept::Unread => self.pick(
                "no se puede leer un archivo que puede nombrar otro registro o un paquete del \
                 proyecto",
                "a file that may name another registry or a package of the project cannot be read",
            ),
        };
        self.pick(
            format!("Sin consultar en {ecosystem}, porque {why}: {names}."),
            format!("Not looked up in {ecosystem}, because {why}: {names}."),
        )
    }

    pub(super) fn other_kinds(self, paths: &BTreeSet<RepoPath>) -> String {
        let paths = listed(paths.iter().map(RepoPath::shown));
        self.pick(
            format!(
                "Los paquetes nuevos solo se miran en npm, PyPI, crates.io y Packagist: no se han \
                 mirado los de {paths}."
            ),
            format!(
                "New packages are only looked at in npm, PyPI, crates.io and Packagist: the ones \
                 in {paths} were not."
            ),
        )
    }

    pub(super) fn not_lists(self, paths: &BTreeSet<RepoPath>) -> String {
        let paths = listed(paths.iter().map(RepoPath::shown));
        self.pick(
            format!("Parecen texto y no listas de paquetes, y no se han mirado: {paths}."),
            format!("These look like text and not like lists of packages, and were not looked at: {paths}."),
        )
    }

    pub(crate) fn also_in(self, paths: &BTreeSet<RepoPath>) -> String {
        let paths = listed(paths.iter().map(RepoPath::shown));
        self.pick(format!(" También en {paths}."), format!(" Also in {paths}."))
    }

    pub(super) fn were_asked(self, asked: &BTreeMap<&str, usize>) -> String {
        let hosts: Vec<_> = asked.iter().map(|(host, count)| format!("{host} ({count})")).collect();
        let hosts = hosts.join(", ");
        self.pick(
            format!("Nombres de paquetes consultados en internet: {hosts}."),
            format!("Package names looked up on the internet: {hosts}."),
        )
    }

    pub(super) fn no_place_to_ask(self) -> String {
        self.pick("no se sabe en qué proyecto se está", "the project is not known").to_string()
    }

    pub(crate) fn needs_consent(self, module: &str) -> String {
        self.pick(
            format!(
                "sin usar: el proyecto lo pide, pero consulta internet y solo tú puedes \
                 encenderlo, con «stardome set {module} block --default»"
            ),
            format!(
                "not in use: the project asks for it, but it uses the internet and only you can \
                 turn it on, with \"stardome set {module} block --default\""
            ),
        )
    }
}
