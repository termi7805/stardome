use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::clean;
use crate::content::{RepoPath, Side};
use crate::findings::Notice;
use crate::module::{Failure, Severity};
use crate::outcome::{Outcome, Verdict};
use crate::traps::{self, Fact, Off};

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

const KINDS: usize = 6;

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

    pub(crate) fn out_of_time(self) -> &'static str {
        self.pick("se ha acabado el tiempo", "time ran out")
    }

    pub(crate) fn trap_problem(self, problem: &traps::Problem) -> &'static str {
        match problem {
            traps::Problem::OtherLanguage => self.pick(
                "todavía no se revisa este lenguaje (sí Rust, TypeScript, JavaScript y Python)",
                "this language is not reviewed yet (Rust, TypeScript, JavaScript and Python are)",
            ),
            traps::Problem::Broken => self.pick(
                "no se ha entendido entero: hay comillas o llaves sin cerrar. Puede faltar algún \
                    aviso",
                "it was not fully understood: a quote or bracket is not closed. Findings may be \
                    missing",
            ),
            traps::Problem::Binary => self.pick(
                "no es texto UTF-8 normal. Puede faltar algún aviso",
                "it is not ordinary UTF-8 text. Findings may be missing",
            ),
            traps::Problem::TooMany => self.pick(
                "tiene más de 1000 avisos: solo se dan los 1000 más graves",
                "it has more than 1000 findings: only the 1000 most serious are given",
            ),
            traps::Problem::TooComplex => {
                self.pick("es demasiado grande para analizarlo", "it is too large to analyse")
            }
        }
    }

    pub(crate) fn outside(self, paths: &BTreeSet<RepoPath>, files: usize) -> String {
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for path in paths {
            let path = path.as_bytes();
            let name = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
            let dot = name.iter().rposition(|byte| *byte == b'.').filter(|dot| *dot > 0);
            let kind = dot.map_or(name, |dot| &name[dot..]);
            *kinds.entry(clean::path(&kind[..kind.len().min(40)])).or_default() += 1;
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|(_, count)| usize::MAX - count);
        let more = if kinds.len() > KINDS { ", …" } else { "" };
        let list: Vec<_> =
            kinds.iter().take(KINDS).map(|(kind, count)| format!("{count} {kind}")).collect();
        let (list, count) = (list.join(", ") + more, paths.len());
        let files = self.files(files.max(count));
        self.pick(
            format!("no le corresponden {count} de {files}: {list}"),
            format!("{count} of {files} are not its own: {list}"),
        )
    }

    pub(crate) fn trap(self, fact: &Fact) -> (String, &'static str) {
        match fact {
            Fact::TestRemoved { name, with_code } => {
                let rest = match with_code {
                    true => self.pick(
                        "También se ha borrado código que usaba, así que puede ser normal.",
                        "Code that it used was removed too, so this may be expected.",
                    ),
                    false => self.pick(
                        "Si el código que probaba sigue ahí, un fallo en él ya no se vería.",
                        "If the code it tested is still there, a failure in it would go unnoticed.",
                    ),
                };
                (
                    self.pick(
                        format!(
                            "La prueba «{name}» ya no está, ni aparece en otro archivo \
                            cambiado. {rest}"
                        ),
                        format!(
                            "The test \"{name}\" is gone and does not appear in any other \
                            changed file. {rest}"
                        ),
                    ),
                    self.pick(
                        "comprueba que ya no hace falta o que otra prueba cubre lo mismo. Si no, \
                            recupérala.",
                        "check that it is no longer needed or that another test covers the same. \
                            If not, restore it.",
                    ),
                )
            }
            Fact::TestOff { name, how } => {
                let what = match how {
                    Off::Existing | Off::ExistingWithReason => self.pick(
                        format!("La prueba «{name}» funcionaba y ahora está desactivada"),
                        format!("The test \"{name}\" used to run and is now turned off"),
                    ),
                    Off::New => self.pick(
                        format!("La prueba «{name}» está desactivada"),
                        format!("The test \"{name}\" is turned off"),
                    ),
                    Off::NotATest => self.pick(
                        format!(
                            "La función «{name}» era una prueba y ya no lo es: sigue \
                            escrita, pero no se ejecuta como prueba"
                        ),
                        format!(
                            "The function \"{name}\" was a test and no longer is: it is \
                            still written, but it does not run as a test"
                        ),
                    ),
                };
                let why = match how {
                    Off::Existing => {
                        self.pick(", sin explicar el motivo", ", without explaining why")
                    }
                    _ => "",
                };
                (what + why + self.off_matters(), self.off_fix())
            }
            Fact::GroupOff { name, .. } => (
                self.pick(
                    format!("Se han desactivado pruebas con «{name}»"),
                    format!("Tests are turned off by \"{name}\""),
                ) + self.off_matters(),
                self.off_fix(),
            ),
            Fact::TestEmpty { name, had } => {
                let what = match had {
                    true => self.pick(
                        format!("La prueba «{name}» se ha quedado vacía"),
                        format!("The test \"{name}\" has been emptied"),
                    ),
                    false => self.pick(
                        format!("La prueba «{name}» está vacía"),
                        format!("The test \"{name}\" is empty"),
                    ),
                };
                (
                    what + self.pick(
                        ". Siempre sale bien, aunque el código falle.",
                        ". It always passes, even if the code fails.",
                    ),
                    self.pick(
                        "escribe o recupera lo que debía comprobar, o quita la prueba.",
                        "write or restore what it should check, or remove the test.",
                    ),
                )
            }
            Fact::Only(name) => (
                self.pick(
                    format!(
                        "«{name}» está marcada para ejecutarse en exclusiva. Las demás \
                        pruebas de ese archivo no se ejecutan y el resultado parece correcto."
                    ),
                    format!(
                        "\"{name}\" is marked to run alone. The other tests in that file do \
                        not run and the result looks fine."
                    ),
                ),
                self.pick(
                    "quita la marca («only» o la «f» inicial) para que se ejecuten todas.",
                    "remove the mark (\"only\" or the leading \"f\") so that all of them run.",
                ),
            ),
            Fact::ChecksRemoved { name, count, .. } => {
                let checks = self.count(*count, CHECK);
                (
                    self.pick(
                        format!(
                            "«{name}» tiene {checks} menos que antes. Puede seguir saliendo \
                            bien aunque falle lo que se comprobaba ahí."
                        ),
                        format!(
                            "\"{name}\" has {checks} fewer than before. It may still pass \
                            even if what was checked there fails."
                        ),
                    ),
                    self.pick(
                        "comprueba que ya no hacen falta. Si se quitaron porque fallaban, \
                            recupéralas y corrige el código.",
                        "check that they are no longer needed. If they were removed because they \
                            failed, restore them and fix the code.",
                    ),
                )
            }
            Fact::TrivialCheck(name) => (
                self.pick(
                    format!(
                        "«{name}» tiene una comprobación que siempre se cumple. Parece que \
                        prueba algo, pero no puede fallar."
                    ),
                    format!(
                        "\"{name}\" has a check that is always true. It seems to test \
                        something, but it cannot fail."
                    ),
                ),
                self.pick(
                    "compara un resultado real del código con el valor esperado.",
                    "compare a real result of the code with the expected value.",
                ),
            ),
            Fact::CheckNeverFails(name) => (
                self.pick(
                    format!(
                        "«{name}» captura y descarta el error de su propia comprobación. La \
                        prueba sale bien aunque la comprobación falle."
                    ),
                    format!(
                        "\"{name}\" catches and discards the error of its own check. The \
                        test passes even if the check fails."
                    ),
                ),
                self.pick(
                    "saca la comprobación del bloque que captura el error, o deja que el error \
                        llegue a la prueba.",
                    "move the check out of the block that catches the error, or let the error \
                        reach the test.",
                ),
            ),
            Fact::Silenced(what) => (
                self.pick(
                    format!(
                        "Se oculta un aviso de las herramientas de revisión («{what}»). El \
                        problema que señalaba, si existe, sigue ahí."
                    ),
                    format!(
                        "A warning from the checking tools is hidden (\"{what}\"). The \
                        problem it pointed to, if any, is still there."
                    ),
                ),
                self.pick(
                    "corrige lo que señala el aviso. Si no se aplica aquí, deja escrito por qué.",
                    "fix what the warning points to. If it does not apply here, write down why.",
                ),
            ),
            Fact::FileSilenced(what) => (
                self.pick(
                    format!(
                        "Se ocultan los avisos de todo el archivo («{what}»). Tampoco se \
                        verán los problemas que se añadan después."
                    ),
                    format!(
                        "Warnings are hidden for the whole file (\"{what}\"). Problems added \
                        later will not be seen either."
                    ),
                ),
                self.pick(
                    "limita la excepción a la línea y a la regla que la necesitan.",
                    "limit the exception to the line and the rule that need it.",
                ),
            ),
            Fact::SecuritySilenced(what) => (
                self.pick(
                    format!(
                        "Se oculta un aviso de seguridad («{what}»). Si era correcto, el \
                        riesgo queda en el código sin que nadie lo vea."
                    ),
                    format!(
                        "A security warning is hidden (\"{what}\"). If it was right, the \
                        risk stays in the code unseen."
                    ),
                ),
                self.pick(
                    "revisa el riesgo con alguien que conozca esa parte. Si no existe, deja \
                        escrito por qué.",
                    "review the risk with someone who knows that part. If there is none, write \
                        down why.",
                ),
            ),
            Fact::RuleOff { what, .. } => (
                self.pick(
                    format!(
                        "Se desactiva una regla de revisión para el proyecto («{what}»). \
                        Dejará de avisar en todos los archivos a los que se aplica."
                    ),
                    format!(
                        "A checking rule is turned off for the project (\"{what}\"). It will \
                        stop warning in every file it applies to."
                    ),
                ),
                self.pick(
                    "deja la regla activa y pon la excepción solo donde haga falta.",
                    "keep the rule on and add the exception only where it is needed.",
                ),
            ),
            Fact::ErrorIgnored { .. } => (
                self.pick(
                    "Se captura un error y no se hace nada con él. Si algo falla aquí, no \
                        quedará rastro y el programa seguirá como si nada."
                        .to_string(),
                    "An error is caught and nothing is done with it. If something fails here, it \
                        leaves no trace and the program goes on as if nothing had happened."
                        .to_string(),
                ),
                self.pick(
                    "registra el error, devuélvelo o captura solo el caso que se espera, y \
                        explica por qué se puede ignorar.",
                    "log the error, return it or catch only the expected case, and explain why \
                        it can be ignored.",
                ),
            ),
            Fact::StepVoided { what, .. } => (
                self.pick(
                    format!(
                        "Una verificación puede fallar o saltarse sin que se note \
                        («{what}»). El resultado saldrá correcto de todas formas."
                    ),
                    format!(
                        "A verification can fail or be skipped without anyone noticing \
                        (\"{what}\"). The result will look fine anyway."
                    ),
                ),
                self.pick(
                    "quita lo que oculta el fallo y corrige la causa.",
                    "remove what hides the failure and fix its cause.",
                ),
            ),
            Fact::StepRemoved(what) => (
                self.pick(
                    format!(
                        "Se ha quitado un paso de verificación ({what}) y no aparece en \
                        ningún otro archivo cambiado. Lo que detectaba puede pasar sin verse."
                    ),
                    format!(
                        "A verification step ({what}) was removed and does not appear in any \
                        other changed file. What it detected may go unnoticed."
                    ),
                ),
                self.pick(
                    "comprueba que se hace en otro sitio. Si no, recupéralo.",
                    "check that it is done somewhere else. If not, restore it.",
                ),
            ),
            Fact::CoverageLowered { from, to } => (
                match to {
                    Some(to) => self.pick(
                        format!(
                            "El mínimo de código cubierto por pruebas baja de {from} a {to}. \
                            Se podrá añadir código sin probar sin que nada avise."
                        ),
                        format!(
                            "The minimum of code covered by tests drops from {from} to {to}. \
                            Untested code can be added without any warning."
                        ),
                    ),
                    None => self.pick(
                        format!(
                            "Se ha quitado el mínimo de código cubierto por pruebas, que era \
                            {from}. Se podrá añadir código sin probar sin que nada avise."
                        ),
                        format!(
                            "The minimum of code covered by tests, which was {from}, was \
                            removed. Untested code can be added without any warning."
                        ),
                    ),
                },
                self.pick(
                    "recupera el valor anterior y añade las pruebas que faltan.",
                    "restore the previous value and add the missing tests.",
                ),
            ),
        }
    }

    fn off_matters(self) -> &'static str {
        self.pick(
            ". Lo que comprobaba puede fallar sin que nadie se entere.",
            ". What it checked can fail without anyone noticing.",
        )
    }

    fn off_fix(self) -> &'static str {
        self.pick(
            "actívala de nuevo y corrige lo que falle. Si no se puede ejecutar siempre, indica \
                en qué casos y por qué.",
            "turn it on again and fix what fails. If it cannot always run, state in which cases \
                and why.",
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
const CHECK: [&str; 4] = ["comprobación", "comprobaciones", "check", "checks"];
const NOTICE: [&str; 4] = ["aviso", "avisos", "finding", "findings"];

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KiB", bytes >> 10),
        _ => format!("{} MiB", bytes >> 20),
    }
}
