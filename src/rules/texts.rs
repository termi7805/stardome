use crate::clean;
use crate::config::rules::{Flaw, LONGEST_ID, NAME, Rule, When};
use crate::dismissals;
use crate::texts::Lang;

impl Lang {
    pub(crate) fn own_finding(self, when: When, message: &str) -> String {
        match when {
            When::Added => self.pick(
                format!("Regla de este proyecto: {message}"),
                format!("Rule of this project: {message}"),
            ),
            When::Removed => self.pick(
                format!("El cambio quita algo que pide una regla de este proyecto: {message}"),
                format!("The change removes something a rule of this project asks for: {message}"),
            ),
            When::Missing => self.pick(
                format!("Al archivo le falta algo que pide una regla de este proyecto: {message}"),
                format!("The file lacks something a rule of this project asks for: {message}"),
            ),
        }
    }

    pub(crate) fn usual_fix(self, when: When) -> &'static str {
        match when {
            When::Added => self
                .pick("cámbialo por lo que pide la regla.", "change it to what the rule asks for."),
            When::Removed => self.pick(
                "recupéralo, salvo que quieras quitarlo a propósito.",
                "bring it back, unless you mean to remove it.",
            ),
            When::Missing => self.pick("añádelo al archivo.", "add it to the file."),
        }
    }

    pub(crate) fn slow_rule(self, rule: &str) -> String {
        self.pick(
            format!("se ha acabado el tiempo al buscar {rule}"),
            format!("time ran out while looking for {rule}"),
        )
    }

    pub(crate) fn too_many_matches(self, rule: &str, most: usize) -> String {
        self.pick(
            format!("{rule} coincide más de {most} veces; el resto no se ha mirado"),
            format!("{rule} matches more than {most} times; the rest was not looked at"),
        )
    }

    pub(crate) fn own_rule_explained(self, rule: &Rule) -> String {
        let written = clean::text(&rule.search.written);
        let searched = match rule.search.is_expression {
            true => self.pick(format!("la expresión {written}"), format!("the pattern {written}")),
            false => self.pick(format!("el texto {written}"), format!("the text {written}")),
        };
        let what = match rule.when {
            When::Added => self.pick("aparece", "appears"),
            When::Removed => self.pick("desaparece", "is removed"),
            When::Missing => self.pick("falta en un archivo", "is missing from a file"),
        };
        let places: Vec<_> = rule.places.iter().map(|(text, _)| clean::text(text)).collect();
        let places = match places.is_empty() {
            true => self.pick("todo el proyecto", "the whole project").to_string(),
            false => places.join(", "),
        };
        let severity = dismissals::level(rule.severity);
        let fix = rule.fix.as_deref().unwrap_or(self.usual_fix(rule.when));
        let (message, fix) = (clean::text(&rule.message), clean::text(fix));
        let name = rule.name();
        self.pick(
            format!(
                "{name}\n\nRegla de este proyecto, escrita en stardome.toml.\n\nQué señala: \
                {message}\n\nCuándo: {searched} {what}\n\nDónde: {places}\n\nGravedad: \
                {severity}\n\nQué hacer: {fix}\n"
            ),
            format!(
                "{name}\n\nRule of this project, written in stardome.toml.\n\nWhat it tells: \
                {message}\n\nWhen: {searched} {what}\n\nWhere: {places}\n\nSeverity: \
                {severity}\n\nWhat to do: {fix}\n"
            ),
        )
    }

    pub(crate) fn short_name(self, rule: &str) -> Option<String> {
        if let Some(name) = self.rule_name(rule) {
            return Some(name.to_string());
        }
        let id = rule.strip_prefix(NAME)?.strip_prefix('/')?;
        let words = id.replace('-', " ");
        let mut letters = words.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect())
    }

    pub(crate) fn untested(self) -> &'static str {
        self.pick("sin ejemplos", "no examples")
    }

    pub(crate) fn examples_right(self, count: usize) -> String {
        self.pick(format!("bien (ejemplos: {count})"), format!("right (examples: {count})"))
    }

    pub(crate) fn examples_wrong(self) -> &'static str {
        self.pick("falla", "fails")
    }

    pub(crate) fn quiet_example(self, at: usize, example: &str) -> String {
        let example = clean::text(example);
        self.pick(
            format!("no avisa con el ejemplo {at} de «bad»: {example}"),
            format!("it does not report example {at} of \"bad\": {example}"),
        )
    }

    pub(crate) fn loud_example(self, at: usize, example: &str) -> String {
        let example = clean::text(example);
        self.pick(
            format!("avisa con el ejemplo {at} de «good»: {example}"),
            format!("it reports example {at} of \"good\": {example}"),
        )
    }

    pub(crate) fn no_rules(self) -> &'static str {
        self.pick(
            "No hay ninguna regla propia en el stardome.toml de esta carpeta.",
            "There are no rules of your own in the stardome.toml of this folder.",
        )
    }

    pub(crate) fn trial_result(self, right: usize, wrong: usize, untested: usize) -> String {
        self.pick(
            format!("Bien: {right}. Fallan: {wrong}. Sin ejemplos: {untested}."),
            format!("Right: {right}. Failing: {wrong}. Without examples: {untested}."),
        )
    }

    pub(crate) fn wrong_rule(self, flaw: &Flaw) -> String {
        match flaw {
            Flaw::Kind => self
                .pick(
                    "cada regla se escribe debajo de su [[rules]]",
                    "each rule is written under its own [[rules]]",
                )
                .to_string(),
            Flaw::TooMany(most) => self.pick(
                format!("hay más de {most} reglas propias"),
                format!("there are more than {most} rules of your own"),
            ),
            Flaw::Id(id) => {
                let id = clean::text(id);
                self.pick(
                    format!(
                        "«{id}» no vale como id. Usa minúsculas sin acentos, números y guiones, \
                        como \"no-http\", hasta {LONGEST_ID} caracteres"
                    ),
                    format!(
                        "\"{id}\" is not valid as an id. Use lowercase letters from a to z, \
                        numbers and hyphens, as in \"no-http\", up to {LONGEST_ID} characters"
                    ),
                )
            }
            Flaw::Repeated(id) => self.pick(
                format!("hay otra regla con el id «{id}»"),
                format!("there is another rule with the id \"{id}\""),
            ),
            Flaw::NoSearch => self
                .pick(
                    "a la regla le falta «text» o «pattern»",
                    "the rule needs \"text\" or \"pattern\"",
                )
                .to_string(),
            Flaw::TwoSearches => self
                .pick(
                    "la regla lleva «text» y «pattern»: deja solo uno",
                    "the rule has \"text\" and \"pattern\": keep only one",
                )
                .to_string(),
            Flaw::Expression(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!(
                        "la expresión de «pattern» no vale ({detail}). Para buscar un texto tal \
                        cual, usa «text»"
                    ),
                    format!(
                        "the expression in \"pattern\" is not valid ({detail}). To look for a \
                        text as it is, use \"text\""
                    ),
                )
            }
            Flaw::TooComplex => self
                .pick(
                    "la expresión de «pattern» es demasiado grande. Reduce sus repeticiones",
                    "the expression in \"pattern\" is too large. Reduce its repetitions",
                )
                .to_string(),
            Flaw::MatchesNothing => self
                .pick(
                    "la regla coincide con un texto vacío, y avisaría en todas partes",
                    "the rule matches an empty text, and would report everything",
                )
                .to_string(),
            Flaw::When(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no vale en «when». Usa \"added\", \"removed\" o \"missing\""),
                    format!(
                        "\"{text}\" is not valid in \"when\". Use \"added\", \"removed\" or \
                        \"missing\""
                    ),
                )
            }
            Flaw::Texts(key) => self.pick(
                format!("«{key}» tiene que ser un texto entre comillas o una lista de ellos"),
                format!("\"{key}\" must be a text in quotes or a list of them"),
            ),
            Flaw::Long(key, most) => self.pick(
                format!("«{key}» pasa de {most} caracteres"),
                format!("\"{key}\" is longer than {most} characters"),
            ),
            Flaw::OnlyInProjects => self
                .pick(
                    "las reglas propias van en el stardome.toml de cada proyecto, no en la \
                    configuración por defecto",
                    "your own rules go in the stardome.toml of each project, not in the default \
                    settings",
                )
                .to_string(),
        }
    }
}
