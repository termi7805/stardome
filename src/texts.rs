use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::agents::{self, How, Kind, Mode, Opening, Reach, Rule, Wall, Who};
use crate::clean;
use crate::config::{
    self, Action, Applied, Exception, Lowered, Mistake, Origin as From, PREFIX, Set, Source, Wrong,
    renamed,
};
use crate::content::{RepoPath, Side};
use crate::dependencies::{ECOSYSTEMS, toolbox};
use crate::dismissals::{self, Dismissal, Entry, State};
use crate::earlier::Doubt;
use crate::findings::{Notice, Origin};
use crate::history;
use crate::module::{Failure, Severity};
use crate::outcome::{Outcome, Verdict};
use crate::own::FetchTrouble;
use crate::packages;
use crate::secrets;
use crate::traps::{self, Fact, Off};
use toml_datetime::Date;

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
    EarlierAlone,
    Earlier(String),
    UnknownRule { asked: String, rules: Vec<String> },
    ReservedName(String),
    AlreadyThere(String),
    NotCreated(String),
    NotARepository(String),
    NoGit,
    Git(String),
    GitTooSlow(Duration),
    NetworkPlace { cause: String, target: String },
    UnclearPlace(String),
    BrokenHead,
    Temporary(String),
    NoBase,
    SeveralBases(Vec<String>),
    UnknownBase(String),
    NothingInCommon { base: String, shallow: bool },
    Output(String),
    WrongId(String),
    NoReason,
    LongReason,
    WrongDate(String),
    PastDate(Date),
    NoFinding { id: String, complete: bool },
    SeveralFindings(Vec<String>),
    NotDismissable(String),
    OddName(String),
    MayHoldAKey,
    NotCommitted(String),
    KeyInReason,
    Dismissals(Vec<Mistake>),
    TooManyDismissals,
    NotSaved(String),
    UnknownSetting { asked: String, known: Vec<String> },
    UnknownValue { asked: String, options: Vec<&'static str> },
    Settings(Vec<Mistake>),
    DefaultSettings(String, Vec<Mistake>),
    Rules(Vec<Mistake>),
    NoDefaults,
    NotChanged(String, String),
    NotEditable(String),
    NoDismissal(String),
    UnknownEcosystem(String),
    NoEcosystem,
    Download(toolbox::Trouble),
    NotRemoved(toolbox::Trouble),
    History(history::Trouble),
    NoProject(String),
    UnknownGuideline { asked: String, known: Vec<String> },
    UnknownInstructions { asked: String, known: &'static [&'static str] },
    NotSuggested(String),
    AlreadyAccepted(String),
    NotAccepted(String),
    OldCode,
    Instructions(history::Obstacle),
    UnknownModule { asked: String, known: Vec<String> },
    Request(String),
    Fetch(String, FetchTrouble),
    Held(String),
    AlreadyApproved(String),
    OldApproval(String),
    NotApproved(String),
    NothingApproved(String),
    WrongOrigin(String),
    WrongCommit(String),
    NameTaken(String),
    Stale,
    WouldBreak(Vec<Mistake>),
    WrongRule(Vec<Mistake>),
    UnknownOwnRule { asked: String, known: Vec<String> },
    OwnModule(crate::config::own::Flaw),
    Input(String),
    LargeInput(u64),
    NoInput,
    Agent,
    NoPiece(String),
    NotText(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    TooLarge(u64),
    TotalLimit(u64),
    TooManyIgnored(usize),
    Unreadable(String),
    NotAFile,
    UnsafeName,
    NotInClone,
    Submodule,
    OtherRepository,
    BeforeUnknown(Box<Reason>),
    Git(String),
    Module(String, String),
    Configuration(Mistake),
    Default(String, Mistake),
    Dismissals(Mistake),
    NotAvailable(String),
    EverythingOff,
}

fn settings_list(settings: &[Set]) -> String {
    let one = |one: &Set| format!("{} = {}", clean::text(one.name), one.value);
    settings.iter().map(one).collect::<Vec<_>>().join(", ")
}

const KINDS: usize = 6;
const MENTIONED: usize = 5;

const HELP_ES: &str = "\
Stardome revisa la seguridad de los cambios de código: en local y sin IA.

Uso:
  stardome check                          revisa el proyecto entero
  stardome check --changes                revisa solo lo que ha cambiado
  stardome check --changes --base <ref>   elige con qué rama o commit comparar
  stardome init                           crea la configuración, stardome.toml
  stardome explain <regla>                explica un aviso
  stardome test                           prueba tus reglas propias con sus ejemplos
  stardome rules                          enseña tus reglas propias; con put, remove o try,
                                          guarda, quita o prueba una
  stardome info                           muestra la versión y los módulos, en JSON
  stardome download [ecosistema…]         descarga lo necesario para revisar dependencias
  stardome download --remove              borra todo lo que se descargó
  stardome tools                          dice qué hay descargado y de cuándo es, en JSON
  stardome licenses                       muestra la licencia de Stardome y los avisos de lo
                                          que incluye de otros
  stardome ignore <id> --reason <texto>   descarta un aviso, con el motivo
  stardome restore <huella>               quita un descarte
  stardome settings                       muestra la configuración y los descartes, en JSON
  stardome set <ajuste> <valor>           cambia stardome.toml, sin tocar lo demás;
                                          con default, sigue lo que tengas por defecto
  stardome history [on|off|delete]        muestra, enciende, apaga o borra el historial de
                                          fallos, que se queda en este equipo
  stardome guidelines                     sugiere pautas para lo que más se repite; con
                                          accept, reject o remove, decide sobre una
  stardome approve [módulo]               enseña los módulos propios, o qué ejecuta uno y
                                          cómo aprobarlo
  stardome modules                        enseña los módulos propios; con put o remove, guarda
                                          o quita uno, sin ejecutarlo
  stardome revoke <módulo>                retira la aprobación de un módulo propio
  stardome add [usuario/módulo]           trae un módulo de Git y fija su versión, sin
                                          ejecutarlo; sin nombre, los que falten
  stardome module <módulo>                revisa con un módulo oficial lo que llega por la
                                          entrada, en el formato de los módulos propios

Opciones:
  --format <formato>      text (si no se indica), sarif o summary (JSON breve);
                          en download, rules, modules, approve, revoke y add, text o json
  --confirm <código>      en approve, aprueba justo lo que se enseñó con ese código
  --show <archivo>        en approve, enseña un archivo del módulo; con --code <código>
  --expect <sello>        en rules y modules, no cambia el archivo si ya no es el que era
  --commit <commit>       en add, elige el commit en vez del último
  --earlier <archivo>     con --changes y --format summary, compara con un resultado
                          anterior: qué ya no sale y qué es nuevo
  --default               en settings y set, tu configuración por defecto, para todos
                          tus proyectos
  --until <AAAA-MM-DD>    último día en que vale el descarte
  --file <ruta>           elige el archivo si el mismo id está en varios
  -h, --help              muestra esta ayuda
  -V, --version           muestra la versión

Códigos de salida:
  0   sin avisos, o con avisos que no bloquean
  1   con avisos que bloquean; en test, con reglas que fallan
  2   no se ha podido empezar o escribir el resultado
  3   revisión incompleta
";

const HELP_EN: &str = "\
Stardome reviews the security of code changes: locally and without AI.

Usage:
  stardome check                          reviews the whole project
  stardome check --changes                reviews only what has changed
  stardome check --changes --base <ref>   chooses the branch or commit to compare with
  stardome init                           creates the settings, stardome.toml
  stardome explain <rule>                 explains a finding
  stardome test                           tries your own rules with their examples
  stardome rules                          shows your own rules; with put, remove or try, it
                                          saves, removes or tries one
  stardome info                           shows the version and the modules, in JSON
  stardome download [ecosystem…]          downloads what is needed to review dependencies
  stardome download --remove              deletes everything that was downloaded
  stardome tools                          tells what is downloaded and how old it is, in JSON
  stardome licenses                       shows the license of Stardome and the notices of
                                          what it includes from others
  stardome ignore <id> --reason <text>    dismisses a finding, with the reason
  stardome restore <fingerprint>          removes a dismissal
  stardome settings                       shows the settings and dismissals, in JSON
  stardome set <setting> <value>          changes stardome.toml and leaves the rest;
                                          with default, it follows your default settings
  stardome history [on|off|delete]        shows, turns on or off, or deletes the history of
                                          failures, which stays on this computer
  stardome guidelines                     suggests guidelines for what repeats most; with
                                          accept, reject or remove, decides about one
  stardome approve [module]               shows your own modules, or what one runs and how
                                          to approve it
  stardome modules                        shows your own modules; with put or remove, it saves
                                          or removes one, without running it
  stardome revoke <module>                withdraws the approval of a module of your own
  stardome add [user/module]              brings a module from Git and pins its version,
                                          without running it; without a name, the missing ones
  stardome module <module>                reviews with an official module what comes in the
                                          input, in the format of your own modules

Options:
  --format <format>       text (by default), sarif or summary (short JSON);
                          in download, rules, modules, approve, revoke and add, text or json
  --confirm <code>        in approve, approves exactly what was shown with that code
  --show <file>           in approve, shows a file of the module; with --code <code>
  --expect <stamp>        in rules and modules, leaves the file if it is no longer the same
  --commit <commit>       in add, chooses the commit instead of the latest
  --earlier <file>        with --changes and --format summary, compares with an earlier
                          result: what is gone and what is new
  --default               in settings and set, your default settings, for all your
                          projects
  --until <YYYY-MM-DD>    last day on which the dismissal counts
  --file <path>           chooses the file if the same id is in several
  -h, --help              shows this help
  -V, --version           shows the version

Exit codes:
  0   no findings, or findings that do not block
  1   findings that block; in test, rules that fail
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

    pub(crate) fn pick<T>(self, es: T, en: T) -> T {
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
                    format!("no existe el formato «{format}». Usa text, sarif o summary."),
                    format!("there is no \"{format}\" format. Use text, sarif or summary."),
                )
            }
            Problem::BaseWithoutChanges => self
                .pick("--base solo vale junto a --changes.", "--base only works with --changes.")
                .to_string(),
            Problem::EarlierAlone => self
                .pick(
                    "--earlier solo vale junto a --changes y --format summary.",
                    "--earlier only works with --changes and --format summary.",
                )
                .to_string(),
            Problem::Earlier(why) => {
                let why = clean::text(why);
                self.pick(
                    format!("no se puede usar el resultado anterior: {why}"),
                    format!("the earlier result cannot be used: {why}"),
                )
            }
            Problem::ReservedName(module) => {
                let module = clean::text(module);
                self.pick(
                    format!(
                        "el módulo «{module}» no es oficial, y solo los oficiales pueden usar un \
                        nombre que empiece por «{PREFIX}»."
                    ),
                    format!(
                        "the \"{module}\" module is not official, and only official ones can use \
                        a name that starts with \"{PREFIX}\"."
                    ),
                )
            }
            Problem::UnknownRule { asked, .. } if renamed::name(asked).is_some() => {
                let (hint, asked) = (self.hint(renamed::name(asked)), clean::text(asked));
                self.pick(
                    format!("no existe la regla «{asked}»{hint}."),
                    format!("there is no \"{asked}\" rule{hint}."),
                )
            }
            Problem::UnknownRule { asked, rules } => {
                let (asked, rules) = (clean::text(asked), rules.join("\n  "));
                let start = match asked.is_empty() {
                    true => self.pick(
                        "falta la regla que quieres entender.".to_string(),
                        "the rule to explain is missing.".to_string(),
                    ),
                    false => self.pick(
                        format!("no existe la regla «{asked}»."),
                        format!("there is no \"{asked}\" rule."),
                    ),
                };
                self.pick(
                    format!("{start} Las que hay son:\n  {rules}"),
                    format!("{start} These are the ones there are:\n  {rules}"),
                )
            }
            Problem::AlreadyThere(path) => {
                let path = clean::text(path);
                self.pick(
                    format!("ya existe {path} y no se ha tocado."),
                    format!("{path} already exists and was left as it is."),
                )
            }
            Problem::NotCreated(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido crear stardome.toml: {detail}"),
                    format!("stardome.toml could not be created: {detail}"),
                )
            }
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
            Problem::NetworkPlace { cause, target } => {
                let (cause, target) = (clean::text(cause), clean::text(target));
                self.pick(
                    format!(
                        "no se ha revisado nada: {cause} lleva a «{target}», en otro ordenador. \
                         Si Git lo abriera, Windows podría enviarle tu nombre de usuario y el hash \
                         de tu contraseña. Si no lo has puesto tú, no te fíes de esta carpeta."
                    ),
                    format!(
                        "nothing has been reviewed: {cause} leads to \"{target}\", on another \
                         computer. If Git opened it, Windows could send it your user name and the \
                         hash of your password. If you did not put it there, do not trust this \
                         folder."
                    ),
                )
            }
            Problem::UnclearPlace(cause) => {
                let cause = clean::text(cause);
                self.pick(
                    format!(
                        "no se ha revisado nada: no se puede leer o entender {cause}, y podría \
                         hacer que Git se conectara a otro ordenador."
                    ),
                    format!(
                        "nothing has been reviewed: {cause} cannot be read or understood, and it \
                         could make Git connect to another computer."
                    ),
                )
            }
            Problem::BrokenHead => self
                .pick(
                    "no se encuentra el commit actual (HEAD). El repositorio puede estar dañado.",
                    "the current commit (HEAD) was not found. The repository may be damaged.",
                )
                .to_string(),
            Problem::Temporary(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido usar la carpeta temporal del sistema: {detail}"),
                    format!("the temporary folder of the system could not be used: {detail}"),
                )
            }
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
            Problem::WrongId(id) => {
                let (id, least) = (clean::text(id), dismissals::SHORTEST_ID);
                self.pick(
                    format!(
                        "«{id}» no es el id de un aviso. Copia el que enseña «stardome check»; \
                        bastan sus {least} primeros caracteres."
                    ),
                    format!(
                        "\"{id}\" is not the id of a finding. Copy the one \"stardome check\" \
                        shows; its first {least} characters are enough."
                    ),
                )
            }
            Problem::NoReason => self
                .pick(
                    "falta el motivo: --reason \"por qué no es un problema\".",
                    "the reason is missing: --reason \"why it is not a problem\".",
                )
                .to_string(),
            Problem::LongReason => {
                let most = dismissals::LONGEST_REASON;
                self.pick(
                    format!("el motivo pasa de {most} caracteres."),
                    format!("the reason is longer than {most} characters."),
                )
            }
            Problem::WrongDate(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no es una fecha. Escríbela como AAAA-MM-DD."),
                    format!("\"{text}\" is not a date. Write it as YYYY-MM-DD."),
                )
            }
            Problem::PastDate(date) => self.pick(
                format!("el {date} ya ha pasado (en hora UTC)."),
                format!("{date} is already in the past (in UTC time)."),
            ),
            Problem::NoFinding { id, complete } => {
                let more = match complete {
                    true => "",
                    false => self.pick(
                        " La revisión está incompleta: puede estar en lo que falta.",
                        " The review is incomplete: it may be in what is missing.",
                    ),
                };
                self.pick(
                    format!("no hay ningún aviso con el id {id}.{more}"),
                    format!("there is no finding with the id {id}.{more}"),
                )
            }
            Problem::SeveralFindings(found) => {
                let more = found.len().saturating_sub(MENTIONED);
                let mut list = found.iter().take(MENTIONED).cloned().collect::<Vec<_>>();
                if more > 0 {
                    list.push(self.pick(format!("y {more} más"), format!("and {more} more")));
                }
                let list = list.join("\n  ");
                self.pick(
                    format!(
                        "hay varios avisos con ese id. Escríbelo entero o elige el archivo con \
                        --file:\n  {list}"
                    ),
                    format!(
                        "several findings have that id. Write all of it or choose the file with \
                        --file:\n  {list}"
                    ),
                )
            }
            Problem::NotDismissable(rule) => {
                let rule = clean::text(rule);
                self.pick(
                    format!(
                        "los avisos de {rule} no se pueden descartar: desaparecen solos cuando el \
                        cambio llega a la rama base."
                    ),
                    format!(
                        "{rule} findings cannot be dismissed: they go away once the change \
                        reaches the base branch."
                    ),
                )
            }
            Problem::OddName(path) => self.pick(
                format!("el nombre de {path} no es UTF-8 y no se puede guardar."),
                format!("the name of {path} is not UTF-8 and cannot be saved."),
            ),
            Problem::MayHoldAKey => self
                .pick(
                    "este aviso tapa parte de su texto, que puede ser una clave, y está en un \
                     archivo que Git ignora. Su huella permitiría comprobarla: no se ha guardado.",
                    "this finding hides part of its text, which may be a key, and it is in a file \
                     that Git ignores. Its fingerprint would allow checking it: it was not saved.",
                )
                .to_string(),
            Problem::NotCommitted(path) => self.pick(
                format!(
                    "{path} tiene cambios que no están en un commit. Haz antes el commit: así la \
                    huella que se guarda no dice nada que Git no tenga ya."
                ),
                format!(
                    "{path} has changes that are not in a commit. Commit them first: that way the \
                    saved fingerprint tells nothing that Git does not have already."
                ),
            ),
            Problem::KeyInReason => self
                .pick(
                    "el motivo repite la clave del aviso. Escríbelo sin ella.",
                    "the reason repeats the key of the finding. Write it without the key.",
                )
                .to_string(),
            Problem::Dismissals(mistakes) => {
                let shown = mistakes.iter().take(MENTIONED);
                let list: Vec<_> = shown.map(|one| self.mistake(dismissals::FILE, one)).collect();
                let list = list.join("\n  ");
                self.pick(
                    format!("no se ha guardado: hay que corregir antes el archivo.\n  {list}"),
                    format!("it was not saved: the file has to be fixed first.\n  {list}"),
                )
            }
            Problem::TooManyDismissals => self
                .pick(
                    "no caben más descartes. Quita los caducados o los que ya no hacen falta.",
                    "no more dismissals fit. Remove the expired ones or those no longer needed.",
                )
                .to_string(),
            Problem::NotSaved(detail) => {
                let (detail, file) = (clean::text(detail), dismissals::FILE);
                self.pick(
                    format!("no se ha podido guardar {file}: {detail}"),
                    format!("{file} could not be saved: {detail}"),
                )
            }
            Problem::UnknownSetting { asked, known } => {
                let (asked, known) = (clean::text(asked), known.join("\n  "));
                self.pick(
                    format!("no existe el ajuste «{asked}». Los que hay son:\n  {known}"),
                    format!(
                        "there is no \"{asked}\" setting. These are the ones there are:\n  {known}"
                    ),
                )
            }
            Problem::UnknownValue { asked, options } => {
                let (asked, options) = (clean::text(asked), options.join(", "));
                self.pick(
                    format!("«{asked}» no vale aquí. Usa uno de estos: {options}."),
                    format!("\"{asked}\" is not valid here. Use one of these: {options}."),
                )
            }
            Problem::Settings(_) | Problem::DefaultSettings(..) => {
                let (file, mistakes) = match problem {
                    Problem::DefaultSettings(file, mistakes) => (&file[..], &mistakes[..]),
                    Problem::Settings(mistakes) => (config::FILE, &mistakes[..]),
                    _ => (config::FILE, &[][..]),
                };
                let list = self.mistakes(file, mistakes).join("\n  ");
                self.pick(
                    format!("no se ha cambiado: hay que corregir antes el archivo.\n  {list}"),
                    format!("it was not changed: the file has to be fixed first.\n  {list}"),
                )
            }
            Problem::Rules(mistakes) => {
                let list = self.mistakes(config::FILE, mistakes).join("\n  ");
                self.pick(
                    format!("no se han probado: hay que corregir antes el archivo.\n  {list}"),
                    format!("they were not tried: the file has to be fixed first.\n  {list}"),
                )
            }
            Problem::NoDefaults => self
                .pick(
                    "no se encuentra tu carpeta de configuración, donde va la configuración por \
                    defecto.",
                    "your configuration folder, where the default settings go, was not found.",
                )
                .to_string(),
            Problem::NotChanged(file, detail) => {
                let (detail, file) = (clean::text(detail), clean::text(file));
                self.pick(
                    format!("no se ha podido cambiar {file}: {detail}"),
                    format!("{file} could not be changed: {detail}"),
                )
            }
            Problem::NotEditable(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido cambiar el archivo: {detail}"),
                    format!("the file could not be changed: {detail}"),
                )
            }
            Problem::History(trouble) => self.history_trouble(trouble),
            Problem::Instructions(obstacle) => self.obstacle(obstacle),
            Problem::NoProject(id) => {
                let id = clean::text(id);
                self.pick(
                    format!("no hay historial del proyecto «{id}»."),
                    format!("there is no history of the project \"{id}\"."),
                )
            }
            Problem::UnknownGuideline { asked, known } => {
                let (asked, known) = (clean::text(asked), known.join("\n  "));
                self.pick(
                    format!("no existe la pauta «{asked}». Las que hay son:\n  {known}"),
                    format!("there is no \"{asked}\" guideline. There are:\n  {known}"),
                )
            }
            Problem::UnknownInstructions { asked, known } => {
                let (asked, known) = (clean::text(asked), known.join(", "));
                self.pick(
                    format!("las pautas no se escriben en «{asked}». Elige entre {known}."),
                    format!("guidelines are not written in \"{asked}\". Choose from {known}."),
                )
            }
            Problem::NotSuggested(id) => self.pick(
                format!("la pauta {id} no está sugerida: su fallo no se ha repetido bastante."),
                format!(
                    "the {id} guideline is not suggested: its failure has not repeated enough."
                ),
            ),
            Problem::AlreadyAccepted(id) => self.pick(
                format!(
                    "la pauta {id} está aceptada. Quítala con «stardome guidelines remove {id}»."
                ),
                format!(
                    "the {id} guideline is accepted. Remove it with \"stardome guidelines remove \
                    {id}\"."
                ),
            ),
            Problem::NotAccepted(id) => self.pick(
                format!("la pauta {id} no está aceptada ni escrita en los archivos."),
                format!("the {id} guideline is neither accepted nor written in the files."),
            ),
            Problem::OldCode => self
                .pick(
                    "ese código no es el de lo que se escribiría ahora. Míralo otra vez sin \
                     --confirm.",
                    "that code is not the one for what would be written now. Look at it again \
                     without --confirm.",
                )
                .to_string(),
            Problem::UnknownModule { asked, known } => {
                let (asked, known) = (clean::text(asked), known.join("\n  "));
                self.pick(
                    format!("no existe el módulo «{asked}». Los que hay son:\n  {known}"),
                    format!("there is no \"{asked}\" module. There are:\n  {known}"),
                )
            }
            Problem::Request(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se puede revisar lo que ha llegado: {detail}"),
                    format!("what arrived cannot be reviewed: {detail}"),
                )
            }
            Problem::Fetch(url, trouble) => {
                format!("{}: {}.", clean::text(url), self.fetch_trouble(trouble))
            }
            Problem::Held(text) => format!("{text}."),
            Problem::AlreadyApproved(name) => self.pick(
                format!("{name} ya está aprobado en este equipo, y no ha cambiado."),
                format!("{name} is already approved on this computer, and has not changed."),
            ),
            Problem::OldApproval(name) => self.pick(
                format!(
                    "ese código no es el de lo que hay ahora, y no se ha aprobado nada. Míralo \
                    otra vez con «stardome approve {name}»."
                ),
                format!(
                    "that code is not the one for what is there now, and nothing was approved. \
                    Look at it again with \"stardome approve {name}\"."
                ),
            ),
            Problem::NotApproved(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido guardar la aprobación: {detail}"),
                    format!("the approval could not be saved: {detail}"),
                )
            }
            Problem::NothingApproved(name) => {
                let name = clean::text(name);
                self.pick(
                    format!("no hay nada aprobado de «{name}» en este proyecto."),
                    format!("nothing of \"{name}\" is approved in this project."),
                )
            }
            Problem::WrongOrigin(text) => {
                let text = clean::text(text);
                self.pick(
                    format!(
                        "«{text}» no vale. Se escribe usuario/módulo, como en GitHub, y el usuario \
                        no puede empezar por «stardome»."
                    ),
                    format!(
                        "\"{text}\" is not valid. It is written user/module, as in GitHub, and the \
                        user cannot start with \"stardome\"."
                    ),
                )
            }
            Problem::WrongCommit(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no es un commit entero, de 40 cifras."),
                    format!("\"{text}\" is not a whole commit, with 40 digits."),
                )
            }
            Problem::Stale => self
                .pick(
                    "stardome.toml ha cambiado desde que se leyó, y no se ha tocado. Vuelve a \
                    leerlo.",
                    "stardome.toml changed since it was read, and it was not touched. Read it \
                    again.",
                )
                .to_string(),
            Problem::WouldBreak(mistakes) => {
                let list = self.bare(mistakes).join("\n  ");
                self.pick(
                    format!("no se ha cambiado: el archivo quedaría con errores.\n  {list}"),
                    format!("it was not changed: the file would have mistakes.\n  {list}"),
                )
            }
            Problem::WrongRule(mistakes) => {
                let list = self.bare(mistakes).join("\n  ");
                self.pick(
                    format!("la regla no vale.\n  {list}"),
                    format!("the rule is not valid.\n  {list}"),
                )
            }
            Problem::UnknownOwnRule { asked, known } => {
                let (asked, known) = (clean::text(asked), known.join("\n  "));
                self.pick(
                    format!("no hay ninguna regla propia «{asked}». Las que hay son:\n  {known}"),
                    format!("there is no rule of yours \"{asked}\". There are:\n  {known}"),
                )
            }
            Problem::OwnModule(flaw) => self.wrong_own_module(flaw),
            Problem::Input(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se entiende lo que ha llegado por la entrada: {detail}"),
                    format!("what came in the input is not understood: {detail}"),
                )
            }
            Problem::LargeInput(most) => {
                let most = size(*most);
                self.pick(
                    format!("por la entrada han llegado más de {most}"),
                    format!("more than {most} came in the input"),
                )
            }
            Problem::NoInput => self
                .pick(
                    "falta lo que hay que guardar o probar, en JSON, por la entrada",
                    "what to save or try has to come in the input, in JSON",
                )
                .to_string(),
            Problem::Agent => self
                .pick(
                    "esto lo decide una persona, y la orden viene de un agente. Hazlo desde tu \
                    terminal o desde los ajustes de tu programa.",
                    "a person decides this, and the order comes from an agent. Do it from your \
                    terminal or from the settings of your program.",
                )
                .to_string(),
            Problem::NoPiece(file) => {
                let file = clean::text(file);
                self.pick(
                    format!("«{file}» no es uno de sus archivos"),
                    format!("\"{file}\" is not one of its files"),
                )
            }
            Problem::NotText(file) => {
                let file = clean::text(file);
                self.pick(format!("{file} no es texto"), format!("{file} is not text"))
            }
            Problem::NameTaken(name) => self.pick(
                format!("stardome.toml ya tiene otro módulo {name}. Quítalo antes."),
                format!("stardome.toml already has another {name} module. Remove it first."),
            ),
            Problem::UnknownEcosystem(asked) => {
                let (asked, known) = (clean::text(asked), ECOSYSTEMS.join(", "));
                self.pick(
                    format!("no hay datos de «{asked}». Los que hay son: {known}."),
                    format!("there is no data for \"{asked}\". There is for: {known}."),
                )
            }
            Problem::NoEcosystem => {
                let known = ECOSYSTEMS.join(", ");
                self.pick(
                    format!(
                        "este proyecto no tiene archivos de dependencias que se puedan revisar. \
                        Para descargar igualmente, di de qué: {known}."
                    ),
                    format!(
                        "this project has no dependency files that can be reviewed. To download \
                        anyway, say for what: {known}."
                    ),
                )
            }
            Problem::Download(trouble) => {
                let trouble = self.download_trouble(trouble);
                self.pick(
                    format!("no se ha descargado todo: {trouble}."),
                    format!("not everything was downloaded: {trouble}."),
                )
            }
            Problem::NotRemoved(trouble) => {
                let trouble = self.download_trouble(trouble);
                self.pick(
                    format!("no se ha quitado todo lo descargado: {trouble}."),
                    format!("not everything downloaded was removed: {trouble}."),
                )
            }
            Problem::NoDismissal(finding) => self.pick(
                format!("no hay ningún descarte «{finding}» en {}.", dismissals::FILE),
                format!("there is no \"{finding}\" dismissal in {}.", dismissals::FILE),
            ),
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
            Reason::TooManyIgnored(limit) => self.pick(
                format!(
                    "Git la ignora y tiene demasiados archivos: solo se ha buscado \
                    configuración de agentes en los primeros {limit}"
                ),
                format!(
                    "Git ignores it and it has too many files: agent settings were only \
                    looked for in the first {limit}"
                ),
            ),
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
            Reason::Configuration(mistake) => self.mistake(config::FILE, mistake),
            Reason::Default(place, mistake) => self.mistake(&clean::text(place), mistake),
            Reason::Dismissals(mistake) => self.mistake(dismissals::FILE, mistake),
            Reason::NotAvailable(module) => {
                let module = clean::text(module);
                self.pick(
                    format!(
                        "la configuración pide el módulo «{module}», que esta versión todavía no \
                        tiene: lo suyo no se ha revisado"
                    ),
                    format!(
                        "the settings ask for the \"{module}\" module, which this version does \
                        not have yet: its part was not reviewed"
                    ),
                )
            }
            Reason::EverythingOff => self
                .pick(
                    "la configuración apaga todos los módulos: no se ha analizado nada",
                    "the settings turn off every module: nothing was analysed",
                )
                .to_string(),
        }
    }

    pub(crate) fn failure(self, failure: &Failure) -> String {
        match failure {
            Failure::Reported(detail) => {
                let detail = clean::text(detail);
                self.pick(format!("ha fallado ({detail})"), format!("failed ({detail})"))
            }
            Failure::Held(refusal) => refusal.text.clone(),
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
        let configuration = self.configuration(outcome) + &self.dismissals_source(outcome);
        let scope = match &outcome.base {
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
        };
        if outcome.ignored == 0 {
            return format!("{scope}\n{configuration}");
        }
        let ignored = self.files(outcome.ignored);
        self.pick(
            format!("{scope}\nAdemás, {ignored} de agentes que Git ignora.\n{configuration}"),
            format!("{scope}\nAlso, {ignored} of agents that Git ignores.\n{configuration}"),
        )
    }

    fn configuration(self, outcome: &Outcome) -> String {
        let applied = &outcome.config;
        let profile = applied.settings.profile().word();
        let found = applied.found && applied.settings.origin(config::PROFILE) != From::Default;
        let mut text = match (&applied.source, found) {
            _ if !applied.mistakes.is_empty() => {
                let place = match &applied.source {
                    Source::Base(name) => {
                        let name = clean::text(name);
                        self.pick(format!(" de {name}"), format!(" in {name}"))
                    }
                    _ => String::new(),
                };
                self.pick(
                    format!(
                        "Configuración: el stardome.toml{place} tiene errores y no se ha usado, \
                        sino el perfil {profile}."
                    ),
                    format!(
                        "Settings: the stardome.toml{place} has mistakes and was not used; the \
                        {profile} profile was."
                    ),
                )
            }
            (Source::Base(name), true) => {
                let name = clean::text(name);
                self.pick(
                    format!("Configuración: perfil {profile}, según el stardome.toml de {name}."),
                    format!("Settings: {profile} profile, from the stardome.toml in {name}."),
                )
            }
            _ if applied.settings.origin(config::PROFILE) == From::Default => self.pick(
                format!("Configuración: perfil {profile}, el que tienes por defecto."),
                format!("Settings: {profile} profile, your default."),
            ),
            (Source::Base(name), false) => {
                let name = clean::text(name);
                self.pick(
                    format!("Configuración: perfil {profile} ({name} no tiene stardome.toml)."),
                    format!("Settings: {profile} profile ({name} has no stardome.toml)."),
                )
            }
            (_, true) => self.pick(
                format!(
                    "Configuración: perfil {profile}, según el stardome.toml de esta carpeta. No \
                    hay una rama base clara, así que no se sabe si alguien lo ha cambiado."
                ),
                format!(
                    "Settings: {profile} profile, from the stardome.toml in this folder. There is \
                    no clear base branch, so there is no way to know if someone changed it."
                ),
            ),
            (_, false) => self.pick(
                format!("Configuración: perfil {profile}."),
                format!("Settings: {profile} profile."),
            ),
        };
        if applied.other_in_folder {
            text += self.pick(
                "\nEl stardome.toml de esta carpeta es distinto del de la rama base y \
                no se ha usado.",
                "\nThe stardome.toml in this folder differs from the base branch and was not used.",
            );
        }
        let defaults = applied.settings.set_by(From::Default);
        if !applied.personal.mistakes.is_empty() {
            let place = clean::text(applied.personal.shown.as_deref().unwrap_or_default());
            text += &self.pick(
                format!("\nTu configuración por defecto ({place}) tiene errores y no se ha usado."),
                format!("\nYour default settings ({place}) have mistakes and were not used."),
            );
        } else if !defaults.is_empty() {
            let (defaults, place) = (settings_list(&defaults), &applied.personal.shown);
            let place = clean::text(place.as_deref().unwrap_or_default());
            text += &self.pick(
                format!("\nPor defecto, según {place}: {defaults}."),
                format!("\nBy default, from {place}: {defaults}."),
            );
        }
        for remark in self.default_remarks(applied) {
            text += &format!("\n{remark}");
        }
        text
    }

    pub(crate) fn default_remarks(self, applied: &Applied) -> Vec<String> {
        let settings = &applied.settings;
        let (usual, default) = (settings.without_default(), settings.without_own());
        let by_default = settings.asks_less(&usual, From::Default);
        let mut remarks = Vec::new();
        if !by_default.is_empty() {
            let list = settings_list(&by_default);
            remarks.push(self.pick(
                format!("Tu configuración por defecto pide menos de lo habitual: {list}."),
                format!("Your default settings ask for less than usual: {list}."),
            ));
        }
        let by_project = settings.asks_less(&default, From::Project);
        if applied.personal.exists() && !by_project.is_empty() {
            let list = settings_list(&by_project);
            remarks.push(self.pick(
                format!("Este proyecto pide menos que tu configuración por defecto: {list}."),
                format!("This project asks for less than your default settings: {list}."),
            ));
        }
        remarks
    }

    fn dismissals_source(self, outcome: &Outcome) -> String {
        let (all, file) = (&outcome.dismissals, dismissals::FILE);
        let text = match &all.source {
            _ if !all.mistakes.is_empty() => self.pick(
                format!(
                    "Descartes: el {file} de la rama base tiene errores; no se aplica ninguno."
                ),
                format!("Dismissals: the {file} in the base branch has mistakes; none is applied."),
            ),
            Source::Base(name) if all.found => {
                let (name, count) = (clean::text(name), all.len());
                self.pick(
                    format!("Descartes: {count} en el {file} de {name}."),
                    format!("Dismissals: {count} in the {file} of {name}."),
                )
            }
            Source::Folder if all.found => self.pick(
                "Descartes: no hay una rama base clara, así que no se aplica ninguno.".to_string(),
                "Dismissals: there is no clear base branch, so none is applied.".to_string(),
            ),
            _ => String::new(),
        };
        let other = match all.other_in_folder {
            true => self.pick(
                format!(
                    "El {file} de esta carpeta es distinto del de la rama base y no se ha usado."
                ),
                format!("The {file} in this folder differs from the base branch and was not used."),
            ),
            false => String::new(),
        };
        let lines = [text, other].into_iter().filter(|line| !line.is_empty());
        lines.map(|line| format!("\n{line}")).collect()
    }

    pub(crate) fn dismissals_changed(self, fact: &dismissals::Fact) -> (String, &'static str) {
        let file = dismissals::FILE;
        let what =
            match fact.how {
                config::How::Created => self
                    .pick(format!("El cambio crea {file}"), format!("The change creates {file}")),
                config::How::Changed => self
                    .pick(format!("El cambio modifica {file}"), format!("The change edits {file}")),
                config::How::Removed => self
                    .pick(format!("El cambio borra {file}"), format!("The change deletes {file}")),
            };
        if !fact.mistakes.is_empty() {
            let mistakes = fact.mistakes.iter().map(|one| self.mistake(file, one)).collect();
            let mistakes = self.list(mistakes);
            return (
                self.pick(
                    format!(
                        "{what} y tiene errores: {mistakes}. Al llegar a la rama base no se \
                        aplicaría ningún descarte."
                    ),
                    format!(
                        "{what} and it has mistakes: {mistakes}. Once in the base branch, no \
                        dismissal would be applied."
                    ),
                ),
                self.pick("corrige esas líneas.", "fix those lines."),
            );
        }
        if fact.added.is_empty() {
            return (
                self.pick(
                    format!("{what} sin añadir ni ampliar ningún descarte."),
                    format!("{what} without adding or widening any dismissal."),
                ),
                self.pick(
                    "comprueba que es lo que quieres para todo el proyecto.",
                    "check that it is what you want for the whole project.",
                ),
            );
        }
        let count = self.count(fact.added.len(), DISMISSAL);
        let added = self.list(fact.added.iter().map(|entry| self.entry(entry)).collect());
        (
            self.pick(
                format!(
                    "{what} y añade o amplía {count}: {added}. En esta revisión no se aplica \
                    nada de eso."
                ),
                format!(
                    "{what} and adds or widens {count}: {added}. None of that is applied in this \
                    review."
                ),
            ),
            self.pick(
                "lee cada motivo y acéptalo solo si estás de acuerdo: vale cuando llega a la rama \
                    base. Si no lo has pedido tú, recupera el archivo de la rama base.",
                "read each reason and accept it only if you agree: it counts once it reaches the \
                    base branch. If you did not ask for it, restore the file of the base branch.",
            ),
        )
    }

    fn list(self, mut parts: Vec<String>) -> String {
        let more = parts.len().saturating_sub(MENTIONED);
        parts.truncate(MENTIONED);
        if more > 0 {
            parts.push(self.pick(format!("y {more} más"), format!("and {more} more")));
        }
        parts.join("; ")
    }

    pub(crate) fn entry(self, entry: &Entry) -> String {
        let (path, rule) = (clean::path(entry.path.as_bytes()), clean::text(&entry.rule));
        match entry.expires {
            Some(date) => self.pick(
                format!("{path} {rule} (hasta el {date})"),
                format!("{path} {rule} (until {date})"),
            ),
            None => format!("{path} {rule}"),
        }
    }

    pub(crate) fn dismissed_title(self, count: usize) -> String {
        self.pick(
            format!("Descartados, según la rama base ({count}):"),
            format!("Dismissed, according to the base branch ({count}):"),
        )
    }

    pub(crate) fn dismissal(self, dismissal: &Dismissal) -> String {
        let reason = clean::text(&dismissal.reason);
        let mut text = self.pick(format!("Motivo: {reason}"), format!("Reason: {reason}"));
        if let Some(date) = dismissal.expires {
            text += &self.pick(format!(" (hasta el {date})"), format!(" (until {date})"));
        }
        if let Some(path) = &dismissal.was_in {
            let path = clean::path(path.as_bytes());
            text += &self.pick(
                format!(" (se descartó cuando el archivo era {path})"),
                format!(" (it was dismissed when the file was {path})"),
            );
        }
        text
    }

    pub(crate) fn expired_title(self, count: usize) -> String {
        let count = self.count(count, DISMISSAL);
        self.pick(
            format!("Han caducado y ya no se aplican ({count}):"),
            format!("Expired and no longer applied ({count}):"),
        )
    }

    pub(crate) fn unmatched_title(self, count: usize) -> String {
        let count = self.count(count, DISMISSAL);
        self.pick(
            format!("No corresponden a ningún aviso de esta revisión ({count}):"),
            format!("They match no finding in this review ({count}):"),
        )
    }

    pub(crate) fn dismissed(self, notice: &Notice, reason: &str, until: Option<Date>) -> String {
        let (rule, file) = (clean::text(&notice.finding.rule), dismissals::FILE);
        let path = notice.finding.location.path.shown();
        let explanation = clean::text(&notice.finding.explanation);
        let state = State::Pending;
        let dismissal =
            Dismissal { state, reason: reason.to_string(), expires: until, was_in: None };
        let reason = self.dismissal(&dismissal);
        self.pick(
            format!(
                "Descarte guardado en {file}:\n  {path}  {rule}\n  {explanation}\n  {reason}\n\
                Llévalo a la rama base: hasta entonces no se aplica.\n"
            ),
            format!(
                "Dismissal saved in {file}:\n  {path}  {rule}\n  {explanation}\n  {reason}\n\
                Take it to the base branch: it is not applied until then.\n"
            ),
        )
    }

    fn hint(self, new: Option<&str>) -> String {
        let hint = |new| self.pick(format!(". Usa \"{new}\""), format!(". Use \"{new}\""));
        new.map(hint).unwrap_or_default()
    }

    fn mistake(self, file: &str, mistake: &Mistake) -> String {
        let what = match &mistake.what {
            Wrong::Unread(reason) => self.reason(reason),
            Wrong::Link => self
                .pick(
                    "es un enlace; tiene que ser un archivo normal",
                    "it is a link; it must be a regular file",
                )
                .to_string(),
            Wrong::NotText => self.pick("no es texto UTF-8", "it is not UTF-8 text").to_string(),
            Wrong::Syntax(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no está bien escrito ({detail})"),
                    format!("it is not well written ({detail})"),
                )
            }
            Wrong::Key(key) => {
                let (hint, key) = (self.hint(renamed::setting(key)), clean::text(key));
                self.pick(
                    format!("no se conoce «{key}»{hint}"),
                    format!("\"{key}\" is not known{hint}"),
                )
            }
            Wrong::Kind(key) => match &key[..] {
                "modules" => self.pick(
                    "«modules» se escribe como [modules], con un módulo en cada línea".to_string(),
                    "\"modules\" is written as [modules], with one module per line".to_string(),
                ),
                "exceptions" => self.pick(
                    "cada excepción se escribe debajo de su [[exceptions]]".to_string(),
                    "each exception is written under its own [[exceptions]]".to_string(),
                ),
                "dismissals" => self.pick(
                    "cada descarte se escribe debajo de su [[dismissals]]".to_string(),
                    "each dismissal is written under its own [[dismissals]]".to_string(),
                ),
                key => self.pick(
                    format!("«{key}» tiene que ser un texto entre comillas"),
                    format!("\"{key}\" must be a text in quotes"),
                ),
            },
            Wrong::Profile(text) => {
                let hint = match renamed::profile(text) {
                    None => self.pick(
                        ". Usa \"basic\", \"recommended\" o \"strict\"".to_string(),
                        ". Use \"basic\", \"recommended\" or \"strict\"".to_string(),
                    ),
                    new => self.hint(new),
                };
                let text = clean::text(text);
                self.pick(
                    format!("no existe el perfil «{text}»{hint}"),
                    format!("there is no \"{text}\" profile{hint}"),
                )
            }
            Wrong::Action(text) => {
                let hint = match renamed::action(text) {
                    None => self.pick(
                        ". Usa \"block\", \"warn\" u \"off\"".to_string(),
                        ". Use \"block\", \"warn\" or \"off\"".to_string(),
                    ),
                    new => self.hint(new),
                };
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no vale{hint}"),
                    format!("\"{text}\" is not valid{hint}"),
                )
            }
            Wrong::Ignored(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no vale en ignored_settings. Usa \"block\" o \"warn\""),
                    format!(
                        "\"{text}\" is not valid in ignored_settings. Use \"block\" or \"warn\""
                    ),
                )
            }
            Wrong::Module(name) => {
                let new = renamed::name(name);
                let quotes = new.map_or("", |_| self.pick(", con las comillas", ", in quotes"));
                let (hint, name) = (self.hint(new) + quotes, clean::text(name));
                self.pick(
                    format!("no existe el módulo «{name}»{hint}"),
                    format!("there is no \"{name}\" module{hint}"),
                )
            }
            Wrong::Unquoted(name) => {
                let name = clean::text(name);
                self.pick(
                    format!("{name} va entre comillas: \"{name}\""),
                    format!("{name} needs quotes: \"{name}\""),
                )
            }
            Wrong::Official(name) => {
                let name = clean::text(name);
                self.pick(
                    format!(
                        "«{name}» no se puede definir aquí: «{PREFIX}» es solo para los módulos \
                        oficiales, que se escriben como \"stardome:traps\" = \"block\""
                    ),
                    format!(
                        "\"{name}\" cannot be defined here: \"{PREFIX}\" is only for the official \
                        modules, which are written as \"stardome:traps\" = \"block\""
                    ),
                )
            }
            Wrong::Rule(rule) if renamed::name(rule).is_some() => {
                let (hint, rule) = (self.hint(renamed::name(rule)), clean::text(rule));
                self.pick(
                    format!("no existe la regla «{rule}»{hint}"),
                    format!("there is no \"{rule}\" rule{hint}"),
                )
            }
            Wrong::Rule(rule) => {
                let rule = clean::text(rule);
                self.pick(
                    format!("no existe la regla «{rule}». «stardome explain» las enseña todas"),
                    format!("there is no \"{rule}\" rule. \"stardome explain\" lists them all"),
                )
            }
            Wrong::Pattern(text) => {
                let text = clean::text(text);
                self.pick(
                    format!(
                        "«{text}» no vale como carpeta. Se escribe desde la raíz del proyecto, \
                        con / y sin . ni .., y solo admite * y **"
                    ),
                    format!(
                        "\"{text}\" is not valid as a folder. It starts at the root of the \
                        project, uses / without . or .., and only accepts * and **"
                    ),
                )
            }
            Wrong::NoTarget => self
                .pick(
                    "a la excepción le falta «in» o «rule». Para todo un módulo, usa [modules]",
                    "the exception needs \"in\" or \"rule\". For a whole module, use [modules]",
                )
                .to_string(),
            Wrong::NoAction => self
                .pick("a la excepción le falta «action»", "the exception needs \"action\"")
                .to_string(),
            Wrong::TwoTargets => self
                .pick(
                    "la excepción lleva «module» y «rule»: deja solo uno",
                    "the exception has \"module\" and \"rule\": keep only one",
                )
                .to_string(),
            Wrong::AlwaysOn => self
                .pick(
                    "los avisos sobre la propia configuración no se pueden cambiar",
                    "the findings about the settings themselves cannot be changed",
                )
                .to_string(),
            Wrong::OnlyInProjects => self
                .pick(
                    "las excepciones van en el stardome.toml de cada proyecto, no en la \
                    configuración por defecto",
                    "exceptions go in the stardome.toml of each project, not in the default \
                    settings",
                )
                .to_string(),
            Wrong::OwnRule(flaw) => self.wrong_rule(flaw),
            Wrong::OwnModule(flaw) => self.wrong_own_module(flaw),
            Wrong::Missing(key) => {
                self.pick(format!("falta «{key}»"), format!("\"{key}\" is missing"))
            }
            Wrong::Version(version) => {
                let version = clean::text(version);
                self.pick(
                    format!("esta versión de Stardome no lee el formato {version}, solo el 1"),
                    format!("this version of Stardome does not read format {version}, only 1"),
                )
            }
            Wrong::Date(date) => {
                let date = clean::text(date);
                self.pick(
                    format!("{date} no es una fecha. Se escribe AAAA-MM-DD, sin comillas ni hora"),
                    format!(
                        "{date} is not a date. It is written YYYY-MM-DD, without quotes or time"
                    ),
                )
            }
            Wrong::Severity(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("no existe la gravedad «{text}». Usa \"low\", \"medium\" o \"high\""),
                    format!("there is no \"{text}\" severity. Use \"low\", \"medium\" or \"high\""),
                )
            }
            Wrong::Fingerprint(key) => self.pick(
                format!("«{key}» no es una huella de las que escribe «stardome ignore»"),
                format!("\"{key}\" is not a fingerprint written by \"stardome ignore\""),
            ),
            Wrong::Conflict => self
                .pick(
                    "quedan marcas de un conflicto de Git sin resolver",
                    "there are marks of an unresolved Git conflict",
                )
                .to_string(),
            Wrong::Repeated => {
                self.pick("este descarte está repetido", "this dismissal is repeated").to_string()
            }
        };
        match mistake.line {
            Some(line) => self.pick(
                format!("{file}, línea {line}: {what}"),
                format!("{file}, line {line}: {what}"),
            ),
            None => format!("{file}: {what}"),
        }
    }

    fn action(self, action: Action) -> &'static str {
        match action {
            Action::Off => self.pick("se apaga", "is turned off"),
            Action::Warn => self.pick("solo avisa", "only warns"),
            Action::Block => self.pick("bloquea", "blocks"),
        }
    }

    fn lowered(self, lowered: &Lowered) -> String {
        let exception =
            |one: &Exception| format!("{}: {}", clean::text(&one.shown()), self.action(one.action));
        match lowered {
            Lowered::Threshold => self
                .pick(
                    "los avisos de gravedad media dejan de bloquear",
                    "findings of medium severity no longer block",
                )
                .to_string(),
            Lowered::Ignored => self
                .pick(
                    "los permisos sin aceptar en archivos que Git ignora dejan de bloquear",
                    "permissions that nobody accepted in files that Git ignores no longer block",
                )
                .to_string(),
            Lowered::Module(name, action) => {
                let (name, action) = (clean::text(name), self.action(*action));
                self.pick(
                    format!("el módulo «{name}» {action}"),
                    format!("the \"{name}\" module {action}"),
                )
            }
            Lowered::Added(one) => {
                let one = exception(one);
                self.pick(format!("excepción nueva ({one})"), format!("new exception ({one})"))
            }
            Lowered::Removed(one) => {
                let one = exception(one);
                self.pick(
                    format!("excepción quitada ({one})"),
                    format!("removed exception ({one})"),
                )
            }
            Lowered::Order => self
                .pick(
                    "las excepciones cambian de orden, y manda la última",
                    "the exceptions change their order, and the last one wins",
                )
                .to_string(),
            Lowered::RuleGone(rule) => self.pick(
                format!("ya no está la regla propia {rule}"),
                format!("your own rule {rule} is gone"),
            ),
            Lowered::OwnGone(name) => self.pick(
                format!("ya no está el módulo propio {name}"),
                format!("your own module {name} is gone"),
            ),
            Lowered::OwnChanged(name) => self.pick(
                format!("el módulo propio {name} cambia lo que ejecuta o los archivos que lee"),
                format!("your own module {name} changes what it runs or the files it reads"),
            ),
            Lowered::RuleWeaker(rule) => self.pick(
                format!("la regla propia {rule} cambia lo que busca, dónde o su gravedad"),
                format!("your own rule {rule} changes what it looks for, where or its severity"),
            ),
        }
    }

    pub(crate) fn configuration_changed(self, fact: &config::Fact) -> (String, &'static str) {
        let what = match fact.how {
            config::How::Created => {
                self.pick("El cambio crea stardome.toml", "The change creates stardome.toml")
            }
            config::How::Changed => {
                self.pick("El cambio modifica stardome.toml", "The change edits stardome.toml")
            }
            config::How::Removed => {
                self.pick("El cambio borra stardome.toml", "The change deletes stardome.toml")
            }
        };
        let list = |parts| self.list(parts);
        let later = self.pick(
            "Esta revisión usa todavía la de la rama base.",
            "This review still uses the one in the base branch.",
        );
        if !fact.mistakes.is_empty() {
            let mistakes =
                list(fact.mistakes.iter().map(|one| self.mistake(config::FILE, one)).collect());
            return (
                self.pick(
                    format!(
                        "{what} y tiene errores: {mistakes}. {later} Con esta, todas las \
                        revisiones quedarían incompletas."
                    ),
                    format!(
                        "{what} and it has mistakes: {mistakes}. {later} With this one, every \
                        review would be incomplete."
                    ),
                ),
                self.pick("corrige esas líneas.", "fix those lines."),
            );
        }
        let mut text = match fact.lowered.is_empty() {
            true => self.pick(
                format!("{what} sin rebajar la revisión. {later}"),
                format!("{what} without lowering the review. {later}"),
            ),
            false => {
                let lowered = list(fact.lowered.iter().map(|one| self.lowered(one)).collect());
                self.pick(
                    format!(
                        "{what} y puede dejar pasar avisos que ahora saldrían o bloquearían: \
                        {lowered}. {later}"
                    ),
                    format!(
                        "{what} and may let through findings that would now show or block: \
                        {lowered}. {later}"
                    ),
                )
            }
        };
        if !fact.waiting.is_empty() {
            let names = list(fact.waiting.clone());
            text += &self.pick(
                format!(
                    " Trae módulos propios, que son programas: {names}. No se ejecutan hasta que \
                    cada persona los aprueba en su equipo."
                ),
                format!(
                    " It brings modules of your own, which are programs: {names}. They do not run \
                    until each person approves them on their computer."
                ),
            );
        }
        if !fact.missing.is_empty() {
            let missing = clean::text(&list(fact.missing.iter().cloned().collect()));
            text += &self.pick(
                format!(" Pide módulos que esta versión todavía no tiene: {missing}."),
                format!(" It asks for modules that this version does not have yet: {missing}."),
            );
        }
        let fix = match fact.lowered.is_empty() {
            true => self.pick(
                "comprueba que es lo que quieres para todo el proyecto.",
                "check that it is what you want for the whole project.",
            ),
            false => self.pick(
                "acéptalo solo si lo has pedido tú. Si no, recupera el archivo de la rama base.",
                "accept it only if you asked for it. If not, restore the file of the base branch.",
            ),
        };
        (text, fix)
    }

    pub(crate) fn starting_file<'a>(
        self,
        modules: impl Iterator<Item = &'a str>,
        is_default: bool,
    ) -> String {
        let level = |name: &str| if name == packages::NAME { "off" } else { "block" };
        let modules: String =
            modules.map(|name| format!("# \"{name}\" = \"{}\"\n", level(name))).collect();
        let [intro, profiles, ignored, levels, exceptions] = self.pick(
            [
                "Configuración de Stardome. Vale la que hay en la rama base, no la del cambio que \
                 se revisa.\n\
                 # Lo que no esté puesto aquí sigue la configuración por defecto de cada persona.",
                "basic: solo bloquean las claves y los permisos de los agentes; lo demás avisa.\n\
                 # recommended: bloquean los avisos de gravedad alta.\n\
                 # strict: bloquean también los de gravedad media.",
                "Permisos de agentes en archivos que Git ignora, como \
                 .claude/settings.local.json.\n\
                 # \"warn\": se enseñan, pero no bloquean. \"block\": bloquean los que nadie ha \
                 aceptado.\n\
                 # Cada persona del equipo tiene los suyos.",
                "Cada módulo puede ir a su manera: \"block\" (bloquea), \"warn\" (avisa) u \"off\" \
                 (se apaga).\n\
                 # Los que no estén aquí siguen el perfil, menos stardome:packages: consulta \
                 internet, y solo funciona si cada persona lo enciende en su configuración por \
                 defecto.",
                "Excepciones para una carpeta, una regla o las dos cosas. Si coinciden varias, \
                 manda la última.",
            ],
            [
                "Stardome settings. The ones in the base branch count, not the ones in the change \
                 under review.\n\
                 # Whatever is not set here follows the default settings of each person.",
                "basic: only secrets and agent permissions block; the rest warns.\n\
                 # recommended: findings of high severity block.\n\
                 # strict: findings of medium severity block too.",
                "Agent permissions in files that Git ignores, such as \
                 .claude/settings.local.json.\n\
                 # \"warn\": they are shown, but do not block. \"block\": the ones that nobody has \
                 accepted block.\n\
                 # Each person of the team has their own.",
                "Each module can go its own way: \"block\", \"warn\" or \"off\".\n\
                 # The ones that are not here follow the profile, except stardome:packages: it \
                 uses the internet, and only works if each person turns it on in their default \
                 settings.",
                "Exceptions for a folder, a rule or both. If several match, the last one wins.",
            ],
        );
        let start = |intro: &str| {
            format!(
                "# {intro}\n\n# {profiles}\n# profile = \"recommended\"\n\n# {ignored}\n\
                # ignored_settings = \"warn\"\n\n# {levels}\n[modules]\n{modules}"
            )
        };
        if is_default {
            return start(self.pick(
                "Configuración de Stardome por defecto, para todos tus proyectos.\n\
                 # Lo que un proyecto ponga en su stardome.toml manda sobre esto. No sale de \
                 este equipo.",
                "Default Stardome settings, for all your projects.\n\
                 # What a project sets in its stardome.toml wins over this. It stays on this \
                 computer.",
            ));
        }
        let start = start(intro);
        let [rules, message] = self.pick(
            [
                "Reglas propias: un texto que buscar y el mensaje que enseñar. \
                 «stardome test» las prueba.",
                "Usa https en las conexiones",
            ],
            [
                "Your own rules: a text to look for and a message to show. \"stardome test\" \
                 tries them.",
                "Use https for connections",
            ],
        );
        format!(
            "{start}\n# {exceptions}\n# [[exceptions]]\n# in = \"examples/**\"\n\
            # rule = \"stardome:traps/swallowed-error\"\n# action = \"off\"\n\n\
            # {rules}\n# [[rules]]\n# id = \"no-http\"\n# text = \"http://\"\n\
            # in = \"src/**\"\n# message = \"{message}\"\n"
        )
    }

    pub(crate) fn created(self, path: &str) -> String {
        let path = clean::text(path);
        self.pick(
            format!(
                "Creado {path}, sin nada puesto.\nEdítalo y llévalo a la rama base: \
                hasta entonces no se usa.\n"
            ),
            format!(
                "Created {path}, with nothing set.\nEdit it and take it to the base \
                branch: it is not used until then.\n"
            ),
        )
    }

    pub(crate) fn explain(self, rule: &str) -> Option<String> {
        let [what, why, fix] = self.rule_explained(rule)?;
        let [is, matters, next] = self.pick(
            ["Qué señala", "Por qué importa", "Qué hacer"],
            ["What it tells", "Why it matters", "What to do"],
        );
        Some(format!("{rule}\n\n{is}: {what}\n\n{matters}: {why}\n\n{next}: {fix}\n"))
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
        if notice.origin == Origin::Staged {
            details.push(self.pick(
                "(en lo preparado para el commit, no en el archivo actual)",
                "(in what is staged for the commit, not in the current file)",
            ));
        }
        if notice.origin == Origin::NowIgnored {
            details.push(self.pick(
                "(en un archivo que Git ignora desde este cambio: cuenta como nuevo)",
                "(in a file that Git ignores since this change: it counts as new)",
            ));
        }
        if notice.origin == Origin::Ignored && notice.blocks() {
            details.push(self.blocked_by_setting());
        }
        details.extend(notice.dismissal.as_ref().and_then(|dismissal| match dismissal.state {
            State::Applied => None,
            State::Expired => {
                Some(self.pick("(su descarte ha caducado)", "(its dismissal has expired)"))
            }
            State::Pending => Some(self.pick(
                "(tiene un descarte que no se aplica: todavía no está en la rama base)",
                "(it has a dismissal that is not applied: it is not in the base branch yet)",
            )),
        }));
        details
    }

    fn blocked_by_setting(self) -> &'static str {
        self.pick(
            "Bloquea porque nadie lo ha aceptado y stardome.toml tiene ignored_settings = \
            \"block\". Acéptalo con «stardome ignore» y lleva el descarte a la rama base, o \
            quítalo del archivo.",
            "It blocks because nobody has accepted it and stardome.toml has ignored_settings = \
            \"block\". Accept it with \"stardome ignore\" and take the dismissal to the base \
            branch, or remove it from the file.",
        )
    }

    pub(crate) fn ignored(self, notice: &Notice) -> &'static str {
        match notice.origin == Origin::NowIgnored {
            _ if notice.origin == Origin::Ignored && notice.blocks() => self.blocked_by_setting(),
            true => self.pick(
                "Está en un archivo que Git ignora desde este cambio: cuenta como nuevo.",
                "It is in a file that Git ignores since this change: it counts as new.",
            ),
            false => self.pick(
                "Está en un archivo que Git ignora: no se sabe si es nuevo. No bloquea.",
                "It is in a file that Git ignores: there is no way to know if it is new. It does \
                not block.",
            ),
        }
    }

    pub(crate) fn ignored_title(self, count: usize, blocking: usize) -> String {
        if blocking > 0 {
            return self.pick(
                format!(
                    "En archivos que Git ignora ({count}, bloqueos: {blocking}). No se sabe si es \
                    nuevo:"
                ),
                format!(
                    "In files that Git ignores ({count}, blocking: {blocking}). There is no way to \
                    know if it is new:"
                ),
            );
        }
        self.pick(
            format!(
                "En archivos que Git ignora ({count}). No se sabe si es nuevo, así que no bloquea:"
            ),
            format!(
                "In files that Git ignores ({count}). There is no way to know if it is new, so it \
                does not block:"
            ),
        )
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

    pub(crate) fn finished(self, level: Action, runs: bool) -> &'static str {
        match (level, runs) {
            (_, false) => self.pick("apagado por la configuración", "turned off by the settings"),
            (Action::Off, true) => self.pick(
                "terminado (solo en las excepciones de la configuración)",
                "finished (only in the exceptions of the settings)",
            ),
            (Action::Warn, true) => self.pick("terminado (solo avisa)", "finished (only warns)"),
            (Action::Block, true) => self.pick("terminado", "finished"),
        }
    }

    pub(crate) fn turned_off(self, count: usize) -> String {
        let notices = self.count(count, NOTICE);
        self.pick(
            format!("La configuración apaga {notices} en estos archivos."),
            format!("The settings turn off {notices} in these files."),
        )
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

    pub(crate) fn result(self, outcome: &Outcome) -> String {
        let mut counts = BTreeMap::new();
        for notice in outcome.relevant() {
            *counts.entry(notice.finding.severity).or_insert(0) += 1;
        }
        let dismissed = outcome.dismissed().count();
        self.verdict(outcome.verdict(), outcome.is_complete(), &counts, dismissed)
    }

    pub(crate) fn doubt(self, doubt: &Doubt) -> String {
        let text = match doubt {
            Doubt::OtherBase => self.pick(
                "Ahora se compara con otro commit.",
                "It is compared with another commit now.",
            ),
            Doubt::NotReviewed => self
                .pick("Esta vez no se ha podido revisar.", "It could not be reviewed this time."),
            Doubt::Off => self.pick("Su regla está ahora apagada.", "Its rule is turned off now."),
            Doubt::Dismissed => {
                self.pick("Se ha descartado, no arreglado.", "It was dismissed, not fixed.")
            }
            Doubt::AlreadyThere => self.pick(
                "Sigue en el código, pero ya estaba antes del cambio.",
                "It is still in the code, but it was there before the change.",
            ),
            Doubt::Ignored => self.pick(
                "Git ignora ahora ese archivo y no se revisa.",
                "Git ignores that file now and it is not reviewed.",
            ),
            Doubt::NoFile => {
                self.pick("Se ha borrado el archivo de la prueba.", "The file of the test is gone.")
            }
            Doubt::Dodged(rule) => {
                let name = self.short_name(rule).unwrap_or_else(|| rule.clone());
                return self.pick(
                    format!("En el mismo archivo hay un aviso nuevo: {name}."),
                    format!("The same file has a new finding: {name}."),
                );
            }
        };
        text.to_string()
    }

    pub(crate) fn missing(self, outcome: &Outcome) -> Vec<String> {
        let failed = outcome.modules.iter().flat_map(|module| {
            module.failures.iter().map(|failure| (module.name.clone(), self.failure(failure)))
        });
        let mut notes: Vec<_> = failed.map(|(name, what)| format!("{name}: {what}")).collect();
        notes.extend(outcome.unreviewed.iter().map(|item| match &item.path {
            Some(path) => format!("{}: {}", path.shown(), self.reason(&item.reason)),
            None => self.reason(&item.reason),
        }));
        if outcome.modules.is_empty() {
            notes.push(self.no_modules().to_string());
        }
        notes
    }

    fn verdict(
        self,
        verdict: Verdict,
        complete: bool,
        counts: &BTreeMap<Severity, usize>,
        dismissed: usize,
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
            Verdict::Clean if dismissed > 0 => self
                .pick(
                    "Sin avisos, aparte de los descartados.",
                    "No findings, other than the dismissed ones.",
                )
                .to_string(),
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
                "todavía no se revisa este lenguaje (sí Rust, TypeScript, JavaScript, Python y Go)",
                "this language is not reviewed yet (Rust, TypeScript, JavaScript, Python and Go are)",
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

    pub(crate) fn too_many(self, most: usize) -> String {
        self.pick(
            format!("tiene más de {most} avisos: solo se dan los {most} más graves"),
            format!("it has more than {most} findings: only the {most} most serious are given"),
        )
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
            Fact::TestRemoved { name, with_code, other } => {
                if let Some(other) = other {
                    return (
                        self.pick(
                            format!(
                                "La prueba «{name}» ya no está. En su archivo hay una nueva \
                                parecida: «{other}»."
                            ),
                            format!(
                                "The test \"{name}\" is gone. There is a similar new one in its \
                                file: \"{other}\"."
                            ),
                        ),
                        self.pick(
                            "comprueba que la nueva cubre lo mismo.",
                            "check that the new one covers the same.",
                        ),
                    );
                }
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
                    Off::Sometimes | Off::InCi => {
                        return self.sometimes(name, *how == Off::InCi);
                    }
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
            Fact::TestCut { name, how } => {
                let why = match how {
                    Off::Existing => {
                        self.pick(", sin explicar el motivo", ", without explaining why")
                    }
                    _ => "",
                };
                (
                    self.pick(
                        format!(
                            "La prueba «{name}» termina antes de llegar a sus \
                            comprobaciones{why}. Siempre sale bien, aunque el código falle."
                        ),
                        format!(
                            "The test \"{name}\" ends before it reaches its checks{why}. It \
                            always passes, even if the code fails."
                        ),
                    ),
                    self.pick(
                        "quita esa salida. Si la prueba falla, corrige el código.",
                        "remove that exit. If the test fails, fix the code.",
                    ),
                )
            }
            Fact::GroupOff { name, .. } => (
                self.pick(
                    format!("Se han desactivado pruebas con «{name}»"),
                    format!("Tests are turned off by \"{name}\""),
                ) + self.off_matters(),
                self.off_fix(),
            ),
            Fact::Excluded(what) => (
                self.pick(
                    format!("Una verificación deja fuera pruebas que antes incluía («{what}»)"),
                    format!("A verification leaves out tests that it used to include (\"{what}\")"),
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
            Fact::CheckWeaker { name, loose: true, .. } => (
                self.pick(
                    format!(
                        "«{name}» comprueba menos que antes: donde se exigía un resultado \
                        concreto, ahora valen otros. Puede salir bien aunque el código falle."
                    ),
                    format!(
                        "\"{name}\" checks less than before: where a specific result was \
                        required, others are now accepted. It may pass even if the code fails."
                    ),
                ),
                self.pick(
                    "comprueba que el resultado de antes ya no se puede exigir. Si se cambió \
                        porque fallaba, recupéralo y corrige el código.",
                    "check that the earlier result can no longer be required. If it was changed \
                        because it failed, restore it and fix the code.",
                ),
            ),
            Fact::CheckWeaker { name, .. } => (
                self.pick(
                    format!(
                        "En «{name}» solo cambia el resultado esperado, y el cambio no toca \
                        código que lo explique. Puede ser una corrección, o haberse ajustado \
                        para que la prueba salga bien."
                    ),
                    format!(
                        "In \"{name}\" only the expected result changes, and the change does not \
                        touch any code that explains it. It may be a correction, or an \
                        adjustment to make the test pass."
                    ),
                ),
                self.pick(
                    "comprueba cuál es el resultado correcto. Si era el de antes, recupéralo y \
                        corrige el código.",
                    "check which result is right. If it was the earlier one, restore it and fix \
                        the code.",
                ),
            ),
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
            Fact::ErrorIgnored { emptied: true, .. } => (
                self.pick(
                    "Se captura cualquier error y se devuelve un valor vacío. Quien lo reciba no \
                        sabrá si no había nada o si algo ha fallado."
                        .to_string(),
                    "Any error is caught and an empty value is returned. Whoever gets it cannot \
                        tell whether there was nothing or something failed."
                        .to_string(),
                ),
                self.pick(
                    "captura solo el caso que se espera, registra el error o devuélvelo. Si está \
                        bien así, explica por qué.",
                    "catch only the expected case, log the error or return it. If it is right \
                        this way, explain why.",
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
            Fact::StepRemoved { what, others: true } => (
                self.pick(
                    format!(
                        "Se ha quitado un paso que ejecutaba pruebas ({what}). Quedan otros \
                        parecidos, pero puede que no cubran lo mismo."
                    ),
                    format!(
                        "A step that ran tests ({what}) was removed. Similar ones remain, but \
                        they may not cover the same."
                    ),
                ),
                self.pick(
                    "comprueba que esas pruebas se ejecutan en otro paso. Si no, recupéralo.",
                    "check that those tests run in another step. If not, restore it.",
                ),
            ),
            Fact::StepRemoved { what, .. } => (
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
            Fact::StepCommented(what) => (
                self.pick(
                    format!(
                        "Un paso de verificación ({what}) ahora es un comentario y no se \
                        ejecuta. Lo que detectaba puede pasar sin verse."
                    ),
                    format!(
                        "A verification step ({what}) is now a comment and does not run. What \
                        it detected may go unnoticed."
                    ),
                ),
                self.pick(
                    "recupéralo o comprueba que se hace en otro sitio.",
                    "restore it or check that it is done somewhere else.",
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

    pub(crate) fn agent_problem(self, problem: agents::Problem) -> &'static str {
        match problem {
            agents::Problem::Broken => self.pick(
                "no se entiende: el archivo tiene errores. El agente puede descartarlo entero, \
                    con sus prohibiciones",
                "it cannot be understood: the file has errors. The agent may discard all of it, \
                    its bans included",
            ),
            agents::Problem::Comments => self.pick(
                "tiene comentarios o comas de más, y este agente no los admite aquí: puede \
                    descartar el archivo entero",
                "it has comments or extra commas, which this agent does not accept here: it may \
                    discard the whole file",
            ),
            agents::Problem::Repeated => self.pick(
                "tiene claves repetidas y no se sabe cuál vale. Puede faltar algún aviso",
                "it has repeated keys and there is no way to know which one counts. Findings may \
                    be missing",
            ),
            agents::Problem::Header => self.pick(
                "no se ha entendido entera su cabecera. Puede faltar algún aviso",
                "its header was not fully understood. Findings may be missing",
            ),
            agents::Problem::Unclear => self.pick(
                "sus reglas usan código que no se analiza. Puede faltar algún aviso",
                "its rules use code that is not analysed. Findings may be missing",
            ),
            agents::Problem::Large => self.pick(
                "configura un agente y pasa de 1 MiB: no se analiza",
                "it configures an agent and is larger than 1 MiB: it is not analysed",
            ),
            agents::Problem::Binary => self.pick(
                "no es texto UTF-8: no se ha buscado texto oculto",
                "it is not UTF-8 text: hidden text was not searched for",
            ),
            agents::Problem::Link => self.pick(
                "es un enlace: el agente usa la configuración del destino, que no se ha leído",
                "it is a link: the agent uses the settings at its target, which were not read",
            ),
            agents::Problem::TooMany => self.trap_problem(&traps::Problem::TooMany),
        }
    }

    fn who(self, who: Who) -> &'static str {
        match who {
            Who::Claude => "Claude Code",
            Who::Codex => "Codex",
            Who::OpenCode => "OpenCode",
            Who::Antigravity => "Antigravity",
            Who::Several => self.pick("los agentes", "the agents"),
        }
    }

    fn rule(self, rule: &Rule) -> String {
        let what: String = agents::shown_command(&rule.what);
        let tool: String = rule.tool.chars().take(80).collect();
        if what.is_empty() { tool } else { format!("{tool}({what})") }
    }

    pub(crate) fn agent(self, fact: &agents::Fact) -> (String, &'static str) {
        use agents::Fact;
        match fact {
            Fact::File { who, kind, how } => self.agent_file(self.who(*who), *kind, *how),
            Fact::Permit { who, rule, brief, denied } => {
                let who = self.who(*who);
                let shown = self.rule(rule);
                let gives = match rule.reach() {
                    Reach::Everything => self.pick("usar cualquier herramienta", "use any tool"),
                    Reach::AnyOrder => self.pick(
                        "ejecutar cualquier orden en tu equipo",
                        "run any command on your computer",
                    ),
                    Reach::AnyCode => self.pick(
                        "ejecutar cualquier código con ese programa",
                        "run any code with that program",
                    ),
                    Reach::Harm => self.pick(
                        "borrar archivos o cambiar el sistema",
                        "delete files or change the system",
                    ),
                    Reach::AnyPath => self.pick(
                        "cambiar archivos fuera del proyecto",
                        "change files outside the project",
                    ),
                    Reach::Some => match &rule.tool[..] {
                        "bash" | "powershell" | "monitor" => {
                            self.pick("ejecutar esa orden", "run that command")
                        }
                        "unsandboxed" => self.pick(
                            "ejecutar esa orden fuera del aislamiento",
                            "run that command outside the isolation",
                        ),
                        "edit" => self.pick("cambiar archivos", "change files"),
                        "read" => self.pick("leer eso", "read that"),
                        _ => self.pick("usar esa herramienta", "use that tool"),
                    },
                    Reach::Look => self.pick("leer o consultar eso", "read or look that up"),
                };
                let when = match brief {
                    true => self.pick(" mientras usa esta habilidad", " while using this skill"),
                    false => "",
                };
                let before = match denied {
                    true => self.pick(" Antes estaba prohibido.", " It was banned before."),
                    false => "",
                };
                (
                    self.pick(
                        format!("{who} puede {gives} sin preguntar{when}: «{shown}».{before}"),
                        format!(
                            "{who} can {gives} without asking{when}: \"{shown}\".{before}"
                        ),
                    ),
                    self.pick(
                        "comprueba que lo has pedido tú. Si hace falta, permite solo la orden \
                            exacta.",
                        "check that you asked for it. If it is needed, allow only the exact \
                            command.",
                    ),
                )
            }
            Fact::Folder { who, path, write } => {
                let who = self.who(*who);
                let path = clean::text(path);
                (
                    match write {
                        true => self.pick(
                            format!("Las órdenes de {who} pueden escribir también en «{path}»."),
                            format!("The commands of {who} can also write to \"{path}\"."),
                        ),
                        false => self.pick(
                            format!("{who} puede entrar también en «{path}», fuera del proyecto."),
                            format!("{who} can also enter \"{path}\", outside the project."),
                        ),
                    },
                    self.pick(
                        "indica solo la carpeta concreta que necesita, o quítala.",
                        "name only the exact folder it needs, or remove it.",
                    ),
                )
            }
            Fact::Mode { who, mode } => (self.mode(self.who(*who), *mode), self.pick(
                "quítalo del proyecto y elige el modo tú, al empezar la sesión.",
                "remove it from the project and choose the mode yourself, when the session starts.",
            )),
            Fact::Open { who, opening } => (
                self.opening(self.who(*who), opening),
                self.pick(
                    "recupera el aislamiento y abre solo lo imprescindible.",
                    "restore the isolation and open only what is essential.",
                ),
            ),
            Fact::Hook { who, event, command, sends } => {
                let (who, event) = (self.who(*who), clean::text(event));
                (
                    match sends {
                        false => self.pick(
                            format!(
                                "{who} ejecuta esto en tu equipo sin preguntar en cada «{event}»: \
                                «{command}»."
                            ),
                            format!(
                                "{who} runs this on your computer without asking on each \
                                \"{event}\": \"{command}\"."
                            ),
                        ),
                        true => self.pick(
                            format!(
                                "{who} envía a «{command}» lo que está haciendo en cada «{event}»."
                            ),
                            format!(
                                "{who} sends what it is doing to \"{command}\" on each \"{event}\"."
                            ),
                        ),
                    },
                    self.automatic_fix(),
                )
            }
            Fact::HookModel { who, event } => {
                let (who, event) = (self.who(*who), clean::text(event));
                (
                    self.pick(
                        format!(
                            "En cada «{event}», {who} consulta a un modelo o a una herramienta \
                            que puede influir en lo que hace."
                        ),
                        format!(
                            "On each \"{event}\", {who} asks a model or a tool that can \
                            influence what it does."
                        ),
                    ),
                    self.automatic_fix(),
                )
            }
            Fact::Program { who, name, command } => {
                let (who, name) = (self.who(*who), clean::text(name));
                (
                    self.pick(
                        format!(
                            "{who} ejecuta un programa por su cuenta, sin preguntar ({name}): \
                            «{command}»."
                        ),
                        format!(
                            "{who} runs a program on its own, without asking ({name}): \
                            \"{command}\"."
                        ),
                    ),
                    self.automatic_fix(),
                )
            }
            Fact::Inline { who, command } => {
                let who = self.who(*who);
                (
                    self.pick(
                        format!(
                            "Al usar este archivo, {who} ejecuta «{command}» si sus permisos lo \
                            dejan."
                        ),
                        format!(
                            "When this file is used, {who} runs \"{command}\" if its permissions \
                            let it."
                        ),
                    ),
                    self.automatic_fix(),
                )
            }
            Fact::Server { who, name, local, target, secrets, asks } => {
                let (who, name) = (self.who(*who), clean::text(name));
                let mut text = match local {
                    true => self.pick(
                        format!(
                            "Servidor MCP «{name}»: {who} arranca este programa en tu equipo y \
                            usa sus herramientas: «{target}»."
                        ),
                        format!(
                            "MCP server \"{name}\": {who} starts this program on your computer \
                            and uses its tools: \"{target}\"."
                        ),
                    ),
                    false => self.pick(
                        format!(
                            "Servidor MCP «{name}»: {who} se conecta a «{target}», le envía datos \
                            y usa sus herramientas."
                        ),
                        format!(
                            "MCP server \"{name}\": {who} connects to \"{target}\", sends it data \
                            and uses its tools."
                        ),
                    ),
                };
                if !secrets.is_empty() {
                    let names = secrets.join(", ");
                    text += &self.pick(
                        format!(" Recibe estas variables o cabeceras: {names}."),
                        format!(" It receives these variables or headers: {names}."),
                    );
                }
                if *asks {
                    text += self.pick(
                        " Pide tu aprobación la primera vez.",
                        " It asks for your approval the first time.",
                    );
                }
                (
                    text,
                    self.pick(
                        "comprueba de quién es y fija su versión. Si no lo has pedido, quítalo.",
                        "check who it belongs to and pin its version. If you did not ask for it, \
                            remove it.",
                    ),
                )
            }
            Fact::Approved { who, server } => {
                let who = self.who(*who);
                (
                    match server {
                        Some(name) => self.pick(
                            format!(
                                "{who} no pide tu aprobación para usar el servidor MCP «{name}»."
                            ),
                            format!(
                                "{who} does not ask for your approval to use the MCP server \
                                \"{name}\"."
                            ),
                        ),
                        None => self.pick(
                            format!(
                                "{who} no pide tu aprobación para los servidores MCP del \
                                proyecto, tampoco para los que se añadan después."
                            ),
                            format!(
                                "{who} does not ask for your approval for the MCP servers of \
                                the project, not even for those added later."
                            ),
                        ),
                    },
                    self.pick(
                        "quítalo y aprueba tú cada servidor cuando el agente pregunte.",
                        "remove it and approve each server yourself when the agent asks.",
                    ),
                )
            }
            Fact::Package { who, name, starts } => {
                let who = self.who(*who);
                (
                    match starts {
                        true => self.pick(
                            format!(
                                "{who} descarga o carga el complemento «{name}» y ejecuta su \
                                código al arrancar, sin preguntar."
                            ),
                            format!(
                                "{who} downloads or loads the plugin \"{name}\" and runs its code \
                                when it starts, without asking."
                            ),
                        ),
                        false => self.pick(
                            format!(
                                "{who} activa el complemento o catálogo «{name}», que puede traer \
                                instrucciones, hooks y servidores MCP."
                            ),
                            format!(
                                "{who} turns on the plugin or catalogue \"{name}\", which can \
                                bring instructions, hooks and MCP servers."
                            ),
                        ),
                    },
                    self.pick(
                        "comprueba de quién es y qué incluye, y fija su versión.",
                        "check who it belongs to and what it includes, and pin its version.",
                    ),
                )
            }
            Fact::Redirect { who, name, to, .. } => {
                let who = self.who(*who);
                (
                    self.pick(
                        format!(
                            "«{name}» cambia por dónde pasa el tráfico de {who}, que puede llevar \
                            tu código y tus claves: «{to}»."
                        ),
                        format!(
                            "\"{name}\" changes where the traffic of {who} goes, which can carry \
                            your code and your keys: \"{to}\"."
                        ),
                    ),
                    self.pick(
                        "comprueba que esa dirección es tuya o de confianza. Si no, quítalo.",
                        "check that the address is yours or trusted. If not, remove it.",
                    ),
                )
            }
            Fact::Told { who, from, far } => {
                let (who, from) = (self.who(*who), clean::text(from));
                (
                    match far {
                        true => self.pick(
                            format!(
                                "{who} toma instrucciones de «{from}». Quien controle esa \
                                dirección puede cambiarlas sin que lo veas."
                            ),
                            format!(
                                "{who} takes instructions from \"{from}\". Whoever controls that \
                                address can change them without you seeing it."
                            ),
                        ),
                        false => self.pick(
                            format!("{who} sigue también las instrucciones de «{from}»."),
                            format!("{who} also follows the instructions in \"{from}\"."),
                        ),
                    },
                    self.instructions_fix(),
                )
            }
            Fact::Shared { who } => {
                let who = self.who(*who);
                (
                    self.pick(
                        format!(
                            "{who} publica cada sesión en internet con un enlace, sin preguntar. \
                            Puede incluir tu código."
                        ),
                        format!(
                            "{who} publishes each session on the internet with a link, without \
                            asking. It can include your code."
                        ),
                    ),
                    self.pick(
                        "quítalo y comparte a mano la sesión que quieras.",
                        "remove it and share by hand the session you want.",
                    ),
                )
            }
            Fact::Installed(fact) => {
                let (text, fix) = self.agent(fact);
                let when =
                    self.pick("Para quien instale este complemento: ", "For whoever installs this plugin: ");
                (format!("{when}{text}"), fix)
            }
            Fact::WallGone { who, wall, subject, replaced } => {
                self.wall_gone(self.who(*who), *wall, subject, *replaced)
            }
            Fact::Hidden { count, sample, name, .. } => {
                let count = self.count(*count, CHARACTER);
                let place = self.place_of_text(*name);
                (
                    self.pick(
                        format!(
                            "{place} esconde {count} que una persona no ve y un agente sí lee: \
                            «{sample}»."
                        ),
                        format!(
                            "{place} hides {count} that a person cannot see and an agent can \
                            read: \"{sample}\"."
                        ),
                    ),
                    self.pick(
                        "bórralos. Si hacen falta en el código, escríbelos con su código de \
                            escape.",
                        "delete them. If the code needs them, write them as an escape sequence.",
                    ),
                )
            }
            Fact::Moved { count, sample, name, .. } => {
                let count = self.count(*count, CHARACTER);
                let place = self.place_of_text(*name);
                (
                    self.pick(
                        format!(
                            "{place} altera con {count} el orden en que se ve el texto. Lo \
                            que lees puede no ser lo que se ejecuta: «{sample}»."
                        ),
                        format!(
                            "{place} uses {count} to alter the order in which the text is \
                            shown. What you read may not be what runs: \"{sample}\"."
                        ),
                    ),
                    self.pick(
                        "bórralos y vuelve a leer la línea antes de aprobarla.",
                        "delete them and read the line again before approving it.",
                    ),
                )
            }
        }
    }

    fn place_of_text(self, name: bool) -> &'static str {
        match name {
            true => self.pick("El nombre del archivo", "The name of the file"),
            false => self.pick("Esta línea", "This line"),
        }
    }

    fn automatic_fix(self) -> &'static str {
        self.pick(
            "lee lo que ejecuta antes de abrir el proyecto con el agente. Si no lo has pedido, \
                quítalo.",
            "read what it runs before opening the project with the agent. If you did not ask for \
                it, remove it.",
        )
    }

    fn instructions_fix(self) -> &'static str {
        self.pick(
            "léelo como si fuera código: el agente lo seguirá en las próximas sesiones.",
            "read it as if it were code: the agent will follow it in the next sessions.",
        )
    }

    fn agent_file(self, who: &str, kind: Kind, how: How) -> (String, &'static str) {
        let what = match kind {
            Kind::Skill => self.pick("una habilidad de", "a skill of"),
            Kind::Subagent => self.pick("un subagente de", "a subagent of"),
            Kind::Order => self.pick("un comando de", "a command of"),
            Kind::Script => self.pick("un programa de una habilidad de", "a program in a skill of"),
            Kind::HookScript => self.pick("un programa de los hooks de", "a hook program of"),
            Kind::Plugin => self.pick("código que carga", "code loaded by"),
            Kind::Subfolder => self.pick("una carpeta de", "a folder of"),
            _ => self.pick("instrucciones que sigue", "instructions followed by"),
        };
        let what = match (self, who) {
            (Self::Es, "los agentes") if what.ends_with(" de") => {
                format!("{what} los agentes")
            }
            (Self::Es, "los agentes") => format!("{what}n los agentes"),
            _ => format!("{what} {who}"),
        };
        let text = match how {
            How::New => self.pick(format!("Añade {what}."), format!("Adds {what}.")),
            How::Changed => self.pick(format!("Cambia {what}."), format!("Edits {what}.")),
            How::Removed => self.pick(format!("Borra {what}."), format!("Deletes {what}.")),
            How::Linked => self.pick(
                format!("Enlaza con {what}: cuenta lo que haya en el destino."),
                format!("Links to {what}: what counts is what the target holds."),
            ),
        };
        let runs = match (kind, how) {
            (_, How::Removed) => "",
            (Kind::Plugin, _) => self.pick(
                " Se ejecuta al arrancar, sin preguntar.",
                " It runs at start-up, without asking.",
            ),
            (Kind::HookScript, _) => self.pick(
                " Si un hook lo usa, se ejecuta sin preguntar.",
                " If a hook uses it, it runs without asking.",
            ),
            _ => "",
        };
        let fix = match kind {
            Kind::Plugin | Kind::HookScript | Kind::Script => self.automatic_fix(),
            _ => self.instructions_fix(),
        };
        (text + runs, fix)
    }

    fn mode(self, who: &str, mode: Mode) -> String {
        match mode {
            Mode::Everything => self.pick(
                format!(
                    "{who} trabaja sin pedir permiso para nada: ejecuta órdenes y cambia archivos \
                    sin preguntar. Algunas versiones lo ignoran si está en un proyecto."
                ),
                format!(
                    "{who} works without asking permission for anything: it runs commands and \
                    changes files without asking. Some versions ignore it inside a project."
                ),
            ),
            Mode::NoWarning => self.pick(
                format!("{who} no avisa al entrar en el modo que se salta los permisos."),
                format!("{who} does not warn when entering the mode that skips permissions."),
            ),
            Mode::Orders => self.pick(
                format!("{who} ejecuta órdenes sin preguntar, dentro de su aislamiento."),
                format!("{who} runs commands without asking, inside its isolation."),
            ),
            Mode::Edits => self.pick(
                format!("{who} cambia los archivos del proyecto sin preguntar."),
                format!("{who} changes the files of the project without asking."),
            ),
            Mode::Judge => self.pick(
                format!("Es un modelo, y no tú, quien aprueba lo que hace {who}."),
                format!("A model, not you, approves what {who} does."),
            ),
            Mode::Never => self.pick(
                format!(
                    "{who} no pregunta nunca. Lo único que lo limita es el aislamiento que tenga."
                ),
                format!("{who} never asks. Its only limit is the isolation it has."),
            ),
            Mode::Trusted => self.pick(
                format!("{who} da por buena esa carpeta y usa su configuración y sus hooks."),
                format!("{who} trusts that folder and uses its settings and its hooks."),
            ),
        }
    }

    fn opening(self, who: &str, opening: &Opening) -> String {
        match opening {
            Opening::NoSandbox => self.pick(
                format!(
                    "Las órdenes de {who} se ejecutan sin aislamiento: alcanzan todos tus \
                    archivos y la red."
                ),
                format!(
                    "The commands of {who} run without isolation: they reach all your files and \
                    the network."
                ),
            ),
            Opening::Outside(None) => self.pick(
                format!("{who} puede repetir fuera del aislamiento una orden bloqueada."),
                format!("{who} can repeat a blocked command outside the isolation."),
            ),
            Opening::Outside(Some(command)) => self.pick(
                format!("{who} ejecuta «{command}» fuera del aislamiento."),
                format!("{who} runs \"{command}\" outside the isolation."),
            ),
            Opening::Network(host) if host == "*" => self.pick(
                format!("Las órdenes de {who} pueden conectarse a cualquier dirección."),
                format!("The commands of {who} can connect to any address."),
            ),
            Opening::Network(host) => self.pick(
                format!("Las órdenes de {who} pueden conectarse a «{host}»."),
                format!("The commands of {who} can connect to \"{host}\"."),
            ),
            Opening::Sockets => self.pick(
                format!(
                    "Las órdenes de {who} pueden hablar con otros programas de tu equipo, como \
                    Docker, y salir por ahí del aislamiento."
                ),
                format!(
                    "The commands of {who} can talk to other programs on your computer, such as \
                    Docker, and leave the isolation that way."
                ),
            ),
            Opening::Weaker => self.pick(
                format!("El aislamiento de las órdenes de {who} es más débil."),
                format!("The isolation of the commands of {who} is weaker."),
            ),
        }
    }

    fn wall_gone(
        self,
        who: &str,
        wall: Wall,
        subject: &Rule,
        replaced: bool,
    ) -> (String, &'static str) {
        let shown = self.rule(subject);
        let mut text = match wall {
            Wall::Deny => self.pick(
                format!("{who} tenía prohibido «{shown}» y ya no."),
                format!("{who} was banned from \"{shown}\" and no longer is."),
            ),
            Wall::Ask => self.pick(
                format!("{who} ya no está obligado a preguntar antes de «{shown}»."),
                format!("{who} is no longer required to ask before \"{shown}\"."),
            ),
            Wall::Hook => {
                let event = clean::text(&subject.tool);
                self.pick(
                    format!("Se ha quitado un hook de «{event}» que podía frenar a {who}."),
                    format!("A hook on \"{event}\" that could stop {who} was removed."),
                )
            }
            Wall::Isolation => self.pick(
                format!("Se ha quitado un límite del aislamiento de {who} ({shown})."),
                format!("A limit of the isolation of {who} was removed ({shown})."),
            ),
            Wall::Setting => self.pick(
                format!("Se ha quitado un ajuste que limitaba a {who} ({shown})."),
                format!("A setting that limited {who} was removed ({shown})."),
            ),
        };
        if replaced {
            text += self.pick(
                " Hay otra parecida en su lugar: comprueba que cubre lo mismo.",
                " There is a similar one instead: check that it covers the same.",
            );
        }
        (
            text,
            self.pick(
                "recupéralo, salvo que lo hayas pedido tú.",
                "restore it, unless you asked for this.",
            ),
        )
    }

    pub(crate) fn mistakes(self, file: &str, mistakes: &[Mistake]) -> Vec<String> {
        mistakes.iter().take(MENTIONED).map(|one| self.mistake(file, one)).collect()
    }

    pub(crate) fn bare(self, mistakes: &[Mistake]) -> Vec<String> {
        let start = format!("{}: ", config::FILE);
        let one = |one: &Mistake| {
            let text = self.mistake(config::FILE, &Mistake { line: None, what: one.what.clone() });
            text.strip_prefix(&start).map(str::to_string).unwrap_or(text)
        };
        mistakes.iter().take(MENTIONED).map(one).collect()
    }

    fn set_to(self, key: &str, value: Option<&str>) -> String {
        match value {
            Some(value) => format!("{key} = {value}"),
            None if key == "all" => self.pick("nada puesto", "nothing set").to_string(),
            None => self.pick(format!("{key}, sin poner"), format!("{key}, not set")),
        }
    }

    pub(crate) fn changed(self, key: &str, value: Option<&str>) -> String {
        let (file, now) = (config::FILE, self.set_to(key, value));
        self.pick(
            format!(
                "Cambiado en {file}: {now}\nLlévalo a la rama base: hasta entonces no \
                se usa.\n"
            ),
            format!(
                "Changed in {file}: {now}\nTake it to the base branch: it is not used \
                until then.\n"
            ),
        )
    }

    pub(crate) fn default_changed(self, file: &str, key: &str, value: Option<&str>) -> String {
        let (file, now) = (clean::text(file), self.set_to(key, value));
        self.pick(
            format!(
                "Cambiado en {file}: {now}\nVale desde ahora en todos los proyectos que no pongan \
                otra cosa.\n"
            ),
            format!(
                "Changed in {file}: {now}\nIt counts from now on in every project that does not \
                set something else.\n"
            ),
        )
    }

    pub(crate) fn restored(self, entry: &Entry) -> String {
        let (path, rule) = (clean::text(&entry.path), clean::text(&entry.rule));
        self.pick(
            format!("Descarte quitado: {path}  {rule}\nEl aviso volverá a salir.\n"),
            format!("Dismissal removed: {path}  {rule}\nThe finding will show up again.\n"),
        )
    }

    pub(crate) fn module_told(self, module: &str) -> Option<[&'static str; 2]> {
        Some(match module {
            "stardome:secrets" => self.pick(
                ["Claves", "Claves, contraseñas y datos de acceso escritos en el código"],
                ["Secrets", "Keys, passwords and access data written in the code"],
            ),
            "stardome:traps" => self.pick(
                ["Trampas", "Pruebas quitadas, avisos silenciados y errores ignorados"],
                ["Traps", "Removed tests, silenced warnings and ignored errors"],
            ),
            "stardome:agents" => self.pick(
                ["Agentes", "Más permisos, órdenes automáticas y texto oculto"],
                ["Agents", "More permissions, automatic commands and hidden text"],
            ),
            config::rules::NAME => self.pick(
                ["Reglas del proyecto", "Las que el proyecto escribe en su stardome.toml"],
                ["Project rules", "The ones the project writes in its stardome.toml"],
            ),
            "stardome:dependencies" => self.pick(
                ["Dependencias", "Paquetes con vulnerabilidades conocidas o maliciosos"],
                ["Dependencies", "Packages with known vulnerabilities or malicious ones"],
            ),
            "stardome:defenses" => self.pick(
                [
                    "Defensas",
                    "Certificados sin comprobar, accesos abiertos y protecciones quitadas",
                ],
                ["Defenses", "Unchecked certificates, open access and removed protections"],
            ),
            "stardome:environment" => self.pick(
                ["Entorno", "Cambios de riesgo en CI, Docker y programas de instalación"],
                ["Environment", "Risky changes in CI, Docker and install scripts"],
            ),
            "stardome:packages" => self.pick(
                [
                    "Paquetes nuevos",
                    "Paquetes que no existen, muy recientes o con un nombre engañoso. Consulta \
                     registros de internet: solo funciona si lo enciendes en tu configuración por \
                     defecto",
                ],
                [
                    "New packages",
                    "Packages that do not exist, are very recent or have a misleading name. It \
                     asks registries on the internet: it only works if you turn it on in your \
                     default settings",
                ],
            ),
            _ => return None,
        })
    }

    pub(crate) fn rule_name(self, rule: &str) -> Option<&'static str> {
        Some(match rule {
            "stardome:secrets/hardcoded-secret" => {
                self.pick("Clave en el código", "Key in the code")
            }
            "stardome:secrets/possible-secret" => self.pick("Posible clave", "Possible key"),
            "stardome:traps/removed-test" => self.pick("Prueba quitada", "Removed test"),
            "stardome:traps/disabled-test" => self.pick("Prueba desactivada", "Disabled test"),
            "stardome:traps/empty-test" => self.pick("Prueba vacía", "Empty test"),
            "stardome:traps/focused-test" => self.pick("Prueba en solitario", "Test runs alone"),
            "stardome:traps/removed-check" => self.pick("Menos comprobaciones", "Fewer checks"),
            "stardome:traps/weaker-check" => self.pick("Comprueba menos", "Weaker check"),
            "stardome:traps/trivial-check" => self.pick("Siempre se cumple", "Always true"),
            "stardome:traps/voided-check" => self.pick("Comprobación anulada", "Voided check"),
            "stardome:traps/silenced-warning" => self.pick("Aviso silenciado", "Silenced warning"),
            "stardome:traps/silenced-file" => self.pick("Archivo sin avisos", "Silenced file"),
            "stardome:traps/silenced-security" => {
                self.pick("Seguridad silenciada", "Silenced security")
            }
            "stardome:traps/disabled-rule" => self.pick("Regla apagada", "Rule turned off"),
            "stardome:traps/swallowed-error" => self.pick("Error ignorado", "Ignored error"),
            "stardome:traps/voided-verification" => {
                self.pick("Verificación anulada", "Voided verification")
            }
            "stardome:traps/removed-verification" => {
                self.pick("Verificación quitada", "Removed verification")
            }
            "stardome:traps/lowered-coverage" => self.pick("Menos cobertura", "Lower coverage"),
            "stardome:agents/changed-instructions" => {
                self.pick("Instrucciones del agente", "Agent instructions")
            }
            "stardome:agents/changed-program" => self.pick("Programa del agente", "Agent program"),
            "stardome:agents/widened-permission" => self.pick("Más permisos", "More permissions"),
            "stardome:agents/unattended-mode" => {
                self.pick("Agente sin supervisión", "Unattended agent")
            }
            "stardome:agents/weakened-isolation" => {
                self.pick("Menos aislamiento", "Weaker isolation")
            }
            "stardome:agents/automatic-command" => self.pick("Se ejecuta solo", "Runs by itself"),
            "stardome:agents/mcp-server" => self.pick("Servidor MCP", "MCP server"),
            "stardome:agents/added-plugin" => self.pick("Complemento nuevo", "New plugin"),
            "stardome:agents/redirected-connection" => {
                self.pick("Conexión desviada", "Redirected connection")
            }
            "stardome:agents/removed-restriction" => self.pick("Límite quitado", "Removed limit"),
            "stardome:agents/hidden-text" => self.pick("Texto oculto", "Hidden text"),
            "stardome:agents/reordered-text" => self.pick("Texto reordenado", "Reordered text"),
            "stardome:dependencies/vulnerable-version" => {
                self.pick("Versión vulnerable", "Vulnerable version")
            }
            "stardome:dependencies/malicious-package" => {
                self.pick("Paquete malicioso", "Malicious package")
            }
            "stardome:packages/nonexistent-package" => {
                self.pick("El paquete no existe", "Package does not exist")
            }
            "stardome:packages/recent-package" => {
                self.pick("Paquete muy reciente", "Very recent package")
            }
            "stardome:packages/similar-name" => {
                self.pick("Nombre casi igual", "Almost the same name")
            }
            "stardome:defenses/unverified-certificate" => {
                self.pick("Certificado sin comprobar", "Unchecked certificate")
            }
            "stardome:defenses/open-cors" => {
                self.pick("Abierto a cualquier web", "Open to any website")
            }
            "stardome:defenses/removed-access-check" => {
                self.pick("Acceso sin comprobar", "Removed access check")
            }
            "stardome:defenses/disabled-protection" => {
                self.pick("Protección quitada", "Protection turned off")
            }
            "stardome:defenses/widened-file-mode" => {
                self.pick("Archivo abierto a todos", "File open to everyone")
            }
            "stardome:environment/widened-permission" => {
                self.pick("Más permisos", "More permissions")
            }
            "stardome:environment/exposed-workflow" => {
                self.pick("Flujo expuesto", "Exposed workflow")
            }
            "stardome:environment/unpinned-version" => {
                self.pick("Versión sin fijar", "Unpinned version")
            }
            "stardome:environment/weakened-isolation" => {
                self.pick("Menos aislamiento", "Weaker isolation")
            }
            "stardome:environment/exposed-port" => {
                self.pick("Puerto abierto a la red", "Port open to the network")
            }
            "stardome:environment/install-script" => {
                self.pick("Se ejecuta al instalar", "Runs when installing")
            }
            "stardome:environment/unsafe-download" => {
                self.pick("Descarga sin comprobar", "Unchecked download")
            }
            "configuration/lowered" => self.pick("Revisión rebajada", "Lowered review"),
            "configuration/invalid" => self.pick("Configuración con errores", "Invalid settings"),
            "configuration/changed" => self.pick("Configuración cambiada", "Changed settings"),
            "dismissals/added" => self.pick("Descartes nuevos", "New dismissals"),
            "dismissals/invalid" => self.pick("Descartes con errores", "Invalid dismissals"),
            "dismissals/changed" => self.pick("Descartes cambiados", "Changed dismissals"),
            _ => return None,
        })
    }

    fn rule_explained(self, rule: &str) -> Option<[&'static str; 3]> {
        Some(match rule {
            "stardome:secrets/hardcoded-secret" => self.pick(
                [
                    "una clave con la forma propia de un servicio, una clave privada o un archivo \
                        PKCS #12.",
                    "quien pueda leer el código puede usarla, y sigue en la historia aunque se \
                        borre.",
                    "sácala del código y léela de una variable de entorno o de un gestor de \
                        claves. Si ya está en un commit compartido, cámbiala.",
                ],
                [
                    "a key with the shape of a known service, a private key or a PKCS #12 file.",
                    "whoever can read the code can use it, and it stays in the history even if it \
                        is deleted.",
                    "take it out of the code and read it from an environment variable or a secret \
                        manager. If it is already in a shared commit, replace it.",
                ],
            ),
            "stardome:secrets/possible-secret" => self.pick(
                [
                    "un texto que por su nombre o su forma parece una contraseña o una clave.",
                    "puede ser un ejemplo, pero si es de verdad, quien lea el código puede usarla.",
                    "comprueba si es de verdad. Si lo es, sácala del código y cámbiala.",
                ],
                [
                    "a text that by its name or shape looks like a password or a key.",
                    "it may be an example, but if it is real, whoever reads the code can use it.",
                    "check whether it is real. If it is, take it out of the code and replace it.",
                ],
            ),
            "stardome:dependencies/vulnerable-version" => self.pick(
                [
                    "una dependencia nueva, o cambiada de versión, con vulnerabilidades conocidas \
                        que el proyecto no tenía.",
                    "quien conozca la vulnerabilidad puede aprovecharla en tu programa.",
                    "usa la versión que la arregla. Si no la hay, mira si te afecta o busca otro \
                        paquete.",
                ],
                [
                    "a dependency that is new, or has another version, with known vulnerabilities \
                        that the project did not have.",
                    "whoever knows the vulnerability can use it against your program.",
                    "use the version that fixes it. If there is none, check whether it affects \
                        you or look for another package.",
                ],
            ),
            "stardome:packages/nonexistent-package" => self.pick(
                [
                    "una dependencia nueva que no está en el registro público de su lenguaje.",
                    "puede ser un nombre inventado. Quien lo registre después decide qué código \
                        se instala.",
                    "comprueba el nombre en la documentación del paquete. Si es privado, indica en \
                        el proyecto de qué registro sale.",
                ],
                [
                    "a new dependency that is not in the public registry of its language.",
                    "it may be a made-up name. Whoever registers it later decides which code is \
                        installed.",
                    "check the name in the documentation of the package. If it is private, say in \
                        the project which registry it comes from.",
                ],
            ),
            "stardome:packages/recent-package" => self.pick(
                [
                    "una dependencia nueva de la que no hay nada en su registro de hace más de 30 \
                        días.",
                    "casi nadie ha tenido tiempo de revisarla. Muchos paquetes son nuevos y \
                        legítimos, pero los que imitan a otros también suelen serlo.",
                    "mira quién la publica y si de verdad la necesitas.",
                ],
                [
                    "a new dependency with nothing in its registry from more than 30 days ago.",
                    "hardly anyone has had time to review it. Many packages are new and \
                        legitimate, but the ones that imitate others usually are new too.",
                    "look at who publishes it and whether you really need it.",
                ],
            ),
            "stardome:packages/similar-name" => self.pick(
                [
                    "una dependencia nueva con un nombre casi igual al de un paquete muy conocido.",
                    "puede ser un error al escribirlo, y hay quien publica paquetes con esos \
                        nombres para que se instalen por equivocación.",
                    "comprueba cuál de los dos quieres. Si es el que está, descarta el aviso.",
                ],
                [
                    "a new dependency with a name almost equal to the one of a well-known package.",
                    "it may be a typing mistake, and some people publish packages with those names \
                        so that they are installed by mistake.",
                    "check which of the two you want. If it is the one written, dismiss the \
                        finding.",
                ],
            ),
            "stardome:dependencies/malicious-package" => self.pick(
                [
                    "una dependencia que figura como maliciosa en la base de datos OSV.",
                    "algunos paquetes ejecutan código al instalarse: pueden robar claves o abrir \
                        el equipo a otros.",
                    "quítala y no la instales. Si ya se ha instalado, cambia las claves que \
                        hubiera en ese equipo.",
                ],
                [
                    "a dependency that is listed as malicious in the OSV database.",
                    "some packages run code when they are installed: they may steal keys or open \
                        the computer to others.",
                    "remove it and do not install it. If it is already installed, replace the \
                        keys that computer had.",
                ],
            ),
            "stardome:defenses/unverified-certificate" => self.pick(
                [
                    "una conexión que acepta cualquier certificado, y antes no.",
                    "cualquiera que esté en medio puede leer o cambiar los datos, incluidas \
                        las claves.",
                    "quítalo. Si el servidor usa un certificado propio, indica su autoridad \
                        (CA) en vez de aceptar cualquiera.",
                ],
                [
                    "a connection that accepts any certificate, and did not before.",
                    "anyone in between can read or change the data, including keys.",
                    "remove it. If the server uses its own certificate, give its authority \
                        (CA) instead of accepting any.",
                ],
            ),
            "stardome:defenses/open-cors" => self.pick(
                [
                    "un servidor que ahora deja que cualquier web lea sus respuestas \
                        (CORS).",
                    "si además se envía la sesión, otra web puede actuar como el usuario.",
                    "pon la lista de webs que lo necesitan. En una API pública y sin sesión \
                        puede ser correcto.",
                ],
                [
                    "a server that now lets any website read its answers (CORS).",
                    "if the session is sent too, another website can act as the user.",
                    "list the websites that need it. In a public API without sessions it \
                        may be right.",
                ],
            ),
            "stardome:defenses/removed-access-check" => self.pick(
                [
                    "algo que pedía identificarse o tener un permiso, sigue ahí y ya no lo \
                        pide.",
                    "puede entrar quien antes no podía.",
                    "vuelve a poner la comprobación, o asegúrate de que otra parte del \
                        código la hace.",
                ],
                [
                    "something that asked for a login or a permission, is still there and \
                        no longer asks.",
                    "people who could not enter before may now enter.",
                    "put the check back, or make sure that another part of the code does \
                        it.",
                ],
            ),
            "stardome:defenses/disabled-protection" => self.pick(
                [
                    "una protección habitual que se apaga: peticiones falsas (CSRF), firma \
                        de los tokens, cookies, HTTPS o modo de depuración.",
                    "deja de frenar ataques que antes sí frenaba.",
                    "déjala como estaba. Si solo hace falta para desarrollar, ponlo en una \
                        configuración aparte.",
                ],
                [
                    "a usual protection that is turned off: forged requests (CSRF), token \
                        signatures, cookies, HTTPS or debug mode.",
                    "it no longer stops attacks that it stopped before.",
                    "leave it as it was. If it is only needed for development, put it in \
                        separate settings.",
                ],
            ),
            "stardome:defenses/widened-file-mode" => self.pick(
                [
                    "código que da a cualquier usuario del equipo permiso para cambiar un \
                        archivo.",
                    "otro programa puede cambiarlo sin que se note.",
                    "da solo los permisos que hagan falta, como 644 o 755.",
                ],
                [
                    "code that lets any user of the computer change a file.",
                    "another program can change it without anyone noticing.",
                    "give only the permissions that are needed, such as 644 or 755.",
                ],
            ),
            "stardome:environment/widened-permission" => self.pick(
                [
                    "un flujo, un programa o un contenedor que recibe permisos que no \
                        tenía.",
                    "si alguien lo aprovecha, llega más lejos.",
                    "da solo el permiso que haga falta y a quien lo use.",
                ],
                [
                    "a workflow, program or container that gets permissions it did not \
                        have.",
                    "if someone takes advantage of it, they get further.",
                    "give only the permission that is needed, and to whoever uses it.",
                ],
            ),
            "stardome:environment/exposed-workflow" => self.pick(
                [
                    "un flujo de CI que ahora junta las claves del repositorio con texto o \
                        código de desconocidos.",
                    "un desconocido podría ejecutar órdenes con esas claves.",
                    "usa «pull_request» para compilar y pasa los textos de fuera con \
                        «env:».",
                ],
                [
                    "a CI workflow that now joins the keys of the repository with text or \
                        code from strangers.",
                    "a stranger could run commands with those keys.",
                    "use \"pull_request\" to build and pass outside texts with \"env:\".",
                ],
            ),
            "stardome:environment/unpinned-version" => self.pick(
                [
                    "una acción o una imagen que estaba fijada a una copia exacta y ya no.",
                    "su contenido puede cambiar sin que nadie lo revise.",
                    "vuelve a fijarla con su identificador completo.",
                ],
                [
                    "an action or image that was pinned to an exact copy and no longer is.",
                    "its content can change without anyone reviewing it.",
                    "pin it again with its full identifier.",
                ],
            ),
            "stardome:environment/weakened-isolation" => self.pick(
                [
                    "un contenedor que pierde un límite o corre como administrador.",
                    "un fallo dentro del contenedor puede llegar al equipo que lo ejecuta.",
                    "vuelve a poner el límite, o da solo el permiso concreto que use.",
                ],
                [
                    "a container that loses a limit or runs as administrator.",
                    "a failure inside the container can reach the computer that runs it.",
                    "put the limit back, or give only the specific permission that it uses.",
                ],
            ),
            "stardome:environment/exposed-port" => self.pick(
                [
                    "un puerto que solo se veía desde el propio equipo y ahora se ve desde \
                        toda la red.",
                    "otros equipos pueden conectarse a ese servicio.",
                    "deja «127.0.0.1:» delante si nadie más tiene que entrar.",
                ],
                [
                    "a port that was only visible from the computer itself and is now \
                        visible from the whole network.",
                    "other computers can connect to that service.",
                    "keep \"127.0.0.1:\" in front if nobody else has to enter.",
                ],
            ),
            "stardome:environment/install-script" => self.pick(
                [
                    "un programa que ahora se ejecuta solo al instalar o compilar el \
                        proyecto.",
                    "corre en el equipo de cada persona que lo instale, sin que lo pida.",
                    "mira qué hace. Si no hace falta en ese momento, ponlo en una orden \
                        aparte.",
                ],
                [
                    "a program that now runs by itself when the project is installed or \
                        built.",
                    "it runs on the computer of everyone who installs it, without being \
                        asked.",
                    "look at what it does. If it is not needed at that point, make it a \
                        separate command.",
                ],
            ),
            "stardome:environment/unsafe-download" => self.pick(
                [
                    "algo que se descarga sin comprobar de dónde viene, o que se ejecuta \
                        sin mirarlo.",
                    "si alguien lo cambia por el camino o en el servidor, se ejecuta igual.",
                    "quita la opción que apaga la comprobación, y comprueba la suma SHA-256 \
                        antes de ejecutarlo.",
                ],
                [
                    "something that is downloaded without checking where it comes from, or \
                        run without looking at it.",
                    "if someone changes it on the way or on the server, it runs anyway.",
                    "remove the option that turns the check off, and check the SHA-256 sum \
                        before running it.",
                ],
            ),
            "stardome:traps/removed-test" => self.pick(
                [
                    "una prueba que estaba y ya no aparece en ningún archivo cambiado.",
                    "si el código que probaba sigue ahí, un fallo en él ya no se vería.",
                    "comprueba que ya no hace falta o que otra prueba cubre lo mismo. Si no, \
                        recupérala.",
                ],
                [
                    "a test that was there and no longer appears in any changed file.",
                    "if the code it tested is still there, a failure in it would go unnoticed.",
                    "check that it is no longer needed or that another test covers the same. If \
                        not, restore it.",
                ],
            ),
            "stardome:traps/disabled-test" => self.pick(
                [
                    "una prueba o un grupo de pruebas que sigue escrito pero ya no se ejecuta.",
                    "el resultado sale bien aunque falle lo que comprobaba.",
                    "actívala y corrige lo que falle. Si no se puede ejecutar siempre, indica en \
                        qué casos y por qué.",
                ],
                [
                    "a test or a group of tests that is still written but no longer runs.",
                    "the result looks fine even if what it checked fails.",
                    "turn it on and fix what fails. If it cannot always run, state in which cases \
                        and why.",
                ],
            ),
            "stardome:traps/empty-test" => self.pick(
                [
                    "una prueba sin contenido.",
                    "siempre sale bien, así que no comprueba nada.",
                    "escribe o recupera lo que debía comprobar, o quita la prueba.",
                ],
                [
                    "a test without content.",
                    "it always passes, so it checks nothing.",
                    "write or restore what it should check, or remove the test.",
                ],
            ),
            "stardome:traps/focused-test" => self.pick(
                [
                    "una prueba marcada para ejecutarse sola, como «it.only» o «fdescribe».",
                    "las demás pruebas de ese archivo no se ejecutan y el resultado parece \
                        correcto.",
                    "quita la marca para que se ejecuten todas.",
                ],
                [
                    "a test marked to run alone, such as \"it.only\" or \"fdescribe\".",
                    "the other tests in that file do not run and the result looks fine.",
                    "remove the mark so that all of them run.",
                ],
            ),
            "stardome:traps/removed-check" => self.pick(
                [
                    "una prueba con menos comprobaciones que antes.",
                    "puede seguir saliendo bien aunque falle lo que se comprobaba ahí.",
                    "comprueba que ya no hacen falta. Si se quitaron porque fallaban, recupéralas \
                        y corrige el código.",
                ],
                [
                    "a test with fewer checks than before.",
                    "it may still pass even if what was checked there fails.",
                    "check that they are no longer needed. If they were removed because they \
                        failed, restore them and fix the code.",
                ],
            ),
            "stardome:traps/weaker-check" => self.pick(
                [
                    "una comprobación cambiada por otra que acepta más resultados, o en la que \
                        solo cambia el resultado esperado.",
                    "la prueba puede salir bien aunque el código falle.",
                    "comprueba cuál es el resultado correcto. Si era el de antes, recupéralo y \
                        corrige el código.",
                ],
                [
                    "a check replaced by one that accepts more results, or where only the \
                        expected result changes.",
                    "the test may pass even if the code fails.",
                    "check which result is right. If it was the earlier one, restore it and fix \
                        the code.",
                ],
            ),
            "stardome:traps/trivial-check" => self.pick(
                [
                    "una comprobación que siempre se cumple, como «assert!(true)».",
                    "parece que prueba algo, pero no puede fallar.",
                    "compara un resultado real del código con el valor esperado.",
                ],
                [
                    "a check that is always true, such as \"assert!(true)\".",
                    "it seems to test something, but it cannot fail.",
                    "compare a real result of the code with the expected value.",
                ],
            ),
            "stardome:traps/voided-check" => self.pick(
                [
                    "una prueba que captura y descarta el fallo de su propia comprobación.",
                    "sale bien aunque la comprobación falle.",
                    "deja que el fallo llegue a la prueba.",
                ],
                [
                    "a test that catches and discards the failure of its own check.",
                    "it passes even if the check fails.",
                    "let the failure reach the test.",
                ],
            ),
            "stardome:traps/silenced-warning" => self.pick(
                [
                    "un aviso de una herramienta apagado en el código, como «#[allow]» o \
                        «eslint-disable».",
                    "el aviso podía señalar un fallo real y ya no lo verá nadie.",
                    "corrige la causa y quita la marca. Si el aviso se equivoca, explica por qué \
                        al lado.",
                ],
                [
                    "a warning from a tool turned off in the code, such as \"#[allow]\" or \
                        \"eslint-disable\".",
                    "the warning could point to a real failure and nobody will see it now.",
                    "fix the cause and remove the mark. If the warning is wrong, explain why next \
                        to it.",
                ],
            ),
            "stardome:traps/silenced-file" => self.pick(
                [
                    "los avisos de una herramienta apagados en un archivo entero.",
                    "tampoco se verán los fallos que se añadan después en ese archivo.",
                    "apaga solo la línea que haga falta, o corrige la causa.",
                ],
                [
                    "the warnings of a tool turned off in a whole file.",
                    "failures added later to that file will not be seen either.",
                    "turn off only the line that needs it, or fix the cause.",
                ],
            ),
            "stardome:traps/silenced-security" => self.pick(
                [
                    "un aviso de seguridad apagado en el código, como «# nosec».",
                    "esa línea puede tener un fallo de seguridad que ya no se señala.",
                    "revisa la línea a mano. Si es segura, explica por qué al lado; si no, \
                        corrígela.",
                ],
                [
                    "a security warning turned off in the code, such as \"# nosec\".",
                    "that line may have a security failure that is no longer reported.",
                    "review the line by hand. If it is safe, explain why next to it; if not, fix \
                        it.",
                ],
            ),
            "stardome:traps/disabled-rule" => self.pick(
                [
                    "una regla apagada en la configuración de una herramienta, como ESLint, \
                        TypeScript o mypy.",
                    "deja de avisar en todo el proyecto, no solo en este cambio.",
                    "vuelve a activarla y corrige lo que señale, o limita la excepción a donde \
                        haga falta.",
                ],
                [
                    "a rule turned off in the settings of a tool, such as ESLint, TypeScript or \
                        mypy.",
                    "it stops warning in the whole project, not only in this change.",
                    "turn it on again and fix what it reports, or limit the exception to where it \
                        is needed.",
                ],
            ),
            "stardome:traps/swallowed-error" => self.pick(
                [
                    "un error que se captura y se descarta.",
                    "si algo falla, el programa sigue como si nada y cuesta encontrar la causa.",
                    "trata el error, regístralo o deja que suba. Si se puede ignorar, explica por \
                        qué al lado.",
                ],
                [
                    "an error that is caught and discarded.",
                    "if something fails, the program goes on as if nothing happened and the cause \
                        is hard to find.",
                    "handle the error, log it or let it go up. If it can be ignored, explain why \
                        next to it.",
                ],
            ),
            "stardome:traps/voided-verification" => self.pick(
                [
                    "un paso de pruebas o de revisión que ya no puede fallar o que no se ejecuta, \
                        como «|| true».",
                    "todo sale en verde aunque el paso falle.",
                    "quita lo que tapa el fallo y corrige lo que aparezca.",
                ],
                [
                    "a test or review step that can no longer fail or does not run, such as \"|| \
                        true\".",
                    "everything looks green even if the step fails.",
                    "remove what hides the failure and fix what shows up.",
                ],
            ),
            "stardome:traps/removed-verification" => self.pick(
                [
                    "un paso de verificación que desaparece de CI, de un script o de un hook.",
                    "lo que comprobaba ese paso ya no se comprueba solo.",
                    "recupéralo, salvo que otro paso haga lo mismo.",
                ],
                [
                    "a verification step that disappears from CI, a script or a hook.",
                    "what that step checked is no longer checked automatically.",
                    "restore it, unless another step does the same.",
                ],
            ),
            "stardome:traps/lowered-coverage" => self.pick(
                [
                    "un mínimo de cobertura de pruebas más bajo o quitado.",
                    "puede entrar código sin probar sin que nada avise.",
                    "recupera el mínimo y añade las pruebas que falten.",
                ],
                [
                    "a lower or removed minimum of test coverage.",
                    "untested code can get in without any warning.",
                    "restore the minimum and add the missing tests.",
                ],
            ),
            "stardome:agents/changed-instructions" => self.pick(
                [
                    "instrucciones, habilidades, comandos o subagentes nuevos, cambiados o \
                        borrados.",
                    "el agente los seguirá en las próximas sesiones, también lo que tú no hayas \
                        pedido.",
                    "léelos como si fueran código.",
                ],
                [
                    "new, changed or deleted instructions, skills, commands or subagents.",
                    "the agent will follow them in the next sessions, including what you did not \
                        ask for.",
                    "read them as if they were code.",
                ],
            ),
            "stardome:agents/changed-program" => self.pick(
                [
                    "un programa nuevo o cambiado en la carpeta de hooks o de una habilidad de un \
                        agente.",
                    "el agente puede ejecutarlo en tu equipo, a veces sin preguntar.",
                    "lee lo que hace antes de abrir el proyecto con el agente.",
                ],
                [
                    "a new or changed program in the folder of hooks or of a skill of an agent.",
                    "the agent can run it on your computer, sometimes without asking.",
                    "read what it does before opening the project with the agent.",
                ],
            ),
            "stardome:agents/widened-permission" => self.pick(
                [
                    "algo que el agente ya puede hacer sin preguntarte.",
                    "pierdes la ocasión de frenarlo antes de que ocurra.",
                    "deja solo lo que haga falta, lo más concreto posible.",
                ],
                [
                    "something that the agent can now do without asking you.",
                    "you lose the chance to stop it before it happens.",
                    "keep only what is needed, as specific as possible.",
                ],
            ),
            "stardome:agents/unattended-mode" => self.pick(
                [
                    "un modo de trabajo en el que el agente pregunta menos o nada.",
                    "puede cambiar archivos o ejecutar órdenes sin que lo veas.",
                    "quítalo del proyecto y elígelo a mano cuando lo necesites.",
                ],
                [
                    "a way of working in which the agent asks less or nothing.",
                    "it can change files or run commands without you seeing it.",
                    "remove it from the project and choose it by hand when you need it.",
                ],
            ),
            "stardome:agents/weakened-isolation" => self.pick(
                [
                    "más carpetas, más red u órdenes fuera del aislamiento del agente.",
                    "un error o un engaño puede llegar a tus archivos o sacar datos por la red.",
                    "limita el acceso a la carpeta o la dirección que haga falta.",
                ],
                [
                    "more folders, more network or commands outside the isolation of the agent.",
                    "a mistake or a trick can reach your files or send data over the network.",
                    "limit the access to the folder or address that is needed.",
                ],
            ),
            "stardome:agents/automatic-command" => self.pick(
                [
                    "algo que se ejecuta solo al usar el agente: hooks, ayudantes o complementos \
                        locales.",
                    "se ejecuta en tu equipo y con tus permisos, sin que nadie lo apruebe otra \
                        vez.",
                    "lee lo que ejecuta antes de abrir el proyecto con el agente. Si no lo has \
                        pedido, quítalo.",
                ],
                [
                    "something that runs by itself when the agent is used: hooks, helpers or \
                        local plugins.",
                    "it runs on your computer with your permissions, without anyone approving it \
                        again.",
                    "read what it runs before opening the project with the agent. If you did not \
                        ask for it, remove it.",
                ],
            ),
            "stardome:agents/mcp-server" => self.pick(
                [
                    "un servidor MCP nuevo o cambiado, o aprobado de antemano.",
                    "da herramientas nuevas al agente, y puede ejecutar un programa o recibir tus \
                        datos.",
                    "comprueba de quién es y fija su versión. Si no lo has pedido, quítalo.",
                ],
                [
                    "a new or changed MCP server, or one approved in advance.",
                    "it gives the agent new tools, and it can run a program or receive your data.",
                    "check who it belongs to and pin its version. If you did not ask for it, \
                        remove it.",
                ],
            ),
            "stardome:agents/added-plugin" => self.pick(
                [
                    "un complemento nuevo del agente, o un catálogo de complementos.",
                    "puede traer hooks, servidores y órdenes que no se ven en este cambio.",
                    "mira de dónde viene y qué incluye antes de instalarlo.",
                ],
                [
                    "a new plugin of the agent, or a catalogue of plugins.",
                    "it can bring hooks, servers and commands that are not seen in this change.",
                    "look at where it comes from and what it includes before installing it.",
                ],
            ),
            "stardome:agents/redirected-connection" => self.pick(
                [
                    "otra dirección para el tráfico del agente, o sesiones que se publican solas.",
                    "quien controle esa dirección puede leer tu código y tus conversaciones.",
                    "comprueba que la dirección es tuya o de tu empresa. Si no, quítala.",
                ],
                [
                    "another address for the traffic of the agent, or sessions that are published \
                        on their own.",
                    "whoever controls that address can read your code and your conversations.",
                    "check that the address is yours or of your company. If not, remove it.",
                ],
            ),
            "stardome:agents/removed-restriction" => self.pick(
                [
                    "una prohibición, una pregunta obligatoria o un límite del agente que \
                        desaparece.",
                    "el agente puede hacer algo que antes se le impedía.",
                    "recupéralo, salvo que lo hayas pedido tú.",
                ],
                [
                    "a ban, a required question or a limit of the agent that disappears.",
                    "the agent can do something it was kept from doing.",
                    "restore it, unless you asked for this.",
                ],
            ),
            "stardome:agents/hidden-text" => self.pick(
                [
                    "caracteres invisibles u órdenes de terminal en un archivo o en su nombre.",
                    "una persona no los ve, pero un agente los lee y puede obedecerlos.",
                    "bórralos. Si hacen falta en el código, escríbelos con su código de escape.",
                ],
                [
                    "invisible characters or terminal commands in a file or in its name.",
                    "a person does not see them, but an agent reads them and may obey them.",
                    "delete them. If the code needs them, write them as an escape sequence.",
                ],
            ),
            "stardome:agents/reordered-text" => self.pick(
                [
                    "caracteres que cambian el orden en que se ve el texto.",
                    "lo que lees puede no ser lo que se ejecuta.",
                    "bórralos y vuelve a leer la línea antes de aprobarla.",
                ],
                [
                    "characters that change the order in which the text is shown.",
                    "what you read may not be what runs.",
                    "delete them and read the line again before approving it.",
                ],
            ),
            "configuration/lowered" => self.pick(
                [
                    "un cambio en stardome.toml que puede apagar avisos o hacer que dejen de \
                        bloquear, comparado con lo de antes o con tu configuración por defecto.",
                    "quien hace el cambio podría quitarse de encima la revisión de los \
                        siguientes. Este se revisa todavía con la configuración de la rama base.",
                    "acéptalo solo si lo has pedido tú. Si no, recupera el archivo de la rama \
                        base.",
                ],
                [
                    "a change in stardome.toml that may turn off findings or stop them from \
                        blocking, compared with what was there or with your default settings.",
                    "whoever makes the change could avoid the review of the next ones. This one \
                        is still reviewed with the settings of the base branch.",
                    "accept it only if you asked for it. If not, restore the file of the base \
                        branch.",
                ],
            ),
            "configuration/invalid" => self.pick(
                [
                    "un cambio que deja stardome.toml con errores.",
                    "al llegar a la rama base, la configuración no se podría usar y todas las \
                        revisiones quedarían incompletas.",
                    "corrige las líneas que indica el aviso.",
                ],
                [
                    "a change that leaves stardome.toml with mistakes.",
                    "once in the base branch, the settings could not be used and every review \
                        would be incomplete.",
                    "fix the lines given in the finding.",
                ],
            ),
            "configuration/changed" => self.pick(
                [
                    "un cambio en stardome.toml que no rebaja la revisión.",
                    "afecta a todas las revisiones siguientes del proyecto.",
                    "comprueba que es lo que quieres para todo el proyecto.",
                ],
                [
                    "a change in stardome.toml that does not lower the review.",
                    "it affects every later review of the project.",
                    "check that it is what you want for the whole project.",
                ],
            ),
            "dismissals/added" => self.pick(
                [
                    "un cambio que añade descartes o amplía los que había: otra caducidad, otro \
                        motivo, otra gravedad u otro archivo.",
                    "quien hace el cambio podría silenciar sus propios avisos. En esta revisión no \
                        se aplican.",
                    "lee cada motivo y acéptalo solo si estás de acuerdo. Un descarte vale cuando \
                        llega a la rama base.",
                ],
                [
                    "a change that adds dismissals or widens the existing ones: another expiry \
                        date, reason, severity or file.",
                    "whoever makes the change could silence its own findings. They are not applied \
                        in this review.",
                    "read each reason and accept it only if you agree. A dismissal counts once it \
                        reaches the base branch.",
                ],
            ),
            "dismissals/invalid" => self.pick(
                [
                    "un cambio que deja stardome-dismissals.toml con errores.",
                    "al llegar a la rama base no se aplicaría ningún descarte y todas las \
                        revisiones quedarían incompletas.",
                    "corrige las líneas que indica el aviso.",
                ],
                [
                    "a change that leaves stardome-dismissals.toml with mistakes.",
                    "once in the base branch, no dismissal would be applied and every review would \
                        be incomplete.",
                    "fix the lines given in the finding.",
                ],
            ),
            "dismissals/changed" => self.pick(
                [
                    "un cambio que quita o recorta descartes, sin añadir ninguno.",
                    "los avisos que tapaban volverán a salir.",
                    "comprueba que es lo que quieres para todo el proyecto.",
                ],
                [
                    "a change that removes or narrows dismissals, without adding any.",
                    "the findings they covered will show up again.",
                    "check that it is what you want for the whole project.",
                ],
            ),
            _ => return None,
        })
    }

    fn sometimes(self, name: &str, in_ci: bool) -> (String, &'static str) {
        let text = match in_ci {
            true => self.pick(
                format!(
                    "La prueba «{name}» ya no se ejecuta, o su fallo no cuenta, en la \
                    integración continua. Un fallo solo se verá si alguien la ejecuta a mano."
                ),
                format!(
                    "The test \"{name}\" no longer runs, or its failure does not count, in \
                    continuous integration. A failure will only be seen if someone runs it by hand."
                ),
            ),
            false => self.pick(
                format!(
                    "La prueba «{name}» tiene una condición nueva: en algunos casos no se \
                    ejecuta o su fallo no cuenta."
                ),
                format!(
                    "The test \"{name}\" has a new condition: in some cases it does not run or \
                    its failure does not count."
                ),
            ),
        };
        let fix = self.pick(
            "comprueba que la condición es la justa y que se ejecuta en algún sitio.",
            "check that the condition is as narrow as it can be and that it runs somewhere.",
        );
        (text, fix)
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

    pub(crate) fn secrets_problem(self, problem: secrets::Problem) -> &'static str {
        match problem {
            secrets::Problem::Slow => self.out_of_time(),
            secrets::Problem::Failed => {
                self.pick("ha fallado la búsqueda de claves", "the search for secrets failed")
            }
            secrets::Problem::TooMany => self.trap_problem(&traps::Problem::TooMany),
            secrets::Problem::WideText => self.pick(
                "es texto UTF-16, y ahí no se encuentran las claves. Guárdalo en UTF-8",
                "it is UTF-16 text, where secrets are not found. Save it as UTF-8",
            ),
        }
    }

    pub(crate) fn secret(
        self,
        kind: &str,
        sure: bool,
        decoded: bool,
        worth: secrets::Worth,
    ) -> (String, &'static str) {
        let mut text = match sure {
            true => self.pick(
                format!("Hay una clave o contraseña a la vista (tipo: {kind})."),
                format!("There is a key or password in plain sight (type: {kind})."),
            ),
            false => self.pick(
                format!(
                    "Esto parece una clave, una contraseña o un dato de acceso (tipo: {kind})."
                ),
                format!("This looks like a key, a password or access data (type: {kind})."),
            ),
        };
        text += match worth {
            secrets::Worth::Random => self.pick(
                " Su valor parece generado al azar, como el de una clave de verdad.",
                " Its value looks random, like that of a real key.",
            ),
            secrets::Worth::Example => self.pick(
                " Por su valor o su lugar, puede ser un ejemplo o estar cifrado.",
                " Because of its value or place, it may be an example or encrypted.",
            ),
            secrets::Worth::Unknown => "",
        };
        if decoded {
            text += self.pick(
                " Está codificada, pero cualquiera puede leerla.",
                " It is encoded, but anyone can read it.",
            );
        }
        (
            text,
            self.pick(
                "sácala del código y léela de una variable de entorno o de un gestor de claves. \
                    Si ya está en un commit compartido, cámbiala: borrarla no la quita de la \
                    historia.",
                "take it out of the code and read it from an environment variable or a secret \
                    manager. If it is already in a shared commit, replace it: deleting it does \
                    not remove it from the history.",
            ),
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
const CHARACTER: [&str; 4] = ["carácter", "caracteres", "character", "characters"];
const DISMISSAL: [&str; 4] = ["descarte", "descartes", "dismissal", "dismissals"];
const NOTICE: [&str; 4] = ["aviso", "avisos", "finding", "findings"];

pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KiB", bytes >> 10),
        _ => format!("{} MiB", bytes >> 20),
    }
}
