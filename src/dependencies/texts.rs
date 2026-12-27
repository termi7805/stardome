use super::toolbox::{self, Data, Missing, Offer, VERSION};
use super::{Told, Unread, scanner};
use crate::clean;
use crate::dismissals;
use crate::module::Severity;
use crate::texts::{Lang, size};

const MENTIONED: usize = 4;

impl Lang {
    pub(super) fn dependency(self, told: &Told) -> (String, String) {
        let Told { package, flaws, was_there, malicious, range } = told;
        let (name, version) = (&package.name, &package.version);
        let what = match range {
            None => format!("{name} {version}"),
            Some((range, true)) => self.pick(
                format!("{name} {range}, con cualquier versión que admite,"),
                format!("{name} {range}, with any version it allows,"),
            ),
            Some((range, false)) => self.pick(
                format!("{name} {range} admite la versión {version}, que"),
                format!("{name} {range} allows version {version}, which"),
            ),
        };
        let ids: Vec<_> = flaws.iter().take(MENTIONED).map(|flaw| &flaw.shown[..]).collect();
        let mut ids = ids.join(", ");
        let more = flaws.len().saturating_sub(MENTIONED);
        if more > 0 {
            ids += &self.pick(format!(" y {more} más"), format!(" and {more} more"));
        }
        if *malicious {
            return (
                self.pick(
                    format!("{what} figura como paquete malicioso ({ids}): instalarlo puede ejecutar código dañino."),
                    format!("{what} is listed as a malicious package ({ids}): installing it may run harmful code."),
                ),
                self.pick(
                    "quítalo y no lo instales. Si ya se ha instalado, cambia las claves que hubiera en ese equipo.",
                    "remove it and do not install it. If it is already installed, replace the keys that computer had.",
                )
                .to_string(),
            );
        }
        let count = flaws.len();
        let only_notices = flaws.iter().all(|flaw| flaw.notice);
        let problems = match (only_notices, count) {
            (true, 1) => self.pick("1 advertencia".to_string(), "1 notice".to_string()),
            (true, _) => self.pick(format!("{count} advertencias"), format!("{count} notices")),
            (false, 1) => self
                .pick("1 vulnerabilidad conocida".to_string(), "1 known vulnerability".to_string()),
            (false, _) => self.pick(
                format!("{count} vulnerabilidades conocidas"),
                format!("{count} known vulnerabilities"),
            ),
        };
        let mut text = match was_there {
            true => {
                let were = match count {
                    1 => self.pick("estaba", "was"),
                    _ => self.pick("estaban", "were"),
                };
                self.pick(
                    format!("{what} trae {problems} que antes no {were}: {ids}."),
                    format!("{what} brings {problems} that {were} not there before: {ids}."),
                )
            }
            false => self.pick(
                format!("{what} tiene {problems}: {ids}."),
                format!("{what} has {problems}: {ids}."),
            ),
        };
        if only_notices {
            text += self.pick(
                " No es un fallo confirmado: puede ser que nadie mantenga el paquete, o que una parte sea fácil de usar mal.",
                " It is not a confirmed failure: maybe nobody maintains the package, or part of it is easy to misuse.",
            );
        }
        let scores = flaws.iter().filter_map(|flaw| flaw.score.as_deref());
        let worst = scores.max_by(|one, other| {
            let read = |text: &str| text.parse::<f32>().unwrap_or_default();
            read(one).total_cmp(&read(other))
        });
        if let Some(score) = worst {
            text += &self.pick(
                format!(" Gravedad máxima: {score} de 10 (CVSS)."),
                format!(" Highest severity: {score} out of 10 (CVSS)."),
            );
        }
        if package.only_development && flaws.iter().any(|flaw| flaw.severity == Severity::High) {
            text +=
                self.pick(" Solo se usa para desarrollar.", " It is only used for development.");
        }
        let is_unknown = range.is_some_and(|(_, is_sure)| !is_sure);
        if is_unknown {
            text += self.pick(
                " No se sabe qué versión se instala: el archivo de bloqueo no lo dice.",
                " There is no way to know which version is installed: the lockfile does not say.",
            );
        }
        let fixes = flaws.iter().filter_map(|flaw| flaw.fix.as_deref());
        let best = fixes.max_by(|one, other| super::versions::compare(one, other));
        let without = flaws.iter().filter(|flaw| flaw.fix.is_none()).count();
        let fix = match (best, without) {
            (None, _) => self.pick(
                "no consta ninguna versión que lo arregle. Comprueba si te afecta o usa otro paquete.".to_string(),
                "no version is known to fix it. Check whether it affects you or use another package.".to_string(),
            ),
            (Some(best), 0) if is_unknown => self.pick(
                format!("pide la versión {best} como mínimo y actualiza el archivo de bloqueo."),
                format!("ask for version {best} at least and update the lockfile."),
            ),
            (Some(best), 0) => self.pick(
                format!("usa la versión {best} o posterior. Si la trae otro paquete, actualiza ese."),
                format!("use version {best} or later. If another package brings it, update that one."),
            ),
            (Some(best), _) => self.pick(
                format!("usa la versión {best} o posterior: arregla {} de {count}; para el resto no consta arreglo.", count - without),
                format!("use version {best} or later: it fixes {} of {count}; no fix is known for the rest.", count - without),
            ),
        };
        (text, fix)
    }

    pub(super) fn unread(self, unread: &Unread) -> String {
        let not = self.pick("dependencias sin revisar: ", "dependencies not reviewed: ");
        let listed = |names: &[String]| {
            let shown: Vec<_> =
                names.iter().take(MENTIONED).map(|name| clean::text(name)).collect();
            let more = if names.len() > MENTIONED { ", …" } else { "" };
            shown.join(", ") + more
        };
        let what = match unread {
            Unread::Link => self.pick("es un enlace", "it is a link").to_string(),
            Unread::NotText => self.pick("no es texto UTF-8", "it is not UTF-8 text").to_string(),
            Unread::Broken => self
                .pick(
                    "OSV-Scanner no entiende el archivo. Puede estar mal escrito",
                    "OSV-Scanner does not understand the file. It may be badly written",
                )
                .to_string(),
            Unread::Empty => self
                .pick(
                    "OSV-Scanner no ha encontrado ninguna dentro",
                    "OSV-Scanner found none inside",
                )
                .to_string(),
            Unread::TooManyFiles => self
                .pick(
                    "hay demasiados archivos de dependencias",
                    "there are too many dependency files",
                )
                .to_string(),
            Unread::TooManyFindings => {
                return self
                    .pick(
                        "tiene más de 1000 avisos: solo se dan los 1000 más graves",
                        "it has more than 1000 findings: only the 1000 most serious are given",
                    )
                    .to_string();
            }
            Unread::Unsupported => self
                .pick(
                    "este tipo de proyecto todavía no se revisa",
                    "this kind of project is not reviewed yet",
                )
                .to_string(),
            Unread::Loose(names) => {
                let names = listed(names);
                self.pick(
                    format!("sin versión exacta (==) no se sabe cuál se instala: {names}"),
                    format!(
                        "without an exact version (==) there is no way to know which one is \
                        installed: {names}"
                    ),
                )
            }
            Unread::OnlyDirect => {
                return self
                    .pick(
                        "solo se revisan las dependencias escritas aquí con su versión, no las \
                         que traen ellas",
                        "only the dependencies written here with their version are reviewed, not \
                         the ones they bring",
                    )
                    .to_string();
            }
            Unread::OldGo => {
                return self
                    .pick(
                        "es de Go 1.16 o anterior y no nombra las dependencias indirectas: esas \
                         no se revisan",
                        "it is from Go 1.16 or earlier and does not name the indirect \
                         dependencies: those are not reviewed",
                    )
                    .to_string();
            }
            Unread::NoLock => self
                .pick(
                    "cambian aquí, pero no hay un archivo de bloqueo que cambie con ellas y diga \
                     qué versiones se instalan",
                    "they change here, but no lockfile changes with them to tell which versions \
                     are installed",
                )
                .to_string(),
            Unread::NotInLock(names) => {
                let names = listed(names);
                self.pick(
                    format!("no están en el archivo de bloqueo: {names}"),
                    format!("they are not in the lockfile: {names}"),
                )
            }
            Unread::Scanner(trouble) => self.scanner_trouble(trouble),
            Unread::NoData(ecosystem, missing) => {
                let order = format!("stardome download {ecosystem}");
                match missing {
                    Missing::Altered => self.pick(
                        format!("los datos de {ecosystem} están dañados. Descárgalos otra vez con «{order}»"),
                        format!("the {ecosystem} data is damaged. Download it again with \"{order}\""),
                    ),
                    _ => self.pick(
                        format!("faltan los datos de {ecosystem}. Descárgalos con «{order}»"),
                        format!("the {ecosystem} data is missing. Download it with \"{order}\""),
                    ),
                }
            }
            Unread::NoSource(ecosystem) if ecosystem.is_empty() => self
                .pick(
                    "algunas vienen de un sitio sin datos de vulnerabilidades",
                    "some come from a place without vulnerability data",
                )
                .to_string(),
            Unread::NoSource(ecosystem) => {
                let ecosystem = clean::text(ecosystem);
                self.pick(
                    format!("no hay datos para las de {ecosystem}"),
                    format!("there is no data for those of {ecosystem}"),
                )
            }
            Unread::OldData(ecosystem, days) => {
                return self.pick(
                    format!(
                        "los datos de {ecosystem} son de hace {days} días: faltan las \
                        vulnerabilidades posteriores. Actualízalos con «stardome download»"
                    ),
                    format!(
                        "the {ecosystem} data is {days} days old: later vulnerabilities are \
                        missing. Update it with \"stardome download\""
                    ),
                );
            }
        };
        format!("{not}{what}")
    }

    fn scanner_trouble(self, trouble: &scanner::Trouble) -> String {
        match trouble {
            scanner::Trouble::Missing(missing) => {
                let state = self.scanner_state(missing);
                let advice = match missing {
                    Missing::Absent | Missing::Altered => self.pick(
                        ". Descárgalo con «stardome download», o apaga stardome:dependencies en la \
                         configuración",
                        ". Download it with \"stardome download\", or turn off \
                         stardome:dependencies in the settings",
                    ),
                    Missing::NoBuild | Missing::NoFolder => "",
                };
                self.pick(
                    format!("hace falta OSV-Scanner {VERSION}, y {state}{advice}"),
                    format!("OSV-Scanner {VERSION} is needed, and {state}{advice}"),
                )
            }
            scanner::Trouble::Start(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("OSV-Scanner no ha podido empezar ({detail})"),
                    format!("OSV-Scanner could not start ({detail})"),
                )
            }
            scanner::Trouble::Slow => self
                .pick("OSV-Scanner no ha terminado a tiempo", "OSV-Scanner did not finish in time")
                .to_string(),
            scanner::Trouble::Endless => self
                .pick("OSV-Scanner ha dado demasiados datos", "OSV-Scanner gave too much data")
                .to_string(),
            scanner::Trouble::Strange => self
                .pick(
                    "OSV-Scanner ha fallado o su respuesta no se entiende",
                    "OSV-Scanner failed or its answer is not understood",
                )
                .to_string(),
        }
    }

    pub(crate) fn scanner_state(self, missing: &Missing) -> &'static str {
        match missing {
            Missing::Absent => self.pick("no está instalado", "it is not installed"),
            Missing::Altered => self.pick(
                "la copia que hay no es la auténtica de esa versión, así que no se usa",
                "the copy there is not the authentic one of that version, so it is not used",
            ),
            Missing::NoBuild => {
                self.pick("no lo hay para este sistema", "there is none for this system")
            }
            Missing::NoFolder => self.pick(
                "no se encuentra la carpeta personal donde se guarda",
                "the home folder where it is kept was not found",
            ),
        }
    }

    pub(super) fn waiting(self, kinds: &[&str], bytes: Option<u64>) -> String {
        let kinds = kinds.join(", ");
        match bytes.map(size) {
            Some(bytes) => self.pick(
                format!(
                    "Dependencias sin revisar ({kinds}): falta descargar lo necesario, unos {bytes}, \
                    con «stardome download»."
                ),
                format!(
                    "Dependencies not reviewed ({kinds}): what is needed has to be downloaded, \
                    about {bytes}, with \"stardome download\"."
                ),
            ),
            None => self.pick(
                format!(
                    "Dependencias sin revisar ({kinds}): OSV-Scanner no se puede usar en este sistema."
                ),
                format!(
                    "Dependencies not reviewed ({kinds}): OSV-Scanner cannot be used on this system."
                ),
            ),
        }
    }

    pub(crate) fn asleep(self) -> &'static str {
        self.pick("sin usar: necesita una descarga", "not in use: it needs a download")
    }

    pub(crate) fn downloads_removed(self, folder: &str) -> String {
        let folder = clean::text(folder);
        self.pick(
            format!("Borrado lo descargado en {folder}. Las dependencias dejan de revisarse.\n"),
            format!(
                "Deleted what was downloaded to {folder}. Dependencies are no longer reviewed.\n"
            ),
        )
    }

    pub(crate) fn data_ages(self, ages: &[(&str, &Data)]) -> String {
        let age = |(ecosystem, data): &(&str, &Data)| {
            let (day, days) = (dismissals::day(data.day()), data.days());
            match days {
                0 => self.pick(
                    format!("{ecosystem}, del {day} (hoy)"),
                    format!("{ecosystem}, from {day} (today)"),
                ),
                1 => self.pick(
                    format!("{ecosystem}, del {day} (hace 1 día)"),
                    format!("{ecosystem}, from {day} (1 day old)"),
                ),
                _ => self.pick(
                    format!("{ecosystem}, del {day} (hace {days} días)"),
                    format!("{ecosystem}, from {day} ({days} days old)"),
                ),
            }
        };
        let ages: Vec<_> = ages.iter().map(age).collect();
        let ages = ages.join("; ");
        self.pick(
            format!("Datos de vulnerabilidades: {ages}."),
            format!("Vulnerability data: {ages}."),
        )
    }

    pub(crate) fn download_plan(self, scanner: Option<u64>, offers: &[Offer]) -> String {
        let mut text = String::new();
        if let Some(bytes) = scanner {
            let (bytes, host) = (size(bytes), toolbox::SCANNER_HOST);
            text += &self.pick(
                format!(
                    "Se descarga OSV-Scanner {VERSION} de {host} ({bytes}, licencia Apache-2.0).\n"
                ),
                format!(
                    "Downloading OSV-Scanner {VERSION} from {host} ({bytes}, Apache-2.0 license).\n"
                ),
            );
        }
        let host = toolbox::DATA_HOST;
        for offer in offers {
            let (name, bytes) = (offer.ecosystem, size(offer.size));
            text += &match offer.is_current {
                true => self.pick(
                    format!("Los datos de {name} ya son los últimos.\n"),
                    format!("The {name} data is already the latest.\n"),
                ),
                false => self.pick(
                    format!("Se descargan los datos de {name} de {host} ({bytes}).\n"),
                    format!("Downloading the {name} data from {host} ({bytes}).\n"),
                ),
            };
        }
        text += self.pick(
            "Esos servidores solo ven qué archivos se piden. No se envía nada del proyecto.\n",
            "Those servers only see which files are asked for. Nothing of the project is sent.\n",
        );
        text
    }

    pub(crate) fn downloaded(self, folder: &str) -> String {
        let folder = clean::text(folder);
        self.pick(
            format!(
                "Listo, en {folder}. Las revisiones no usan internet: repite «stardome download» \
                para poner los datos al día.\n"
            ),
            format!(
                "Ready, in {folder}. Reviews do not use the internet: run \"stardome download\" \
                again to update the data.\n"
            ),
        )
    }

    pub(crate) fn download_trouble(self, trouble: &toolbox::Trouble) -> String {
        match trouble {
            toolbox::Trouble::Missing(missing) => self.scanner_state(missing).to_string(),
            toolbox::Trouble::NoCurl => {
                self.pick("falta el programa curl", "the program curl is missing").to_string()
            }
            toolbox::Trouble::Stopped => {
                self.pick("se ha parado la descarga", "the download was stopped").to_string()
            }
            toolbox::Trouble::Download(_, Some(5..=7)) => self
                .pick(
                    "no hay conexión con el servidor. Comprueba si hay internet",
                    "there is no connection with the server. Check the internet connection",
                )
                .to_string(),
            toolbox::Trouble::Download(what, Some(23)) => self.pick(
                format!("no se ha podido guardar {what}. Comprueba si queda espacio en el disco"),
                format!("{what} could not be saved. Check whether there is room on the disk"),
            ),
            toolbox::Trouble::Download(what, Some(code)) => self.pick(
                format!("la descarga de {what} ha fallado (error {code} de curl)"),
                format!("the download of {what} failed (curl error {code})"),
            ),
            toolbox::Trouble::Download(what, None) => self.pick(
                format!("la descarga de {what} no ha terminado"),
                format!("the download of {what} did not finish"),
            ),
            toolbox::Trouble::Unexpected(what) => self.pick(
                format!("lo descargado de {what} no es lo esperado: no se ha guardado"),
                format!("what was downloaded for {what} is not as expected: it was not saved"),
            ),
            toolbox::Trouble::Write(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido guardar ({detail})"),
                    format!("it could not be saved ({detail})"),
                )
            }
        }
    }
}
