use super::{Danger, Fact, Loose};
use crate::clean;
use crate::texts::Lang;

impl Lang {
    pub(super) fn environment(self, fact: &Fact) -> (String, &'static str) {
        match fact {
            Fact::Command { danger, what, serious } => self.command(*danger, what, *serious),
            Fact::Permission { scope, before, minor, limited } => {
                let scope = clean::text(scope);
                let now = match &scope[..] {
                    "*" => self.pick(
                        "Las tareas de este archivo pueden cambiarlo todo en el repositorio (write-all)".to_string(),
                        "The jobs of this file can change everything in the repository (write-all)".to_string(),
                    ),
                    "id-token" => self.pick(
                        "El flujo ahora puede identificarse ante otros servicios, como la nube o un registro de paquetes («id-token»)".to_string(),
                        "The workflow can now identify itself to other services, such as the cloud or a package registry (\"id-token\")".to_string(),
                    ),
                    _ if *minor => self.pick(
                        format!("Una tarea nueva puede escribir en «{scope}»"),
                        format!("A new job can write to \"{scope}\""),
                    ),
                    _ => self.pick(
                        format!("El flujo ahora puede escribir en «{scope}»"),
                        format!("The workflow can now write to \"{scope}\""),
                    ),
                };
                let was = match before {
                    Some(before) => {
                        let before = clean::text(before);
                        self.pick(format!("Antes: «{before}»."), format!("Before: \"{before}\"."))
                    }
                    None if *limited => self.pick(
                        "Antes no tenía ese permiso.".to_string(),
                        "Before, it did not have that permission.".to_string(),
                    ),
                    None => self.pick(
                        "Antes no pedía ninguno.".to_string(),
                        "Before, it asked for none.".to_string(),
                    ),
                };
                (
                    format!("{now}. {was}"),
                    self.pick(
                        "da ese permiso solo a la tarea que lo use, y ninguno si no hace falta.",
                        "give that permission only to the job that uses it, and none if it is not needed.",
                    ),
                )
            }
            Fact::PermissionsGone => (
                self.pick(
                    "Antes, este bloque limitaba lo que puede hacer el flujo. Sin él se usan los permisos por defecto del repositorio, que pueden incluir escribir.",
                    "Before, this block limited what the workflow can do. Without it, the default permissions of the repository are used, which may include writing.",
                ).to_string(),
                self.pick(
                    "vuelve a poner «permissions» con lo mínimo, como «contents: read».",
                    "put \"permissions\" back with the minimum, such as \"contents: read\".",
                ),
            ),
            Fact::Trigger { name, runs } => {
                let name = clean::text(name);
                let text = match runs {
                    true => self.pick(
                        format!("Con «{name}», el flujo tiene las claves del repositorio, y aquí descarga el código de quien propone el cambio. Antes no se juntaban las dos cosas: un desconocido podría ejecutar su código con esas claves."),
                        format!("With \"{name}\", the workflow has the keys of the repository, and here it downloads the code of whoever proposes the change. Before, both things did not go together: a stranger could run their code with those keys."),
                    ),
                    false => self.pick(
                        format!("El flujo ahora se ejecuta con «{name}»: tiene las claves del repositorio aunque el cambio venga de un desconocido. Antes no era así."),
                        format!("The workflow now runs on \"{name}\": it has the keys of the repository even if the change comes from a stranger. Before, it did not."),
                    ),
                };
                (
                    text,
                    self.pick(
                        "usa «pull_request» para compilar o probar. Si necesitas las claves, no descargues ni ejecutes el código propuesto en ese flujo.",
                        "use \"pull_request\" to build or test. If you need the keys, do not download or run the proposed code in that workflow.",
                    ),
                )
            }
            Fact::Injected { what, serious } => {
                let who = match serious {
                    true => self.pick("Cualquiera", "Anyone"),
                    false => self.pick("Quien propone el cambio", "Whoever proposes the change"),
                };
                (
                    self.pick(
                        format!("{who} puede escribir ese texto, y aquí se mete tal cual en una orden: «{what}». Puede ejecutar lo que quiera. Antes no estaba en ninguna orden de este archivo."),
                        format!("{who} can write that text, and here it goes as it is into a command: \"{what}\". They can run whatever they want. Before, it was not in any command of this file."),
                    ),
                    self.pick(
                        "ponlo en una variable con «env:» y usa \"$VARIABLE\" en la orden.",
                        "put it in a variable with \"env:\" and use \"$VARIABLE\" in the command.",
                    ),
                )
            }
            Fact::Unpinned { before, now } => (
                self.pick(
                    format!("Antes se usaba una copia exacta («{before}»). Ahora es una etiqueta («{now}»), y su contenido puede cambiar sin que lo veas."),
                    format!("Before, an exact copy was used (\"{before}\"). Now it is a tag (\"{now}\"), and its content can change without you seeing it."),
                ),
                self.pick(
                    "vuelve a fijar la versión con su identificador completo.",
                    "pin the version again with its full identifier.",
                ),
            ),
            Fact::RootUser { before } => (
                self.pick(
                    format!("Antes, el programa corría con el usuario «{before}»; ahora, como administrador (root)."),
                    format!("Before, the program ran as the user \"{before}\"; now, as administrator (root)."),
                ),
                self.pick(
                    "vuelve a poner «USER» con un usuario sin privilegios en la última etapa.",
                    "put \"USER\" back with an unprivileged user in the last stage.",
                ),
            ),
            Fact::Isolation { loose, what, new, .. } => {
                let now = match loose {
                    Loose::Privileged => self.pick("puede controlar todo el equipo que lo ejecuta", "can control the whole computer that runs it"),
                    Loose::Escalation => self.pick("puede conseguir más permisos de los que tiene", "can get more permissions than it has"),
                    Loose::Host => self.pick("comparte la red o los procesos del equipo", "shares the network or the processes of the computer"),
                    Loose::Unconfined => self.pick("pierde el filtro de lo que puede pedir al sistema", "loses the filter of what it can ask the system"),
                    Loose::Root => self.pick("corre como administrador (root)", "runs as administrator (root)"),
                    Loose::Disk => self.pick("ve todo el disco del equipo", "sees the whole disk of the computer"),
                    Loose::Socket => self.pick("puede dar órdenes a Docker, que equivale a controlar el equipo", "can give orders to Docker, which amounts to controlling the computer"),
                    Loose::Capability => self.pick("tiene permisos propios del administrador", "has permissions of the administrator"),
                };
                let was = match new {
                    true => self.pick("Es nuevo; si no se dice nada, no lo tiene.", "It is new; if nothing is said, it does not have that."),
                    false => self.pick("Antes no lo tenía.", "Before, it did not have that."),
                };
                (
                    self.pick(
                        format!("El contenedor {now}: «{what}». {was}"),
                        format!("The container {now}: \"{what}\". {was}"),
                    ),
                    self.pick(
                        "quítalo. Si hace falta, da solo el permiso concreto que use.",
                        "remove it. If it is needed, give only the specific permission that it uses.",
                    ),
                )
            }
            Fact::WallGone { wall, place } => {
                let place = clean::text(place);
                (
                    self.pick(
                        format!("Antes, «{wall}» limitaba lo que puede hacer el contenedor «{place}»; ahora no está."),
                        format!("Before, \"{wall}\" limited what the container \"{place}\" can do; now it is gone."),
                    ),
                    self.pick(
                        "vuelve a ponerlo. Si algo falla con él, corrige solo eso.",
                        "put it back. If something fails with it, fix only that.",
                    ),
                )
            }
            Fact::Port { before, now } => (
                self.pick(
                    format!("Antes, el puerto solo se veía desde este equipo («{before}»). Ahora se ve desde toda la red («{now}»)."),
                    format!("Before, the port was only visible from this computer (\"{before}\"). Now it is visible from the whole network (\"{now}\")."),
                ),
                self.pick(
                    "deja «127.0.0.1:» delante si nadie más tiene que entrar.",
                    "keep \"127.0.0.1:\" in front if nobody else has to enter.",
                ),
            ),
            Fact::Cluster { admin, .. } => {
                let what = match admin {
                    true => self.pick("Da el control de todo el clúster (cluster-admin)", "It gives control of the whole cluster (cluster-admin)"),
                    false => self.pick("Permite cualquier acción sobre esos recursos del clúster («*»)", "It allows any action on those resources of the cluster (\"*\")"),
                };
                (
                    self.pick(format!("{what}. Antes no lo daba."), format!("{what}. Before, it did not.")),
                    self.pick(
                        "pon solo las acciones y los recursos que se usan.",
                        "list only the actions and resources that are used.",
                    ),
                )
            }
            Fact::InstallScript { name, changed, risky } => {
                let was = match changed {
                    true => self.pick("Antes hacía otra cosa", "Before, it did something else"),
                    false => self.pick("Antes no se ejecutaba nada en ese momento", "Before, nothing ran at that point"),
                };
                let what = match risky {
                    true => self.pick(
                        "Al instalar el proyecto se ejecuta solo un programa que descarga o ejecuta código de fuera",
                        "When the project is installed, a program that downloads or runs outside code runs by itself",
                    ),
                    false => self.pick(
                        "Al instalar el proyecto se ejecuta solo un programa",
                        "When the project is installed, a program runs by itself",
                    ),
                };
                (format!("{what} (\"{name}\"). {was}."), self.install_fix())
            }
            Fact::Program { name, what } => (
                self.pick(
                    format!("«{name}» se ejecuta solo al instalar o compilar, y ahora lanza programas o usa la red («{what}»). Antes no lo hacía."),
                    format!("\"{name}\" runs by itself when installing or building, and now it starts programs or uses the network (\"{what}\"). Before, it did not."),
                ),
                self.install_fix(),
            ),
            Fact::ScriptsOn => (
                self.pick(
                    "Antes, los paquetes no podían ejecutar programas al instalarse; ahora sí.",
                    "Before, packages could not run programs when installed; now they can.",
                ).to_string(),
                self.pick(
                    "vuelve a impedirlo y permite solo los paquetes que lo necesiten.",
                    "prevent it again and allow only the packages that need it.",
                ),
            ),
        }
    }

    fn install_fix(self) -> &'static str {
        self.pick(
            "mira qué hace antes de instalar. Si no hace falta en ese momento, ponlo en una orden aparte.",
            "look at what it does before installing. If it is not needed at that point, make it a separate command.",
        )
    }

    fn command(self, danger: Danger, what: &str, serious: bool) -> (String, &'static str) {
        let plain = |text: &str| text.to_string();
        match danger {
            Danger::Piped => (
                plain(match serious {
                    true => self.pick(
                        "Descarga un programa sin conexión segura y lo ejecuta sin mirarlo: quien esté en la red puede cambiarlo. Antes no se hacía.",
                        "It downloads a program without a secure connection and runs it without looking at it: someone in the network can change it. Before, this was not done.",
                    ),
                    false => self.pick(
                        "Descarga un programa y lo ejecuta sin comprobar que es el esperado. Antes no se hacía.",
                        "It downloads a program and runs it without checking that it is the expected one. Before, this was not done.",
                    ),
                }),
                self.pick(
                    "guárdalo en un archivo, comprueba su suma SHA-256 y ejecútalo después.",
                    "save it to a file, check its SHA-256 sum and run it afterwards.",
                ),
            ),
            Danger::Unchecked => (
                plain(self.pick(
                    "Descarga sin comprobar el certificado del servidor: quien esté en la red puede cambiar lo que llega. Lo normal, si no se toca, es comprobarlo.",
                    "It downloads without checking the certificate of the server: someone in the network can change what arrives. If nothing is said, it is checked.",
                )),
                self.pick(
                    "quita esa opción. Si el servidor usa un certificado propio, indica su autoridad (CA).",
                    "remove that option. If the server uses its own certificate, give its authority (CA).",
                ),
            ),
            Danger::Setting => (
                self.pick(
                    format!("Se apaga la comprobación de lo que se descarga: «{what}». Lo normal, si no se toca, es que esté activa."),
                    format!("The check of what is downloaded is turned off: \"{what}\". If nothing is said, it is on."),
                ),
                self.pick(
                    "quítalo y arregla el certificado o la firma que falla.",
                    "remove it and fix the certificate or signature that fails.",
                ),
            ),
            Danger::Host => (
                plain(self.pick(
                    "SSH se conecta sin comprobar que el equipo es el de siempre. Lo normal, si no se toca, es comprobarlo.",
                    "SSH connects without checking that the computer is the usual one. If nothing is said, it is checked.",
                )),
                self.pick(
                    "guarda la clave del equipo en «known_hosts».",
                    "save the key of the computer in \"known_hosts\".",
                ),
            ),
            Danger::Mode => (
                self.pick(
                    format!("Cualquier usuario podrá cambiar esos archivos: «{what}». Antes no se daba ese permiso aquí."),
                    format!("Any user will be able to change those files: \"{what}\". Before, that permission was not given here."),
                ),
                self.pick(
                    "da solo los permisos que hagan falta, como 644 o 755, o cambia el dueño.",
                    "give only the permissions that are needed, such as 644 or 755, or change the owner.",
                ),
            ),
            Danger::Setuid => (
                self.pick(
                    format!("Ese programa correrá con los permisos de su dueño, lo use quien lo use: «{what}». Antes no se daba ese permiso aquí."),
                    format!("That program will run with the permissions of its owner, whoever uses it: \"{what}\". Before, that permission was not given here."),
                ),
                self.pick("quítalo si no es imprescindible.", "remove it unless it is essential."),
            ),
            Danger::Sudo => (
                self.pick(
                    format!("Permite actuar como administrador sin contraseña: «{what}». Antes no se daba ese permiso aquí."),
                    format!("It allows acting as administrator without a password: \"{what}\". Before, that permission was not given here."),
                ),
                self.pick(
                    "limítalo a la orden concreta que haga falta.",
                    "limit it to the specific command that is needed.",
                ),
            ),
        }
    }
}
