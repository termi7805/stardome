use super::access::Lost;
use super::{Fact, Weak};
use crate::clean;
use crate::texts::Lang;

impl Lang {
    pub(super) fn defense(self, fact: &Fact) -> (String, &'static str) {
        let Fact { weak, now, before, credentials, .. } = fact;
        let what = match weak {
            Weak::Certificate => self.pick(
                "Se conecta sin comprobar el certificado del otro equipo: cualquiera en medio puede leer o cambiar los datos",
                "It connects without checking the certificate of the other side: anyone in between can read or change the data",
            ),
            Weak::Origin if *credentials => self.pick(
                "Cualquier web puede hacer peticiones con la sesión del usuario y leer la respuesta",
                "Any website can make requests with the session of the user and read the answer",
            ),
            Weak::Origin => self.pick(
                "Cualquier web puede leer las respuestas de este servidor",
                "Any website can read the answers of this server",
            ),
            Weak::Forgery => self.pick(
                "Se quita la protección contra peticiones falsas desde otra web (CSRF)",
                "The protection against forged requests from another website (CSRF) is off",
            ),
            Weak::Signature => self.pick(
                "El token se acepta sin comprobar su firma o su caducidad: se puede falsificar",
                "The token is accepted without checking its signature or its expiry: it can be forged",
            ),
            Weak::Cookie => self.pick(
                "La cookie pierde una protección: otros programas o quien esté en la red pueden leerla",
                "The cookie loses a protection: other scripts or someone in the network can read it",
            ),
            Weak::Transport => self.pick(
                "Ya no se obliga a usar una conexión cifrada (HTTPS)",
                "An encrypted connection (HTTPS) is no longer required",
            ),
            Weak::Debug => self.pick(
                "Se activa el modo de depuración, que enseña datos internos cuando algo falla",
                "Debug mode is on, which shows internal data when something fails",
            ),
            Weak::Headers => self.pick(
                "Se quita una cabecera que protege a quien usa la web",
                "A header that protects the users of the website is off",
            ),
            Weak::Mode => self.pick(
                "Cualquier usuario del equipo puede cambiar ese archivo o carpeta",
                "Any user of the computer can change that file or folder",
            ),
        };
        let default = match weak {
            Weak::Certificate => self.pick(
                "Lo normal, si no se toca, es comprobarlo",
                "If nothing is said, it is checked",
            ),
            Weak::Origin => self.pick(
                "Lo normal, si no se toca, es que el navegador lo impida",
                "If nothing is said, the browser prevents it",
            ),
            Weak::Forgery | Weak::Signature => self.pick(
                "Lo normal, si no se toca, es que esté activa",
                "If nothing is said, it is on",
            ),
            _ => self.pick("Lo normal es que solo pueda su dueño", "Usually only its owner can"),
        };
        let text = match before {
            Some(before) => self.pick(
                format!("{what}. Antes: «{before}». Ahora: «{now}»."),
                format!("{what}. Before: \"{before}\". Now: \"{now}\"."),
            ),
            None => self.pick(
                format!("{what}. {default}; aquí se añade «{now}»."),
                format!("{what}. {default}; here \"{now}\" is added."),
            ),
        };
        let fix = match weak {
            Weak::Certificate => self.pick(
                "quítalo. Si el servidor usa un certificado propio, indica su autoridad (CA) en vez de aceptar cualquiera.",
                "remove it. If the server uses its own certificate, give its authority (CA) instead of accepting any.",
            ),
            Weak::Origin => self.pick(
                "pon la lista de webs que lo necesitan. Si es una API pública y sin sesión, puede ser correcto.",
                "list the websites that need it. If it is a public API without sessions, it may be right.",
            ),
            Weak::Forgery => self.pick(
                "vuelve a activarla. Si solo entra otro programa, comprueba su firma o su clave; una API sin cookies no la necesita.",
                "turn it on again. If only another program calls it, check its signature or key; an API without cookies does not need it.",
            ),
            Weak::Signature => self.pick(
                "comprueba siempre la firma y la caducidad antes de fiarte del contenido.",
                "always check the signature and the expiry before trusting the content.",
            ),
            Weak::Mode => self.pick(
                "da solo los permisos que hagan falta, como 644 o 755.",
                "give only the permissions that are needed, such as 644 or 755.",
            ),
            _ => self.pick(
                "déjalo como estaba. Si solo hace falta para desarrollar, ponlo en una configuración aparte.",
                "leave it as it was. If it is only needed for development, put it in separate settings.",
            ),
        };
        (text, fix)
    }

    pub(super) fn access(self, lost: &Lost, softer: bool) -> (String, &'static str) {
        let mut text = match lost {
            Lost::Unit { shown, guard, open } => {
                let (shown, guard) = (clean::text(shown), clean::text(guard));
                let now = match open {
                    true => self.pick("ahora se abre a cualquiera", "now it is open to anyone"),
                    false => self.pick("ahora no se ve ninguna", "now none is seen"),
                };
                self.pick(
                    format!(
                        "Antes, «{shown}» tenía una comprobación de acceso («{guard}»); {now}."
                    ),
                    format!("Before, \"{shown}\" had an access check (\"{guard}\"); {now}."),
                )
            }
            Lost::Broad { name, access: true } => {
                let name = clean::text(name);
                self.pick(
                    format!("Antes, «{name}» comprobaba el acceso a todo lo de este archivo o grupo; ahora no está."),
                    format!("Before, \"{name}\" checked the access to everything in this file or group; now it is gone."),
                )
            }
            Lost::Broad { name, .. } => {
                let name = clean::text(name);
                self.pick(
                    format!("Antes, «{name}» protegía todas las peticiones; ahora no está."),
                    format!("Before, \"{name}\" protected every request; now it is gone."),
                )
            }
        };
        if softer {
            text += self.pick(
                " Hay otra comprobación más general, pero puede no cubrir lo mismo.",
                " There is another, more general check, but it may not cover the same.",
            );
        }
        let fix = self.pick(
            "vuelve a ponerla, o asegúrate de que otra parte del código impide entrar a quien no debe.",
            "put it back, or make sure that another part of the code keeps out those who should not enter.",
        );
        (text, fix)
    }
}
