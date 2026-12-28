use std::path::Path;

use serde_json::{Map, Value, json};
use toml_edit::{InlineTable, Item, Table};

use super::{Known, Modules};
use crate::Limits;
use crate::config::own::{Source, is_name};
use crate::config::{self, FILE, Layer};
use crate::edit::{self, Sheet, fields, text_of};
use crate::texts::{Lang, Problem};

const FORMAT: u32 = 1;
const MODULES: &str = "modules";
const OF_PROJECT: [&str; 4] = ["command", "files", "in", "network"];
const OF_GIT: [&str; 2] = ["in", "network"];

fn done(json: bool, state: &str, name: &str, stamp: String, text: String) -> String {
    match json {
        true => {
            let told = json!({
                "format": FORMAT, "state": state, "name": name, "stamp": stamp, "text": text,
            });
            format!("{told}\n")
        }
        false => format!("{text}\n"),
    }
}

pub fn save(
    (asked, expected): (Option<&str>, Option<&str>),
    mut given: Map<String, Value>,
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let sheet = Sheet::open(folder, expected, modules, limits, lang)?;
    let written = text_of(&given, "name");
    given.remove("name");
    let name = match (asked, written) {
        (Some(asked), Some(name)) if asked != name => return Err(Problem::Input("name".into())),
        (Some(asked), _) => asked.to_string(),
        (None, name) => name.unwrap_or_default(),
    };
    let old = sheet.layer.own().iter().find(|own| own.name == name);
    let editable = match (asked, old) {
        (Some(asked), None) => {
            let known = sheet.layer.own().iter().map(|own| own.name.clone()).collect();
            return Err(Problem::UnknownModule { asked: asked.to_string(), known });
        }
        (None, Some(_)) => return Err(Problem::NameTaken(name)),
        (_, Some(own)) if matches!(own.source, Source::Git { .. }) => &OF_GIT[..],
        _ => &OF_PROJECT[..],
    };
    if !is_name(&name) {
        return Err(Problem::OwnModule(config::own::Flaw::Name(name)));
    }
    let fields = fields(&given, editable)?;
    let mut file = edit::document(&sheet.text)?;
    let odd = || Problem::NotEditable(MODULES.to_string());
    let table = file.entry(MODULES).or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let is_plain = table.is_table();
    let table = table.as_table_like_mut().ok_or_else(odd)?;
    if table.get(&name).is_none() {
        let new = match is_plain {
            true => Item::Table(Table::new()),
            false => Item::Value(InlineTable::new().into()),
        };
        table.insert(&name, new);
    }
    let own = table.get_mut(&name).and_then(Item::as_table_like_mut).ok_or_else(odd)?;
    edit::fill(own, editable, &fields);
    let new = edit::like(&file.to_string(), &sheet.text);
    let same = |layer: &Layer| layer.without_module(&name);
    let stamp = sheet.save(&new, same, modules, limits)?;
    Ok(done(json, "saved", &name, stamp, lang.module_saved(&name)))
}

pub fn remove(
    (name, expected): (&str, Option<&str>),
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let sheet = Sheet::open(folder, expected, modules, limits, lang)?;
    if !sheet.layer.own().iter().any(|own| own.name == name) {
        return Err(Known::read(folder, modules, limits)?.unknown(name));
    }
    let mut file = edit::document(&sheet.text)?;
    let own = file.get(MODULES).and_then(|table| table.get(name));
    let has_header = own.and_then(Item::as_table).is_some_and(|own| !own.is_dotted());
    let new = if has_header {
        let table = config::table(&sheet.text).map_err(Problem::Settings)?;
        let own = table.get_ref().get(MODULES).and_then(|all| all.get_ref().get(name));
        let ends = own.and_then(|own| edit::ends(own.get_ref().as_table()?));
        let (first, last) = ends.ok_or_else(|| Problem::NotEditable(MODULES.to_string()))?;
        edit::without(&sheet.text, first, last)
    } else {
        if let Some(table) = file.get_mut(MODULES).and_then(Item::as_table_like_mut) {
            table.remove(name);
        }
        edit::like(&file.to_string(), &sheet.text)
    };
    let stamp = sheet.save(&new, |layer| layer.without_module(name), modules, limits)?;
    Ok(done(json, "removed", name, stamp, lang.module_removed(name)))
}

impl Lang {
    fn module_saved(self, name: &str) -> String {
        self.pick(
            format!(
                "{name} está en {FILE}. No se ha ejecutado nada. Para verlo y aprobarlo: stardome \
                approve {name}"
            ),
            format!(
                "{name} is in {FILE}. Nothing was run. To look at it and approve it: stardome \
                approve {name}"
            ),
        )
    }

    fn module_removed(self, name: &str) -> String {
        self.pick(
            format!(
                "{name} ya no está en {FILE}. El de la rama base sigue hasta que llegue el cambio."
            ),
            format!(
                "{name} is no longer in {FILE}. The one in the base branch stays until the change \
                gets there."
            ),
        )
    }
}
