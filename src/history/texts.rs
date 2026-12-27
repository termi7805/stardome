use std::fmt::Write;

use super::counted::{self, ENOUGH, RECENT, Trend};
use super::guidelines::{Effect, Shown, State};
use super::instructions::Addition;
use super::store::{Author, Project};
use super::{Obstacle, Trouble, date};
use crate::clean;
use crate::texts::Lang;

const LISTED: usize = 20;

impl Lang {
    pub(crate) fn history_trouble(self, trouble: &Trouble) -> String {
        let detail = |text: &String| clean::text(text);
        match trouble {
            Trouble::NoFolder => self
                .pick(
                    "no se encuentra tu carpeta de datos, donde va el historial.",
                    "your data folder, where the history goes, was not found.",
                )
                .to_string(),
            Trouble::Busy => self
                .pick(
                    "otro Stardome está usando el historial. Prueba otra vez.",
                    "another Stardome is using the history. Try again.",
                )
                .to_string(),
            Trouble::Unreadable(why) => self.pick(
                format!("no se ha podido leer el historial: {}", detail(why)),
                format!("the history could not be read: {}", detail(why)),
            ),
            Trouble::Unwritten(why) => self.pick(
                format!("no se ha podido guardar el historial: {}", detail(why)),
                format!("the history could not be saved: {}", detail(why)),
            ),
            Trouble::Damaged(place) => self.pick(
                format!(
                    "el historial está dañado y no se ha tocado: {}. Para empezar de nuevo, usa \
                    «stardome history delete».",
                    detail(place)
                ),
                format!(
                    "the history is damaged and was left as it is: {}. To start again, use \
                    \"stardome history delete\".",
                    detail(place)
                ),
            ),
            Trouble::Newer(place) => self.pick(
                format!("el historial es de una versión más nueva de Stardome: {}", detail(place)),
                format!("the history is from a newer version of Stardome: {}", detail(place)),
            ),
        }
    }

    pub(crate) fn not_recorded(self, why: &str) -> String {
        self.pick(
            format!("Esta revisión no se ha guardado en el historial: {why}"),
            format!("This review was not saved in the history: {why}"),
        )
    }

    pub(crate) fn suggestions(self, count: usize) -> String {
        self.pick(
            format!(
                "Hay fallos que se repiten. Pautas para evitarlos: {count}. Míralas con \
                «stardome guidelines»."
            ),
            format!(
                "Some failures repeat. Guidelines to avoid them: {count}. See them with \
                \"stardome guidelines\"."
            ),
        )
    }

    pub(crate) fn obstacle(self, obstacle: &Obstacle) -> String {
        match obstacle {
            Obstacle::Link(file) => self.pick(
                format!("{file} es un enlace, y Stardome no escribe a través de enlaces."),
                format!("{file} is a link, and Stardome does not write through links."),
            ),
            Obstacle::NotAFile(file) => self.pick(
                format!("{file} no es un archivo normal."),
                format!("{file} is not a regular file."),
            ),
            Obstacle::TooLarge(file) => {
                self.pick(format!("{file} es demasiado grande."), format!("{file} is too large."))
            }
            Obstacle::NotText(file) => self.pick(
                format!("{file} no es texto en UTF-8."),
                format!("{file} is not UTF-8 text."),
            ),
            Obstacle::Unreadable(file, why) => {
                let why = clean::text(why);
                self.pick(
                    format!("no se ha podido leer {file}: {why}"),
                    format!("{file} could not be read: {why}"),
                )
            }
            Obstacle::Unwritten(file, why) => {
                let why = clean::text(why);
                self.pick(
                    format!("no se ha podido cambiar {file}: {why}"),
                    format!("{file} could not be changed: {why}"),
                )
            }
        }
    }

    pub(crate) fn history_turned(self, on: bool, place: &str) -> String {
        match on {
            true => self.pick(
                format!(
                    "El historial está encendido. Desde ahora, «stardome check --changes» apunta \
                    qué reglas avisan, sin código ni nombres de archivos. Se queda en este \
                    equipo, en {place}\n"
                ),
                format!(
                    "The history is on. From now on, \"stardome check --changes\" notes which \
                    rules give findings, without code or file names. It stays on this computer, \
                    in {place}\n"
                ),
            ),
            false => self
                .pick(
                    "El historial está apagado. Lo que ya había sigue ahí: bórralo con «stardome \
                    history delete --all».\n",
                    "The history is off. What was there is still there: delete it with \"stardome \
                    history delete --all\".\n",
                )
                .to_string(),
        }
    }

    pub(crate) fn history_deleted(self, count: usize) -> String {
        match count {
            0 => self.pick("No había nada que borrar.\n", "There was nothing to delete.\n"),
            _ => self.pick(
                "Historial borrado, con sus decisiones sobre pautas. Las pautas ya escritas en el \
                proyecto siguen ahí.\n",
                "History deleted, with its decisions about guidelines. The guidelines already \
                written in the project are still there.\n",
            ),
        }
        .to_string()
    }

    fn history_state(self, on: bool) -> &'static str {
        match on {
            true => self.pick("El historial está encendido.", "The history is on."),
            false => self.pick(
                "El historial está apagado. Se enciende con «stardome history on».",
                "The history is off. Turn it on with \"stardome history on\".",
            ),
        }
    }

    fn author(self, Author { agent, model }: &Author) -> String {
        match (agent, model) {
            (Some(agent), Some(model)) => format!("{agent}, {model}"),
            (Some(one), None) | (None, Some(one)) => one.clone(),
            (None, None) => self.pick("sin decir", "not said").to_string(),
        }
    }

    pub(crate) fn history_shown(
        self,
        on: bool,
        place: &str,
        projects: &[(String, Project)],
        mistakes: &[(String, String)],
    ) -> String {
        let mut text = format!("{}\n{place}\n", self.history_state(on));
        if projects.is_empty() && mistakes.is_empty() {
            let _ = writeln!(text, "{}", self.pick("Todavía no hay nada.", "Nothing yet."));
        }
        for (id, project) in projects {
            let reviewed = project.changes.len();
            let path = clean::text(&project.path);
            let _ = writeln!(text, "\n{path}  ({id})");
            let _ = writeln!(
                text,
                "  {}",
                self.pick(
                    format!("Cambios revisados: {reviewed}"),
                    format!("Changes reviewed: {reviewed}"),
                )
            );
            if reviewed < ENOUGH {
                let _ = writeln!(text, "  {}", self.few());
            }
            let rules = counted::rules(project);
            for one in rules.iter().take(LISTED) {
                let total = one.total;
                let _ = writeln!(
                    text,
                    "  {}: {}",
                    clean::text(&one.rule),
                    self.in_changes(total.changes, total.of),
                );
                for (author, tally) in one
                    .authors
                    .iter()
                    .filter(|_| one.authors.len() > 1 || one.authors[0].0 != Author::default())
                {
                    let author = clean::text(&self.author(author));
                    let count = self.in_changes(tally.changes, tally.of);
                    let _ = writeln!(text, "    {author}: {count}");
                }
            }
            if rules.len() > LISTED {
                let _ = writeln!(text, "  {}", self.and_more(rules.len() - LISTED));
            }
        }
        for (id, mistake) in mistakes {
            let _ = writeln!(text, "\n{id}: {mistake}");
        }
        text
    }

    fn few(self) -> &'static str {
        self.pick(
            "Son pocos: todavía no dicen nada seguro.",
            "They are few: they say nothing for certain yet.",
        )
    }

    fn in_changes(self, changes: usize, of: usize) -> String {
        self.pick(format!("en {changes} de {of} cambios"), format!("in {changes} of {of} changes"))
    }

    pub(crate) fn guideline_reason(self, one: &Shown) -> String {
        let names = one.guideline.rules.iter().filter_map(|rule| self.short_name(rule));
        let names = names.collect::<Vec<_>>().join(", ");
        let count = self.in_changes(one.seen.changes, one.seen.of);
        self.pick(
            format!("{names}: {count}, de los últimos {RECENT}."),
            format!("{names}: {count}, among the last {RECENT}."),
        )
    }

    pub(crate) fn effect(self, effect: &Effect) -> String {
        let count = |tally: counted::Tally| self.in_changes(tally.changes, tally.of);
        let (before, after) = (count(effect.before), count(effect.after));
        let numbers = self.pick(
            format!("Antes, {before}; después, {after}."),
            format!("Before, {before}; after, {after}."),
        );
        let meaning = match effect.trend {
            Trend::Few => self.pick(
                format!("Todavía no se puede comparar: hacen falta {ENOUGH} cambios de cada lado."),
                format!("It cannot be compared yet: it takes {ENOUGH} changes on each side."),
            ),
            Trend::Unclear => self
                .pick(
                    "La diferencia puede ser casualidad: no se puede decir que haya cambiado.",
                    "The difference may be chance: there is no telling whether it changed.",
                )
                .to_string(),
            Trend::Lower => self
                .pick(
                    "El fallo sale menos. Eso no demuestra que sea por la pauta.",
                    "The failure is less common. That does not prove that the guideline is why.",
                )
                .to_string(),
            Trend::Higher => self
                .pick("El fallo sale más que antes.", "The failure is more common than before.")
                .to_string(),
        };
        let others = match effect.trend {
            Trend::Lower | Trend::Higher if !effect.same_authors => self.pick(
                " Además, los agentes o modelos no son los mismos que antes.",
                " Besides, the agents or models are not the same as before.",
            ),
            _ => "",
        };
        format!("{numbers} {meaning}{others}")
    }

    pub(crate) fn guidelines_shown(self, on: bool, list: &[Shown]) -> String {
        let mut text = String::new();
        if !on {
            let _ = writeln!(text, "{}", self.history_state(on));
        }
        if list.is_empty() {
            let _ = writeln!(
                text,
                "{}",
                self.pick(
                    "Ningún fallo se ha repetido lo suficiente para sugerir una pauta.",
                    "No failure has repeated enough to suggest a guideline.",
                )
            );
        }
        for one in list {
            let state = match one.state {
                State::Suggested => self.pick("sugerida", "suggested"),
                State::Accepted => self.pick("aceptada", "accepted"),
                State::Rejected => self.pick("rechazada", "rejected"),
            };
            let id = &one.guideline.id;
            let day = one.decided.map(|day| format!(", {}", date(day))).unwrap_or_default();
            let _ = writeln!(text, "{id}  ({state}{day})");
            let _ = writeln!(text, "  {}", clean::text(one.text));
            match &one.effect {
                Some(effect) => {
                    let _ = writeln!(text, "  {}", self.effect(effect));
                    let files = match one.files.is_empty() {
                        true => self.pick("ningún archivo", "no file").to_string(),
                        false => one.files.join(", "),
                    };
                    let _ = writeln!(text, "  {}: {files}", self.pick("Está en", "It is in"));
                }
                None => {
                    let _ = writeln!(text, "  {}", self.guideline_reason(one));
                }
            }
            if one.state == State::Suggested {
                let _ = writeln!(text, "  stardome guidelines accept {id}");
                let _ = writeln!(text, "  stardome guidelines reject {id}");
            }
            text.push('\n');
        }
        text
    }

    pub(crate) fn guideline_offered(
        self,
        id: &str,
        asked: &[String],
        additions: &[Addition],
        code: &str,
    ) -> String {
        let mut text = String::new();
        if additions.is_empty() {
            let _ = writeln!(
                text,
                "{}",
                self.pick(
                    "La pauta ya está en los archivos: no se escribiría nada.",
                    "The guideline is already in the files: nothing would be written.",
                )
            );
        }
        for Addition { file, creates, line, adds, .. } in additions {
            let title = match creates {
                true => self.pick(format!("{file}, nuevo:"), format!("{file}, new:")),
                false => self.pick(
                    format!("{file}, en la línea {line}:"),
                    format!("{file}, at line {line}:"),
                ),
            };
            let _ = writeln!(text, "{title}");
            for line in adds.lines() {
                let _ = writeln!(text, "{}", format!("  + {}", clean::text(line)).trim_end());
            }
            text.push('\n');
        }
        let files: String = asked.iter().map(|file| format!(" --file {file}")).collect();
        let _ = writeln!(
            text,
            "{}\n  stardome guidelines accept {id}{files} --confirm {code}",
            self.pick(
                "Todavía no se ha escrito nada. Para aceptarla tal cual:",
                "Nothing has been written yet. To accept it as it is:",
            )
        );
        text
    }

    pub(crate) fn guideline_accepted(self, id: &str, files: &[&str]) -> String {
        if files.is_empty() {
            return self.pick(
                format!("Pauta aceptada: {id}. Ya estaba en los archivos.\n"),
                format!("Guideline accepted: {id}. It was already in the files.\n"),
            );
        }
        let files = files.join(", ");
        self.pick(
            format!(
                "Pauta aceptada: {id}. Escrita en {files}. Los agentes de otras ramas la verán \
                cuando llegue a ellas en un commit.\n"
            ),
            format!(
                "Guideline accepted: {id}. Written in {files}. Agents in other branches will see \
                it once a commit takes it there.\n"
            ),
        )
    }

    pub(crate) fn guideline_rejected(self, id: &str) -> String {
        self.pick(
            format!("Pauta rechazada: {id}. No se volverá a sugerir en este proyecto.\n"),
            format!("Guideline rejected: {id}. It will not be suggested again in this project.\n"),
        )
    }

    pub(crate) fn guideline_removed(self, id: &str, files: &[&str]) -> String {
        let files = match files.is_empty() {
            true => self.pick(
                "No estaba en los archivos de esta carpeta, o alguien la ha cambiado".to_string(),
                "It was not in the files of this folder, or someone has changed it".to_string(),
            ),
            false => {
                let files = files.join(", ");
                self.pick(format!("Ya no está en {files}"), format!("It is no longer in {files}"))
            }
        };
        self.pick(
            format!("Pauta quitada: {id}. {files}. No se volverá a sugerir.\n"),
            format!("Guideline removed: {id}. {files}. It will not be suggested again.\n"),
        )
    }
}
