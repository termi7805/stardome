use std::collections::BTreeMap;
use std::time::Duration;

use crate::clean;
use crate::content::Side;
use crate::findings::Notice;
use crate::module::{Failure, Severity};
use crate::outcome::{Outcome, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Usage(String),
    UnknownFormat(String),
    BaseWithoutChanges,
    NotARepository(String),
    NoGit,
    Git(String),
    GitTooSlow(Duration),
    BrokenHead,
    NoBase,
    SeveralBases(Vec<String>),
    UnknownBase(String),
    NothingInCommon { base: String, shallow: bool },
    Output(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    TooLarge(u64),
    TotalLimit(u64),
    Unreadable(String),
    NotAFile,
    UnsafeName,
    NotInClone,
    Submodule,
    OtherRepository,
    BeforeUnknown(Box<Reason>),
    Git(String),
    Module(String, String),
}

const HELP_ES: &str = "\
Stardome revisa la seguridad de los cambios de código: en local y sin IA.

Uso:
  stardome check                          revisa el proyecto entero
  stardome check --changes                revisa solo lo que ha cambiado
  stardome check --changes --base <ref>   elige con qué rama o commit comparar

Opciones:
  --format <text|sarif>   formato del resultado (text si no se indica)
  -h, --help              muestra esta ayuda
  -V, --version           muestra la versión

Códigos de salida:
  0   sin avisos, o con avisos que no bloquean
  1   con avisos que bloquean
  2   no se ha podido empezar o escribir el resultado
  3   revisión incompleta
";

const HELP_EN: &str = "\
Stardome reviews the security of code changes: locally and without AI.

Usage:
  stardome check                          reviews the whole project
  stardome check --changes                reviews only what has changed
  stardome check --changes --base <ref>   chooses the branch or commit to compare with

Options:
  --format <text|sarif>   format of the result (text by default)
  -h, --help              shows this help
  -V, --version           shows the version

Exit codes:
  0   no findings, or findings that do not block
  1   findings that block
  2   it could not start or write the result
  3   incomplete review
";

impl Lang {
    pub fn system() -> Self {
        match sys_locale::get_locale() {
            Some(locale) if locale.to_lowercase().starts_with("es") => Self::Es,
            _ => Self::En,
        }
    }

    fn pick<T>(self, es: T, en: T) -> T {
        match self {
            Self::Es => es,
            Self::En => en,
        }
    }

    pub(crate) fn help(self) -> &'static str {
        self.pick(HELP_ES, HELP_EN)
    }

    pub(crate) fn problem(self, problem: &Problem) -> String {
        match problem {
            Problem::Usage(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se entiende la orden ({detail}). Prueba con «stardome --help»."),
                    format!("the command is not valid ({detail}). Try \"stardome --help\"."),
                )
            }
            Problem::UnknownFormat(format) => {
                let format = clean::text(format);
                self.pick(
                    format!("no existe el formato «{format}». Usa text o sarif."),
                    format!("there is no \"{format}\" format. Use text or sarif."),
                )
            }
            Problem::BaseWithoutChanges => self
                .pick("--base solo vale junto a --changes.", "--base only works with --changes.")
                .to_string(),
            Problem::NotARepository(folder) => {
                let folder = clean::text(folder);
                self.pick(
                    format!("«{folder}» no está dentro de un repositorio de Git."),
                    format!("\"{folder}\" is not inside a Git repository."),
                )
            }
            Problem::NoGit => self
                .pick(
                    "no se encuentra Git. Instálalo y comprueba que está en el PATH.",
                    "Git was not found. Install it and check that it is in the PATH.",
                )
                .to_string(),
            Problem::Git(detail) => {
                let detail = clean::text(detail.trim());
                self.pick(
                    format!("Git no ha podido leer el repositorio: {detail}"),
                    format!("Git could not read the repository: {detail}"),
                )
            }
            Problem::GitTooSlow(limit) => {
                let limit = limit.as_secs_f32();
                self.pick(
                    format!("Git no ha respondido en {limit} segundos."),
                    format!("Git did not answer in {limit} seconds."),
                )
            }
            Problem::BrokenHead => self
                .pick(
                    "no se encuentra el commit actual (HEAD). El repositorio puede estar dañado.",
                    "the current commit (HEAD) was not found. The repository may be damaged.",
                )
                .to_string(),
            Problem::NoBase => self
                .pick(
                    "no se sabe con qué rama comparar: no hay origin/HEAD, main ni master. \
                     Indícala con --base <rama>.",
                    "there is no way to know which branch to compare with: there is no \
                     origin/HEAD, main or master. Choose it with --base <branch>.",
                )
                .to_string(),
            Problem::SeveralBases(names) => {
                let names = clean::text(&names.join(", "));
                self.pick(
                    format!(
                        "hay varias ramas base posibles: {names}. Elige una con --base <rama>."
                    ),
                    format!(
                        "several branches could be the base: {names}. Choose with --base <branch>."
                    ),
                )
            }
            Problem::UnknownBase(name) => {
                let name = clean::text(name);
                self.pick(
                    format!("«{name}» no es una rama ni un commit de este repositorio."),
                    format!("\"{name}\" is not a branch or commit of this repository."),
                )
            }
            Problem::NothingInCommon { base, shallow } => {
                let base = clean::text(base);
                let advice = match shallow {
                    true => self.pick(
                        " Este clon no tiene toda la historia: descárgala con \
                         «git fetch --unshallow» o elige otra base con --base.",
                        " This clone lacks part of the history: get it with \
                         \"git fetch --unshallow\" or choose another base with --base.",
                    ),
                    false => self.pick(
                        " Elige otra base con --base <rama>.",
                        " Choose another base with --base <branch>.",
                    ),
                };
                self.pick(
                    format!("no se encuentra un punto común con «{base}».{advice}"),
                    format!("no common point with \"{base}\" was found.{advice}"),
                )
            }
            Problem::Output(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido escribir el resultado: {detail}"),
                    format!("the result could not be written: {detail}"),
                )
            }
        }
    }

    pub(crate) fn reason(self, reason: &Reason) -> String {
        match reason {
            Reason::TooLarge(limit) => {
                let limit = size(*limit);
                self.pick(format!("pasa de {limit}"), format!("larger than {limit}"))
            }
            Reason::TotalLimit(limit) => {
                let limit = size(*limit);
                self.pick(
                    format!("se ha llegado al límite de {limit} por revisión"),
                    format!("the limit of {limit} per review was reached"),
                )
            }
            Reason::Unreadable(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se puede leer ({detail})"),
                    format!("cannot be read ({detail})"),
                )
            }
            Reason::NotAFile => {
                self.pick("no es un archivo normal", "it is not a regular file").to_string()
            }
            Reason::UnsafeName => self
                .pick("su nombre no se puede abrir de forma segura", "its name is not safe to open")
                .to_string(),
            Reason::NotInClone => self
                .pick("su contenido no está en este clon", "its content is not in this clone")
                .to_string(),
            Reason::Submodule => self
                .pick(
                    "es un submódulo: hay que revisarlo en su propia carpeta",
                    "it is a submodule: review it in its own folder",
                )
                .to_string(),
            Reason::OtherRepository => self
                .pick(
                    "es otro repositorio: hay que revisarlo en su propia carpeta",
                    "it is another repository: review it in its own folder",
                )
                .to_string(),
            Reason::BeforeUnknown(reason) => {
                let reason = self.reason(reason);
                self.pick(
                    format!("falta su versión anterior ({reason}); se trata como nuevo"),
                    format!("its previous version is missing ({reason}); it is treated as new"),
                )
            }
            Reason::Git(detail) => {
                let detail = clean::text(detail);
                self.pick(format!("aviso de Git: {detail}"), format!("warning from Git: {detail}"))
            }
            Reason::Module(module, detail) => {
                format!("{}: {}", clean::text(module), clean::text(detail))
            }
        }
    }

    pub(crate) fn failure(self, failure: &Failure) -> String {
        match failure {
            Failure::Reported(detail) => {
                let detail = clean::text(detail);
                self.pick(format!("ha fallado ({detail})"), format!("failed ({detail})"))
            }
            Failure::Panicked => self
                .pick("ha fallado por un error interno", "failed because of an internal error")
                .to_string(),
            Failure::TooSlow(limit) => {
                let limit = limit.as_secs_f32();
                self.pick(
                    format!("no ha terminado en {limit} segundos"),
                    format!("did not finish in {limit} seconds"),
                )
            }
        }
    }

    pub(crate) fn progress(self, files: usize, modules: usize) -> String {
        let (files, modules) = (self.files(files), self.count(modules, MODULE));
        self.pick(
            format!("Revisando {files} con {modules}…"),
            format!("Reviewing {files} with {modules}…"),
        )
    }

    pub(crate) fn scope(self, outcome: &Outcome) -> String {
        let mut files = self.files(outcome.files);
        if outcome.binaries > 0 {
            let binaries = self.count(outcome.binaries, BINARY);
            files += &format!(" ({binaries})");
        }
        match &outcome.base {
            Some(base) => {
                let (name, commit) = (clean::text(&base.name), &base.commit[..10]);
                self.pick(
                    format!("Cambios desde {name} (punto común {commit}): {files}."),
                    format!("Changes since {name} (common point {commit}): {files}."),
                )
            }
            None if outcome.only_changes => self.pick(
                format!("No hay ningún commit: todo cuenta como nuevo. {files}."),
                format!("There are no commits: everything counts as new. {files}."),
            ),
            None => {
                self.pick(format!("Proyecto entero: {files}."), format!("Whole project: {files}."))
            }
        }
    }

    pub(crate) fn severity(self, severity: Severity) -> &'static str {
        match severity {
            Severity::High => self.pick("ALTA", "HIGH"),
            Severity::Medium => self.pick("MEDIA", "MEDIUM"),
            Severity::Low => self.pick("BAJA", "LOW"),
        }
    }

    pub(crate) fn origin(self, notice: &Notice) -> Vec<&'static str> {
        let mut details = Vec::new();
        if notice.finding.location.side == Side::Before {
            details.push(self.pick(
                "(en la versión anterior: el cambio lo quita)",
                "(in the previous version: the change removes it)",
            ));
        }
        if notice.staged {
            details.push(self.pick(
                "(en lo preparado para el commit, no en el archivo actual)",
                "(in what is staged for the commit, not in the current file)",
            ));
        }
        details
    }

    pub(crate) fn fix(self) -> &'static str {
        self.pick("Arreglo", "Fix")
    }

    pub(crate) fn unreviewed_title(self, count: usize) -> String {
        self.pick(format!("Sin revisar ({count}):"), format!("Not reviewed ({count}):"))
    }

    pub(crate) fn and_more(self, count: usize) -> String {
        self.pick(
            format!("y {count} más; --format sarif los da todos"),
            format!("and {count} more; --format sarif lists them all"),
        )
    }

    pub(crate) fn no_modules(self) -> &'static str {
        self.pick(
            "Esta versión no tiene ningún módulo de revisión: no se ha analizado el contenido.",
            "This version has no review modules: the content has not been analysed.",
        )
    }

    pub(crate) fn modules(self) -> &'static str {
        self.pick("Módulos", "Modules")
    }

    pub(crate) fn finished(self) -> &'static str {
        self.pick("terminado", "finished")
    }

    pub(crate) fn already_known(self, count: usize) -> String {
        match count {
            1 => self.pick(
                "1 aviso ya estaba antes del cambio y no se muestra.".to_string(),
                "1 finding was there before the change and is not shown.".to_string(),
            ),
            _ => self.pick(
                format!("{count} avisos ya estaban antes del cambio y no se muestran."),
                format!("{count} findings were there before the change and are not shown."),
            ),
        }
    }

    pub(crate) fn verdict(
        self,
        verdict: Verdict,
        complete: bool,
        counts: &BTreeMap<Severity, usize>,
    ) -> String {
        let total = self.count(counts.values().sum(), NOTICE);
        let detail: Vec<_> = counts
            .iter()
            .rev()
            .map(|(severity, count)| format!("{count} {}", self.severity(*severity).to_lowercase()))
            .collect();
        let found = format!("{total} ({})", detail.join(", "));
        let incomplete = self.pick("Revisión incompleta", "Incomplete review");
        match verdict {
            Verdict::Clean => self.pick("Sin avisos.", "No findings.").to_string(),
            Verdict::Warnings => {
                self.pick(format!("{found}. No bloquea."), format!("{found}. Not blocking."))
            }
            Verdict::Blocking => {
                let rest = if complete { String::new() } else { format!(" {incomplete}.") };
                self.pick(format!("{found}. Bloquea.{rest}"), format!("{found}. Blocking.{rest}"))
            }
            Verdict::Incomplete if counts.is_empty() => format!("{incomplete}."),
            Verdict::Incomplete => format!("{incomplete}. {found}."),
        }
    }

    pub(crate) fn no_guarantee(self) -> &'static str {
        self.pick(
            "Este resultado no garantiza que el código sea seguro.",
            "This result does not guarantee that the code is safe.",
        )
    }

    pub(crate) fn root(self) -> &'static str {
        self.pick("Carpeta raíz del repositorio", "Root folder of the repository")
    }

    fn files(self, count: usize) -> String {
        self.count(count, FILE)
    }

    fn count(self, count: usize, [es, es_many, en, en_many]: [&str; 4]) -> String {
        match count {
            1 => format!("1 {}", self.pick(es, en)),
            _ => format!("{count} {}", self.pick(es_many, en_many)),
        }
    }
}

const FILE: [&str; 4] = ["archivo", "archivos", "file", "files"];
const MODULE: [&str; 4] = ["módulo", "módulos", "module", "modules"];
const BINARY: [&str; 4] = ["binario", "binarios", "binary", "binary"];
const NOTICE: [&str; 4] = ["aviso", "avisos", "finding", "findings"];

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KiB", bytes >> 10),
        _ => format!("{} MiB", bytes >> 20),
    }
}
