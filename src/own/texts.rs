use serde_json::Value;

use super::exchange::{LARGEST_ANSWER, Trouble as Odd};
use super::sandbox::{Lack, MEMORY, TASKS, Trouble};
use super::sites::{Refused, Why};
use super::{FetchTrouble, Hold, Offer};
use crate::clean;
use crate::config::own::{Flaw, MANIFEST, Network, Source};
use crate::content::RepoPath;
use crate::scope::Obstacle;
use crate::texts::{Lang, size};

const MENTIONED: usize = 20;

impl Lang {
    pub(crate) fn wrong_own_module(self, flaw: &Flaw) -> String {
        match flaw {
            Flaw::TooMany(most) => self.pick(
                format!("hay más de {most} módulos propios"),
                format!("there are more than {most} modules of your own"),
            ),
            Flaw::Name(name) => {
                let name = clean::text(name);
                self.pick(
                    format!(
                        "«{name}» no vale como nombre. Usa dos partes con minúsculas sin acentos, \
                        números y guiones, como \"company:review\", y que no empiece por \
                        «stardome»"
                    ),
                    format!(
                        "\"{name}\" is not valid as a name. Use two parts with lowercase letters \
                        from a to z, numbers and hyphens, as in \"company:review\", that do not \
                        start with \"stardome\""
                    ),
                )
            }
            Flaw::OnlyInProjects => self
                .pick(
                    "los módulos propios van en el stardome.toml de cada proyecto, no en la \
                    configuración por defecto",
                    "your own modules go in the stardome.toml of each project, not in the default \
                    settings",
                )
                .to_string(),
            Flaw::NoSource => self
                .pick(
                    "al módulo le falta «command», o «from» y «commit»",
                    "the module needs \"command\", or \"from\" and \"commit\"",
                )
                .to_string(),
            Flaw::TwoSources => self
                .pick(
                    "el módulo lleva «command» o «files» junto a «from» o «commit»: es del \
                    proyecto o viene de Git, no las dos cosas",
                    "the module has \"command\" or \"files\" next to \"from\" or \"commit\": it is \
                    either from the project or from Git",
                )
                .to_string(),
            Flaw::NoCommit => self
                .pick(
                    "falta «commit», que fija la versión. «stardome add» lo escribe",
                    "\"commit\" is missing, which pins the version. \"stardome add\" writes it",
                )
                .to_string(),
            Flaw::From(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no vale en «from». Se escribe usuario/módulo"),
                    format!("\"{text}\" is not valid in \"from\". It is written user/module"),
                )
            }
            Flaw::Commit(text) => {
                let text = clean::text(text);
                self.pick(
                    format!("«{text}» no es un commit entero, de 40 cifras"),
                    format!("\"{text}\" is not a whole commit, with 40 digits"),
                )
            }
            Flaw::Command => self
                .pick(
                    "«command» tiene que ser una orden, como \"python3 security/review.py\", o la \
                    lista de sus partes",
                    "\"command\" must be a command, such as \"python3 security/review.py\", or the \
                    list of its parts",
                )
                .to_string(),
            Flaw::Shell(special) => self.pick(
                format!(
                    "«command» lleva «{special}», y no pasa por ninguna terminal. Si es parte de \
                    un argumento, escribe la orden como lista: [\"python3\", \"review.py\"]"
                ),
                format!(
                    "\"command\" has \"{special}\", and it does not go through a shell. If it is \
                    part of an argument, write the command as a list: [\"python3\", \"review.py\"]"
                ),
            ),
            Flaw::Network => self
                .pick(
                    "«network» tiene que ser true, false o una lista de sitios, como \
                    [\"api.example.com\"]",
                    "\"network\" must be true, false or a list of sites, such as \
                    [\"api.example.com\"]",
                )
                .to_string(),
            Flaw::Site(text) => {
                let text = clean::text(text);
                self.pick(
                    format!(
                        "«{text}» no vale en «network». Cada sitio es su nombre completo, como \
                        api.example.com, sin https://, puerto, ruta, comodines, punto final ni \
                        direcciones IP. Los nombres con otras letras se escriben como xn--…"
                    ),
                    format!(
                        "\"{text}\" is not valid in \"network\". Each site is its full name, such \
                        as api.example.com, without https://, port, path, wildcards, final dot or \
                        IP addresses. Names with other letters are written as xn--…"
                    ),
                )
            }
            Flaw::TooManySites(most) => self.pick(
                format!("«network» lleva más de {most} sitios"),
                format!("\"network\" has more than {most} sites"),
            ),
            Flaw::Files => self
                .pick(
                    "tiene que ser un archivo o carpeta entre comillas, o una lista de ellos",
                    "it must be a file or folder in quotes, or a list of them",
                )
                .to_string(),
        }
    }

    pub(super) fn no_place(self) -> &'static str {
        self.pick(
            "no hay una carpeta de datos fuera del proyecto donde guardar lo que apruebas",
            "there is no data folder outside the project to keep what you approve",
        )
    }

    fn lack(self, lack: &Lack) -> String {
        match lack {
            Lack::System => self
                .pick(
                    "este sistema no permite aislarlo: los módulos propios solo se ejecutan en \
                    Linux y WSL, con procesadores x86-64 o ARM de 64 bits",
                    "this system does not allow isolating it: your own modules only run on Linux \
                    and WSL, with x86-64 or 64-bit ARM processors",
                )
                .to_string(),
            Lack::Program(path) => self.pick(
                format!("falta {path}, que hace falta para aislarlo"),
                format!("{path} is missing, and it is needed to isolate it"),
            ),
        }
    }

    pub(crate) fn fetch_trouble(self, trouble: &FetchTrouble) -> String {
        match trouble {
            FetchTrouble::Missing => self
                .pick(
                    "no está en este equipo. Tráelo con «stardome add»",
                    "it is not on this computer. Bring it with \"stardome add\"",
                )
                .to_string(),
            FetchTrouble::Damaged => self
                .pick(
                    "lo guardado no es lo que dice su commit. Tráelo otra vez con «stardome add»",
                    "what is saved is not what its commit says. Bring it again with \"stardome \
                    add\"",
                )
                .to_string(),
            FetchTrouble::NoManifest => self.pick(
                format!(
                    "no tiene en su raíz un {MANIFEST} con su «command» (y, si acaso, «network»)"
                ),
                format!(
                    "it has no {MANIFEST} in its root with its \"command\" (and maybe \"network\")"
                ),
            ),
            FetchTrouble::TooLarge => {
                let (most, largest) = (super::fetch::MOST_FILES, size(super::fetch::LARGEST));
                self.pick(
                    format!("pasa de {most} archivos o de {largest}"),
                    format!("it has more than {most} files or {largest}"),
                )
            }
            FetchTrouble::NotBrought(detail) if detail.trim().is_empty() => {
                self.pick("Git no ha podido traerlo", "Git could not bring it").to_string()
            }
            FetchTrouble::NotBrought(detail) => {
                let detail = clean::text(detail.trim());
                self.pick(
                    format!("Git no ha podido traerlo: {detail}"),
                    format!("Git could not bring it: {detail}"),
                )
            }
            FetchTrouble::Unsaved(detail) => {
                let detail = clean::text(detail);
                self.pick(
                    format!("no se ha podido guardar: {detail}"),
                    format!("it could not be saved: {detail}"),
                )
            }
        }
    }

    pub(super) fn held(self, name: &str, hold: &Hold) -> String {
        let why = match hold {
            Hold::NoPlace => self.no_place().to_string(),
            Hold::Lack(lack) => self.lack(lack),
            Hold::Pieces(obstacle) => self.obstacle_of_pieces(obstacle),
            Hold::NotThere(path) => {
                let path = clean::text(path);
                self.pick(
                    format!("no se encuentra {path} entre sus archivos"),
                    format!("{path} was not found among its files"),
                )
            }
            Hold::NoProgram(program) => {
                let program = clean::text(program);
                self.pick(
                    format!(
                        "no se encuentra el programa «{program}» en las carpetas del sistema \
                        (/usr). Los de tu carpeta personal no se usan"
                    ),
                    format!(
                        "the program \"{program}\" was not found in the folders of the system \
                        (/usr). The ones in your home folder are not used"
                    ),
                )
            }
            Hold::Fetch(trouble) => self.fetch_trouble(trouble),
            Hold::New => self.pick(
                format!(
                    "nadie lo ha aprobado en este equipo. Míralo con «stardome approve {name}»"
                ),
                format!(
                    "nobody has approved it on this computer. Look at it with \"stardome approve \
                    {name}\""
                ),
            ),
            Hold::Changed(_) => self.pick(
                format!("ha cambiado desde que se aprobó. Míralo con «stardome approve {name}»"),
                format!(
                    "it changed since it was approved. Look at it with \"stardome approve {name}\""
                ),
            ),
        };
        self.pick(format!("no se ha ejecutado: {why}"), format!("it did not run: {why}"))
    }

    fn obstacle_of_pieces(self, obstacle: &Obstacle) -> String {
        match obstacle {
            Obstacle::Problem(problem) => self.problem(problem),
            Obstacle::Link(path) => {
                let path = path.shown();
                self.pick(
                    format!("{path} es un enlace o no es un archivo normal"),
                    format!("{path} is a link or not a regular file"),
                )
            }
            Obstacle::Unread(path, reason) => format!("{}: {}", path.shown(), self.reason(reason)),
            Obstacle::TooMany(most) => self.pick(
                format!("su orden y «files» abarcan más de {most} archivos"),
                format!("its command and \"files\" cover more than {most} files"),
            ),
            Obstacle::TooLarge(largest) => {
                let largest = size(*largest);
                self.pick(
                    format!("sus archivos pasan de {largest}"),
                    format!("its files are larger than {largest}"),
                )
            }
        }
    }

    pub(super) fn not_run(self, trouble: &Trouble) -> String {
        let detail = |detail: &str| match detail.trim() {
            "" => String::new(),
            detail => format!(": {}", clean::text(detail)),
        };
        match trouble {
            Trouble::Lack(lack) => self.lack(lack),
            Trouble::Files(why) => {
                let why = detail(why);
                self.pick(
                    format!("no se han podido preparar sus archivos{why}"),
                    format!("its files could not be prepared{why}"),
                )
            }
            Trouble::Start(why) => {
                let why = detail(why);
                self.pick(
                    format!("no se ha podido aislar y no se ha ejecutado{why}"),
                    format!("it could not be isolated and did not run{why}"),
                )
            }
            Trouble::Network(why) => {
                let why = detail(why);
                self.pick(
                    format!("no se ha podido limitar su red y no se ha ejecutado{why}"),
                    format!("its network could not be limited and it did not run{why}"),
                )
            }
            Trouble::Limits => self
                .pick(
                    "el sistema no aplica los límites de memoria y procesos, y no se ha ejecutado",
                    "the system does not apply the limits of memory and processes, and it did not \
                    run",
                )
                .to_string(),
            Trouble::Slow => self.pick("se ha acabado el tiempo", "it ran out of time").to_string(),
            Trouble::Endless => {
                let most = size(LARGEST_ANSWER as u64);
                self.pick(format!("ha escrito más de {most}"), format!("it wrote more than {most}"))
            }
            Trouble::Stopped => {
                let memory = size(MEMORY);
                self.pick(
                    format!("el sistema lo ha parado; puede haber pasado de {memory} de memoria"),
                    format!("the system stopped it; it may have used more than {memory} of memory"),
                )
            }
            Trouble::Code(code, why) => {
                let why = detail(why);
                self.pick(
                    format!("ha terminado con el código {code}{why}"),
                    format!("it ended with code {code}{why}"),
                )
            }
        }
    }

    pub(super) fn odd_answer(self, trouble: &Odd) -> String {
        match trouble {
            Odd::NotJson => self
                .pick("su respuesta no es JSON válido", "its answer is not valid JSON")
                .to_string(),
            Odd::NotSarif => self
                .pick("su respuesta no es SARIF 2.1.0", "its answer is not SARIF 2.1.0")
                .to_string(),
            Odd::Failed(why) => {
                let why = if why.is_empty() { String::new() } else { format!(": {why}") };
                self.pick(
                    format!("dice que no ha podido terminar{why}"),
                    format!("it says that it could not finish{why}"),
                )
            }
        }
    }

    pub(super) fn says(self, module: &str, text: &str) -> String {
        self.pick(
            format!("Según el módulo {module}: {text}"),
            format!("The module {module} says: {text}"),
        )
    }

    pub(super) fn look_yourself(self, module: &str) -> String {
        self.pick(
            format!("mira lo que señala {module}, que no ha dicho cómo arreglarlo."),
            format!("look at what {module} points at; it did not say how to fix it."),
        )
    }

    pub(super) fn lost_places(self, count: usize) -> String {
        self.pick(
            format!("avisos en archivos que no se le dieron, y que no se enseñan: {count}"),
            format!("findings in files that it was not given, which are not shown: {count}"),
        )
    }

    pub(super) fn too_many_findings(self, left: usize, most: usize) -> String {
        self.pick(
            format!("da más de {most} avisos; no se enseñan los otros {left}"),
            format!("it gives more than {most} findings; the other {left} are not shown"),
        )
    }

    pub(super) fn not_given(self) -> &'static str {
        self.pick("su nombre no se puede pasar al módulo", "its name cannot be given to the module")
    }

    pub(super) fn refused(self, name: &str, refused: &Refused) -> Option<String> {
        let one = |(place, why): &(String, Why)| {
            let why = match why {
                Why::NotListed => self.pick("no está en su lista", "not in its list"),
                Why::NotSecure => self.pick("no era HTTPS", "it was not HTTPS"),
                Why::Nearby => self.pick(
                    "lleva a este equipo o a una red local",
                    "it leads to this computer or to a local network",
                ),
                Why::OtherName => self.pick(
                    "pedido dentro de la conexión a otro sitio",
                    "asked for inside the connection to another site",
                ),
                Why::HiddenName => {
                    self.pick("la conexión escondía su nombre", "the connection hid its name")
                }
                Why::Odd => {
                    self.pick("petición que no se entiende", "a request that is not understood")
                }
            };
            match place.is_empty() {
                true => why.to_string(),
                false => format!("{} ({why})", clean::text(place)),
            }
        };
        let mut list: Vec<_> = refused.seen.iter().map(one).collect();
        if refused.more > 0 {
            let more = refused.more;
            list.push(self.pick(format!("{more} intentos más"), format!("{more} more attempts")));
        }
        let list = list.join(", ");
        (!list.is_empty()).then(|| {
            self.pick(
                format!("Conexiones que se han negado al módulo {name}: {list}."),
                format!("Connections refused to the module {name}: {list}."),
            )
        })
    }

    pub(super) fn new_approval(self, name: &str) -> String {
        self.pick(
            format!(
                "El módulo {name} se ha aprobado hoy en este equipo. Si no has sido tú, usa \
                «stardome revoke {name}»."
            ),
            format!(
                "The module {name} was approved today on this computer. If it was not you, use \
                \"stardome revoke {name}\"."
            ),
        )
    }

    pub(super) fn own_modules(self, states: &[Value]) -> String {
        if states.is_empty() {
            return self
                .pick(
                    "Este proyecto no tiene módulos propios.\n",
                    "This project has no modules of its own.\n",
                )
                .to_string();
        }
        let one = |one: &Value| {
            let name = one["name"].as_str().unwrap_or_default();
            let place = match one["inBase"] == true {
                true => "",
                false => {
                    self.pick(" (todavía no en la rama base)", " (not in the base branch yet)")
                }
            };
            match (one["text"].as_str(), one["since"].as_str()) {
                (Some(text), _) => format!("{name}{place}: {text}\n"),
                (None, since) => {
                    let since = since.unwrap_or_default();
                    self.pick(
                        format!("{name}{place}: aprobado el {since}\n"),
                        format!("{name}{place}: approved on {since}\n"),
                    )
                }
            }
        };
        states.iter().map(one).collect()
    }

    pub(super) fn warnings(self, offer: &Offer) -> Vec<String> {
        let ready = offer.ready;
        let mut warnings = Vec::new();
        if let Some(sites) = ready.own.network.sites() {
            let sites = sites.join(", ");
            warnings.push(self.pick(
                format!(
                    "Quien esté detrás de estos nombres recibe lo que el módulo envíe, que puede \
                    ser el código que revisa: {sites}. Y puede devolverle cosas que ejecute y que \
                    nadie puede enseñarte ahora."
                ),
                format!(
                    "Whoever is behind these names receives what the module sends, which can be \
                    the code it reviews: {sites}. And can answer with things that it runs and \
                    that nobody can show you now."
                ),
            ));
        }
        if ready.own.network == Network::Open {
            warnings.push(
                self.pick(
                    "Tiene toda la red: puede enviar fuera el código que revisa, y descargar y ejecutar \
                    otras cosas que nadie puede enseñarte ahora.",
                    "It has the whole network: it can send away the code it reviews, and download and run \
                    other things that nobody can show you now.",
                )
                .to_string(),
            );
        }
        warnings.push(
            self.pick(
                "No se puede saber todo lo que ejecuta: puede usar cualquier programa instalado \
                en el sistema (/usr), que no cuenta para esta aprobación, y tratar como código \
                los archivos que revisa.",
                "There is no way to know everything it runs: it can use any program installed in \
                the system (/usr), which this approval does not cover, and treat the files it \
                reviews as code.",
            )
            .to_string(),
        );
        warnings.push(
            self.pick(
                "Lo que diga es suyo: puede callarse un problema o inventarlo.",
                "What it says is its own: it can keep a problem quiet or make it up.",
            )
            .to_string(),
        );
        if !ready.left_out.is_empty() {
            let list = self.paths(&ready.left_out);
            warnings.push(self.pick(
                format!("Estos enlaces o submódulos no se le dan: {list}."),
                format!("These links or submodules are not given to it: {list}."),
            ));
        }
        warnings
    }

    fn paths(self, paths: &[RepoPath]) -> String {
        self.some(&paths.iter().map(RepoPath::shown).collect::<Vec<_>>())
    }

    fn some(self, names: &[String]) -> String {
        let shown = names.iter().take(MENTIONED).cloned().collect::<Vec<_>>().join(", ");
        match names.len().saturating_sub(MENTIONED) {
            0 => shown,
            more => self.pick(format!("{shown} y {more} más"), format!("{shown} and {more} more")),
        }
    }

    pub(super) fn offered(self, offer: &Offer) -> String {
        let Offer { ready, is_in_base, has_base, url, changed, code } = offer;
        let own = &ready.own;
        let name = &own.name;
        let mut lines = vec![name.clone(), String::new()];
        let mut tell = |title: &str, text: String| lines.push(format!("{title}: {text}"));
        let origin = match (&own.source, url) {
            (Source::Git { commit, .. }, Some(url)) => {
                format!("{}, commit {commit}", clean::text(url))
            }
            _ if !has_base => {
                self.pick("los archivos de tu carpeta", "the files of your folder").to_string()
            }
            _ if *is_in_base => self
                .pick("los archivos de la rama base", "the files of the base branch")
                .to_string(),
            _ => self
                .pick(
                    "los archivos de tu carpeta, que todavía no están en la rama base",
                    "the files of your folder, which are not in the base branch yet",
                )
                .to_string(),
        };
        tell(self.pick("De dónde viene", "Where it comes from"), origin);
        let quoted = |word: &String| match word.contains(char::is_whitespace) {
            true => format!("\"{}\"", clean::text(word)),
            false => clean::text(word),
        };
        let command = ready.command.iter().map(quoted).collect::<Vec<_>>().join(" ");
        tell(self.pick("Qué ejecuta", "What it runs"), command);
        if let Some(program) = &ready.program {
            tell(
                self.pick("Programa", "Program"),
                clean::text(&program.real.display().to_string()),
            );
        }
        let paths: Vec<_> = ready.pieces.iter().map(|(path, _)| path.clone()).collect();
        let bytes = ready.pieces.iter().map(|(_, bytes)| bytes.len() as u64).sum();
        let files = match paths.is_empty() {
            true => self.pick("ninguno", "none").to_string(),
            false => format!("{} ({})", self.paths(&paths), size(bytes)),
        };
        tell(self.pick("Sus archivos", "Its files"), files);
        if let Some(changed) = changed {
            let part = |part: &String| match &part[..] {
                "source" => self.pick("la versión de Git", "the version in Git"),
                "command" => self.pick("la orden", "the command"),
                "program" => self.pick("el programa", "the program"),
                "network" => self.pick("la red", "the network"),
                "in" => self.pick("lo que lee", "what it reads"),
                _ => self.pick("sus archivos", "its files"),
            };
            let parts = changed.parts.iter().flatten().map(part).collect::<Vec<_>>().join(", ");
            let list = match (changed.files.is_empty(), parts.is_empty()) {
                (true, true) => self
                    .pick(
                        "se aprobó con una versión anterior de Stardome, que no apuntaba todo",
                        "it was approved with an earlier Stardome, which did not note everything",
                    )
                    .to_string(),
                (true, false) => parts,
                (false, true) => self.some(&changed.files),
                (false, false) => format!("{parts} ({})", self.some(&changed.files)),
            };
            tell(self.pick("Qué ha cambiado", "What changed"), list);
        }
        let places: Vec<_> = own.places.iter().map(|(text, _)| clean::text(text)).collect();
        let reads = match places.is_empty() {
            true => self.pick("los archivos que se revisan", "the files under review").to_string(),
            false => self.some(&places),
        };
        tell(self.pick("Qué lee", "What it reads"), reads);
        let network = match &own.network {
            Network::None => "no".to_string(),
            Network::Sites(sites) => {
                let sites = sites.join(", ");
                self.pick(format!("solo {sites}, por HTTPS"), format!("only {sites}, over HTTPS"))
            }
            Network::Open => self.pick("sí, todo internet", "yes, the whole internet").to_string(),
        };
        tell(self.pick("Red", "Network"), network);
        let memory = size(MEMORY);
        tell(
            self.pick("Límites", "Limits"),
            self.pick(
                format!(
                    "aislado, sin tu carpeta personal ni tus variables, {memory} de memoria, \
                    {TASKS} procesos y el tiempo de la revisión"
                ),
                format!(
                    "isolated, without your home folder or your variables, {memory} of memory, \
                    {TASKS} processes and the time of the review"
                ),
            ),
        );
        lines.push(String::new());
        lines.extend(self.warnings(offer));
        lines.push(String::new());
        lines.push(self.pick(
            format!("Para aprobar justo esto:\n  stardome approve {name} --confirm {code}"),
            format!("To approve exactly this:\n  stardome approve {name} --confirm {code}"),
        ));
        lines.join("\n") + "\n"
    }

    pub(super) fn approved(self, name: &str, is_in_base: bool) -> String {
        match is_in_base {
            true => self.pick(
                format!("{name} está aprobado en este equipo. Si cambia algo, se volverá a pedir."),
                format!("{name} is approved on this computer. If anything changes, it will be asked again."),
            ),
            false => self.pick(
                format!(
                    "{name} está aprobado en este equipo. Se ejecutará cuando su configuración \
                    llegue a la rama base."
                ),
                format!(
                    "{name} is approved on this computer. It will run once its settings reach the \
                    base branch."
                ),
            ),
        }
    }

    pub(super) fn revoked(self, name: &str) -> String {
        let name = clean::text(name);
        self.pick(
            format!("{name} ya no está aprobado en este equipo.\n"),
            format!("{name} is no longer approved on this computer.\n"),
        )
    }

    pub(super) fn brought(self, names: &[String]) -> String {
        let list = names.join(", ");
        match names.is_empty() {
            true => self
                .pick("No faltaba ningún módulo.\n", "No module was missing.\n")
                .to_string(),
            false => self.pick(
                format!("Traídos, sin ejecutar nada: {list}. Míralos con «stardome approve».\n"),
                format!("Brought, without running anything: {list}. Look at them with \"stardome approve\".\n"),
            ),
        }
    }

    pub(super) fn added(self, name: &str, url: &str, commit: &str) -> String {
        let url = clean::text(url);
        self.pick(
            format!(
                "{name} viene de {url}, commit {commit}. No se ha ejecutado nada.\n\
                Está apuntado en stardome.toml y contará cuando llegue a la rama base.\n\
                Para verlo y aprobarlo: stardome approve {name}\n"
            ),
            format!(
                "{name} comes from {url}, commit {commit}. Nothing was run.\n\
                It is written in stardome.toml and will count once it reaches the base branch.\n\
                To look at it and approve it: stardome approve {name}\n"
            ),
        )
    }

    pub(crate) fn foreign_rule(self, rule: &str, module: &str) -> String {
        let (rule, module) = (clean::text(rule), clean::text(module));
        self.pick(
            format!(
                "{rule}\n\nEs del módulo {module}, propio de este proyecto. Stardome no sabe qué \
                busca: lo explica el módulo en cada aviso.\n"
            ),
            format!(
                "{rule}\n\nIt belongs to {module}, a module of this project. Stardome does not \
                know what it looks for: the module explains it in each finding.\n"
            ),
        )
    }
}
