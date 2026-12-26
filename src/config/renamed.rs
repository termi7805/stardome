use super::PREFIX;

const SETTINGS: [(&str, &str); 8] = [
    ("perfil", "profile"),
    ("modulos", "modules"),
    ("excepciones", "exceptions"),
    ("reglas", "rules"),
    ("en", "in"),
    ("modulo", "module"),
    ("regla", "rule"),
    ("accion", "action"),
];

const PROFILES: [(&str, &str); 4] = [
    ("basico", "basic"),
    ("básico", "basic"),
    ("recomendado", "recommended"),
    ("estricto", "strict"),
];

const ACTIONS: [(&str, &str); 3] = [("bloquea", "block"), ("avisa", "warn"), ("no", "off")];

pub const NAMES: [(&str, &str); 41] = [
    ("claves", "stardome:secrets"),
    ("trampas", "stardome:traps"),
    ("agentes", "stardome:agents"),
    ("dependencias", "stardome:dependencies"),
    ("defensas", "stardome:defenses"),
    ("entorno", "stardome:environment"),
    ("patrones", "stardome:patterns"),
    ("paquetes", "stardome:packages"),
    ("configuracion", "configuration"),
    ("claves/clave-en-codigo", "stardome:secrets/hardcoded-secret"),
    ("claves/posible-clave", "stardome:secrets/possible-secret"),
    ("trampas/prueba-borrada", "stardome:traps/removed-test"),
    ("trampas/prueba-desactivada", "stardome:traps/disabled-test"),
    ("trampas/prueba-vacia", "stardome:traps/empty-test"),
    ("trampas/prueba-en-exclusiva", "stardome:traps/focused-test"),
    ("trampas/comprobacion-eliminada", "stardome:traps/removed-check"),
    ("trampas/comprobacion-trivial", "stardome:traps/trivial-check"),
    ("trampas/comprobacion-anulada", "stardome:traps/voided-check"),
    ("trampas/aviso-silenciado", "stardome:traps/silenced-warning"),
    ("trampas/archivo-silenciado", "stardome:traps/silenced-file"),
    ("trampas/seguridad-silenciada", "stardome:traps/silenced-security"),
    ("trampas/regla-desactivada", "stardome:traps/disabled-rule"),
    ("trampas/error-ignorado", "stardome:traps/swallowed-error"),
    ("trampas/verificacion-anulada", "stardome:traps/voided-verification"),
    ("trampas/verificacion-eliminada", "stardome:traps/removed-verification"),
    ("trampas/cobertura-rebajada", "stardome:traps/lowered-coverage"),
    ("agentes/instrucciones-cambiadas", "stardome:agents/changed-instructions"),
    ("agentes/programa-cambiado", "stardome:agents/changed-program"),
    ("agentes/permiso-ampliado", "stardome:agents/widened-permission"),
    ("agentes/modo-sin-preguntas", "stardome:agents/unattended-mode"),
    ("agentes/aislamiento-rebajado", "stardome:agents/weakened-isolation"),
    ("agentes/orden-automatica", "stardome:agents/automatic-command"),
    ("agentes/servidor-mcp", "stardome:agents/mcp-server"),
    ("agentes/complemento-anadido", "stardome:agents/added-plugin"),
    ("agentes/conexion-desviada", "stardome:agents/redirected-connection"),
    ("agentes/prohibicion-quitada", "stardome:agents/removed-restriction"),
    ("agentes/texto-oculto", "stardome:agents/hidden-text"),
    ("agentes/texto-reordenado", "stardome:agents/reordered-text"),
    ("configuracion/rebajada", "configuration/lowered"),
    ("configuracion/no-valida", "configuration/invalid"),
    ("configuracion/cambiada", "configuration/changed"),
];

fn find(names: &[(&str, &'static str)], old: &str) -> Option<&'static str> {
    names.iter().find(|(name, _)| *name == old).map(|(_, new)| *new)
}

pub fn setting(old: &str) -> Option<&'static str> {
    find(&SETTINGS, old)
}

pub fn profile(old: &str) -> Option<&'static str> {
    find(&PROFILES, old)
}

pub fn action(old: &str) -> Option<&'static str> {
    find(&ACTIONS, old)
}

pub fn name(old: &str) -> Option<&'static str> {
    let without_prefix = |new: &&str| new.strip_prefix(PREFIX) == Some(old);
    find(&NAMES, old).or_else(|| NAMES.iter().map(|(_, new)| *new).find(without_prefix))
}
