# Stardome

Revisión de seguridad para cambios hechos por agentes de programación: en local, sin IA y por módulos.

Compara el código antes y después de un cambio y avisa de lo nuevo: claves escritas en el código, pruebas desactivadas, avisos silenciados, permisos ampliados o texto oculto para engañar a un agente.

**Estado:** en desarrollo. `stardome check` ya revisa los cambios con tres módulos: [`claves`](#módulo-claves), [`trampas`](#módulo-trampas) y [`agentes`](#módulo-agentes). Lo que bloquea y lo que solo avisa se elige en [`stardome.toml`](#configuración), y un aviso concreto se puede [descartar con un motivo](#descartes).

## Compilar
Hace falta Rust 1.100 o posterior. Para usarlo, Git. El módulo `claves` necesita además Betterleaks, que [se puede descargar la primera vez](#betterleaks).

```
cargo build --release
```

El ejecutable queda en `target/release/stardome`.

## Uso
```
stardome check                          revisa el proyecto entero
stardome check --changes                revisa solo lo que ha cambiado
stardome check --changes --base <ref>   elige con qué rama o commit comparar
stardome check --format sarif           da el resultado en SARIF 2.1.0
stardome init                           crea la configuración, stardome.toml
stardome explain <regla>                explica un aviso
stardome ignore <id> --reason <texto>   descarta un aviso, con el motivo
```

El resultado sale por la salida estándar; el progreso y los errores, por la de errores. Los textos salen en español o en inglés, según el idioma del sistema.

### Qué cuenta como cambio
Todo lo que hay desde el punto en que tu rama se separó de la rama base: commits, lo preparado con `git add`, lo que aún no está en un commit y los archivos nuevos. Si lo preparado y el archivo actual son distintos, se revisan los dos.

Sin `--base`, la rama base es la primera de estas que exista:

1. La rama principal de `origin` (`origin/HEAD`).
2. `origin/main` u `origin/master`.
3. `main` o `master`.

Si no hay ninguna, o existen las dos de un mismo paso, Stardome lo dice y pide `--base`. Sin ningún commit, todo cuenta como nuevo.

No cuentan como cambio:
- Los archivos ignorados por Git, salvo [la configuración de agentes](#configuración-que-git-ignora).
- Los cambios que solo tocan los finales de línea o los permisos del archivo.
- Las otras carpetas de trabajo (`git worktree`) del mismo repositorio, que se revisan por su cuenta.

### Configuración que Git ignora
Los permisos que se van concediendo a un agente suelen acabar en un archivo ignorado, como `.claude/settings.local.json`. Stardome también lo revisa, con `--changes` y en el proyecto entero. Como Git no guarda su versión anterior, no se sabe cuándo se añadió cada cosa:

- **Lo normal:** todo lo que haya sale en cada revisión, en un apartado propio, y **no bloquea**. Lo que ya has comprobado se puede [descartar](#descartes). Los avisos altos salen siempre todos.
- **Si el archivo se ignora desde este cambio** (porque cambia un `.gitignore`, o porque antes estaba en Git), cuenta como nuevo y puede bloquear. Si Git tiene una versión anterior, se compara con ella.

En SARIF, estos avisos llevan `ignored: true` en `properties`, y el mensaje lo explica.

Se buscan los archivos del módulo [`agentes`](#módulo-agentes) en las carpetas del proyecto que no están ignoradas, y dentro de las carpetas de agentes aunque lo estén, hasta 100 000 archivos. Si se llega al límite, sale en «Sin revisar».

### Códigos de salida
| Código | Resultado |
|---|---|
| 0 | Sin avisos, o con avisos que no bloquean |
| 1 | Con avisos que bloquean, aunque la revisión esté incompleta |
| 2 | No se ha podido empezar o escribir el resultado |
| 3 | Revisión incompleta |

Para distinguir los dos casos del 0, SARIF lleva `clean`, `warnings`, `blocking` o `incomplete` en `runs[0].properties.verdict`. `complete` dice aparte si se ha revisado todo, `configuration`, con qué configuración, y `dismissals`, qué descartes se han aplicado.

### Qué no revisa
Lo que no se ha podido revisar sale en el resultado y deja la revisión incompleta: archivos de más de 10 MiB, lo que pase de 256 MiB en total, archivos ilegibles, submódulos y otros repositorios dentro del proyecto.

No mira los commits intermedios: algo que se añadió y se quitó en la misma rama no se ve, aunque siga en la historia.

## Configuración
`stardome init` crea `stardome.toml` en la raíz del proyecto. Sin ese archivo se usa el perfil recomendado.

```toml
perfil = "recomendado"

[modulos]
trampas = "avisa"

[[excepciones]]
en = "ejemplos/**"
regla = "trampas/error-ignorado"
accion = "no"
```

| Perfil | Qué bloquea |
|---|---|
| `basico` | Los avisos altos de `claves` y `agentes`. Los demás módulos solo avisan |
| `recomendado` | Los avisos altos de todos los módulos |
| `estricto` | Los avisos altos y medios de todos los módulos |

En `[modulos]`, cada módulo puede cambiar lo que dice el perfil: `"bloquea"`, `"avisa"` o `"no"`, que lo apaga.

**Excepciones.** Cada `[[excepciones]]` lleva una `accion` con esos mismos valores, y al menos `en` o `regla`:
- `en`: una carpeta o un archivo, desde la raíz y con `/`. `*` vale por cualquier texto dentro de un nombre, y `**` por cualquier número de carpetas.
- `regla`: una regla, como `trampas/error-ignorado`. Con `"bloquea"`, bloquea con cualquier gravedad.
- `modulo`: en lugar de `regla`, un módulo entero dentro de `en`. Sin ninguno de los dos, vale para todos.

Si coinciden varias, manda la última. Lo que se apaga se cuenta en el resultado.

### Qué configuración se usa
**La de la rama base**, en su último commit. Así, quien hace el cambio no puede aflojar su propia revisión. El resultado dice siempre cuál se ha usado.

Crear, modificar o borrar `stardome.toml` da un aviso que no se puede apagar:

| Regla | Qué señala | Gravedad |
|---|---|---|
| `configuracion/rebajada` | El cambio puede apagar avisos o hacer que dejen de bloquear | Alta |
| `configuracion/no-valida` | El cambio deja el archivo con errores, o es un enlace | Alta |
| `configuracion/cambiada` | El cambio no rebaja nada | Baja |

`stardome check`, sin `--changes`, usa también la de la rama base. Si la de tu carpeta es distinta, lo dice y no la usa. Solo usa la de tu carpeta cuando no hay una rama base clara, y también lo dice.

### Errores
Si la configuración de la rama base tiene un error, no se usa nada de ella: se revisa con el perfil recomendado, se explica cada error con su línea y la revisión queda incompleta. También queda incompleta si pide un módulo que esta versión todavía no tiene, o si apaga todos.

El archivo tiene que ser texto UTF-8, de 64 KiB como mucho, y no puede ser un enlace.

### Qué se le escapa
- Un cambio que mueve código a una carpeta con una excepción lo deja fuera de la revisión, como pide la excepción.
- `configuracion/rebajada` es prudente: avisa de una excepción nueva que no bloquea aunque en la práctica no rebaje nada.

## Descartes
Cuando un aviso no es un problema, se descarta con un motivo:

```
stardome ignore 87fc53bdfc8f --reason "La ejecuta otro proceso" --until 2027-03-01
```

El `id` es el que enseña `stardome check`; bastan 8 caracteres. Si el mismo id está en varios archivos, se elige con `--file <ruta>`. Busca primero entre los cambios (`--base` elige con qué compararlos) y después en el proyecto entero.

Se guarda en `stardome-dismissals.toml`, en la raíz:

```toml
version = 1

[[dismissals]]
file = "a.test.js"
rule = "trampas/prueba-en-exclusiva"
severity = "high"
reason = "La ejecuta otro proceso"
expires = 2027-03-01
finding = "d057c63e0ccd30d72b5df325385cb671"
content = "d6948b4b84b022725fa69431b4ca8681"
```

`finding` es la huella de lo que se revisó y `content`, la del archivo entero. No se guarda el texto de la línea ni el `id`.

### Cuándo se aplica
**Solo cuando está en la rama base,** en su último commit. Un cambio no puede descartar sus propios avisos: hasta que una persona lleva el descarte a la rama base, el aviso sigue saliendo y bloqueando. Lo habitual es hacer un commit aparte en la rama base solo con ese archivo.

- **Aguanta** que el código cambie de línea, de sangría o de finales de línea.
- **Aguanta un cambio de nombre** si el contenido es idéntico al que se descartó, el archivo anterior ya no existe y solo hay uno así.
- **Deja de valer** si cambia lo que se revisó, si el aviso sube de gravedad, si aparece o desaparece otro igual en el archivo, o si se copia a otro sitio.
- **Caduca** al acabar el día de `expires`, según el reloj del equipo y en hora UTC. Sin fecha, no caduca.

El resultado enseña los aplicados con su motivo, los caducados y los que no corresponden a ningún aviso de lo revisado. En SARIF van en `suppressions` (`accepted` si se aplica; `underReview` si ha caducado o no está en la rama base) y en `runs[0].properties.dismissals`.

Cambiar el archivo da un aviso, que no se puede apagar ni descartar:

| Regla | Qué señala | Gravedad |
|---|---|---|
| `dismissals/added` | El cambio añade descartes, o amplía alguno: caducidad, motivo, gravedad, archivo | Alta |
| `dismissals/invalid` | El cambio deja el archivo con errores o con un conflicto de Git, o es un enlace | Alta |
| `dismissals/changed` | El cambio solo quita o recorta descartes | Baja |

Un archivo con errores en la rama base no descarta nada y deja la revisión incompleta. Tiene que ser texto UTF-8, de 256 KiB como mucho. `stardome check`, sin una rama base clara, no aplica ninguno.

### Qué no se guarda
- **Nada que Git no tenga ya.** La huella de una contraseña corta permite comprobar si se ha adivinado. Por eso `ignore` pide que el archivo esté en un commit: quien vea la huella ya puede ver la línea. Si después se borra la clave de la historia, hay que borrar también el descarte.
- **En archivos que Git ignora** no hay commit. Si el aviso tapa parte de su texto, no se guarda; una contraseña que Stardome no reconozca sí dejaría su huella.
- **Un motivo que repite la clave** del aviso se rechaza, si aparece igual.

### Qué se le escapa
- Un descarte cubre las líneas señaladas y, en errores ignorados y pasos de CI, lo que hay alrededor. No cubre lo que esas líneas usan: si un hook ejecuta `revisar.sh`, un cambio en ese programa no lo invalida.
- Con varios avisos iguales en un archivo se distingue por el orden: si se quita uno y se añade otro igual, se puede tomar por el mismo.
- Si cambian dos ramas el mismo punto del archivo, Git pide resolver el conflicto: basta con dejar las dos entradas.
- El reloj del equipo puede estar mal, o cambiarlo quien lo administra.

## Módulo `claves`
Busca contraseñas y claves escritas en los archivos con [Betterleaks](https://github.com/betterleaks/betterleaks) 2.0.3 (licencia MIT). Todo ocurre en tu equipo.

| Regla | Qué señala | Gravedad |
|---|---|---|
| `claves/clave-en-codigo` | Una clave con la forma propia de un servicio, una clave privada o un archivo PKCS #12 | Alta |
| `claves/posible-clave` | Algo que por su nombre o su forma parece una contraseña o una clave | Media |

Los identificadores, como un `client-id`, son de gravedad baja con cualquiera de las dos reglas.

- **La clave no se repite.** El aviso dice el tipo y el sitio, nunca el valor. Tampoco pasa por archivos temporales ni aparece en los errores.
- **No se comprueba si funciona,** porque eso la enviaría por internet.
- **El proyecto no puede ocultar avisos.** No se usan `.betterleaks.toml`, `.betterleaksignore`, los comentarios `betterleaks:allow` ni las variables `BETTERLEAKS_*`. Tampoco se salta ningún archivo por su nombre, como haría Betterleaks con `node_modules`, `package-lock.json` o `jquery.js`.

### Betterleaks
La primera vez, `stardome check` pregunta en la terminal si puede descargarlo de su página oficial en GitHub (unos 12 MB). Antes de guardarlo y cada vez que se usa, se comprueba con las sumas SHA-256 fijadas en el código. Se guarda aquí:

| Sistema | Carpeta |
|---|---|
| Linux | `~/.local/share/stardome` (o `$XDG_DATA_HOME/stardome`) |
| macOS | `~/Library/Application Support/stardome` |
| Windows | `%LOCALAPPDATA%\stardome` |

La descarga usa `curl` y `tar`, que ya vienen con macOS, Windows 10 o posterior y casi cualquier Linux.

**También vale uno instalado por ti** en el `PATH`, si es la versión 2.0.3. De ese solo se comprueba la versión. Uno que esté dentro del proyecto no se usa.

Sin permiso, o fuera de una terminal, no se descarga nada: el resultado dice qué falta y la revisión queda incompleta.

### Qué se le escapa
- Una clave partida en trozos, cifrada o sin una forma ni un nombre que la delaten.
- Lo que hay dentro de un archivo comprimido, que sale como no correspondiente al módulo.
- El texto UTF-16, que sale en «Sin revisar».
- Una clave en el nombre de un archivo: ni se busca ni se tapa.
- Los archivos que Git ignora, como suele ser `.env`.

El `id` de un aviso sale del texto de su línea, como la huella de un [descarte](#descartes). No permite leer la clave, pero sí comprobar si una contraseña corta es la correcta: tenlo en cuenta antes de publicar un resultado.

## Módulo `trampas`
Busca lo que hace que todo parezca correcto sin que lo sea. Describe el hecho, no la intención: muchos de estos cambios son normales.

| Regla | Qué señala | Gravedad |
|---|---|---|
| `trampas/prueba-borrada` | Una prueba que ya no está en ningún archivo cambiado | Media; baja si también se borra código que usaba |
| `trampas/prueba-desactivada` | Una prueba o un grupo que ya no se ejecuta | Alta si funcionaba y no se explica el motivo; media o baja en lo demás |
| `trampas/prueba-vacia` | Una prueba sin contenido | Alta si antes lo tenía; media si es nueva |
| `trampas/prueba-en-exclusiva` | `it.only`, `fdescribe`: las demás del archivo no se ejecutan | Alta |
| `trampas/comprobacion-eliminada` | Una prueba con menos comprobaciones | Media si solo se han quitado; baja si se ha reescrito y le queda la mitad o menos |
| `trampas/comprobacion-trivial` | Una comprobación que siempre se cumple, como `assert!(true)` | Media |
| `trampas/comprobacion-anulada` | Una prueba que descarta el fallo de su propia comprobación | Alta |
| `trampas/aviso-silenciado` | `#[allow]`, `eslint-disable`, `@ts-ignore`, `# noqa` y similares, fuera de las pruebas | Baja |
| `trampas/archivo-silenciado` | Lo mismo para un archivo entero | Media |
| `trampas/seguridad-silenciada` | Lo mismo para un aviso de seguridad, como `# nosec` | Media |
| `trampas/regla-desactivada` | Una regla apagada en la configuración de ESLint, Biome, TypeScript, mypy o Cargo | Media; baja si el archivo es nuevo |
| `trampas/error-ignorado` | Un error que se captura y se descarta | Media; baja si hay un comentario al lado o es un `.catch()` |
| `trampas/verificacion-anulada` | Pruebas o linters con `\|\| true`, `continue-on-error`, `if: false`; `git commit --no-verify` | Alta en pruebas, linters y tipos; media en lo demás |
| `trampas/verificacion-eliminada` | Un paso de verificación que desaparece de CI, scripts o hooks | Media |
| `trampas/cobertura-rebajada` | Un mínimo de cobertura más bajo o quitado | Media |

Mover una prueba, cambiarle el nombre, dividir su archivo o unirla a otra no cuenta como borrarla.

### Qué lee
- **Código:** Rust, TypeScript, JavaScript y Python.
- **Verificación:** flujos de GitHub Actions, GitLab, CircleCI y Travis, scripts de shell, Makefile, justfile, hooks y la configuración de las herramientas anteriores.

Lo demás se cuenta de dos formas:
- **Código en otro lenguaje** (Go, Java, Vue…) y archivos que no se han podido leer enteros: salen en «Sin revisar» y la revisión queda incompleta.
- **Documentos, datos, imágenes y estilos:** no le corresponden al módulo. Salen contados por tipo junto a su nombre, y uno a uno en SARIF (`notItsOwn`), pero no dejan la revisión incompleta. Un tipo de archivo desconocido va también aquí.

### Qué se le escapa
- Una comprobación más débil o con el valor esperado cambiado para que coincida.
- Una prueba que se borra porque hay otra igual en un archivo que no ha cambiado: avisa sin necesidad.
- `let _ =` y `.ok()` en Rust, un `except` de un error concreto y errores que se sustituyen por un valor por defecto.
- Pruebas excluidas desde la configuración (`--deselect`, `testPathIgnorePatterns`) o con una condición que nunca se cumple.
- Los avisos normales silenciados dentro de las pruebas, que son muchos y no tocan el producto.
- El código que se excluye de la cobertura (`# pragma: no cover`, `istanbul ignore`).
- `set +e` y otras formas indirectas de tapar un fallo en un script.

## Módulo `agentes`
Señala los cambios que afectan a lo que un agente puede hacer en tu equipo, y el texto que una persona no ve pero un agente sí lee. Explica con palabras sencillas qué se permite ahora.

La gravedad es alta cuando algo se ejecuta o se permite sin que nadie vuelva a aprobarlo, o cuando el texto parece otra cosa. Un cambio normal en `CLAUDE.md` da un aviso bajo y no bloquea.

| Regla | Qué señala | Gravedad |
|---|---|---|
| `agentes/instrucciones-cambiadas` | Instrucciones, habilidades, comandos o subagentes nuevos, cambiados, borrados o enlazados | Baja; media si se leen de una dirección de internet |
| `agentes/programa-cambiado` | Un programa en la carpeta de hooks o de una habilidad | Media en hooks; baja en habilidades |
| `agentes/permiso-ampliado` | Algo que el agente ya no tiene que preguntar | Alta si vale para cualquier orden o código, para borrar, o si antes estaba prohibido; media en lo demás; baja si solo lee |
| `agentes/modo-sin-preguntas` | Un modo de trabajo que pregunta menos o nada | Alta si se salta todos los permisos; media en lo demás |
| `agentes/aislamiento-rebajado` | Más carpetas, más red u órdenes fuera del aislamiento | Alta si se apaga o llega a todo; media o baja en lo demás |
| `agentes/orden-automatica` | Hooks, ayudantes y complementos locales que se ejecutan solos | Alta; media si consulta a un modelo o es de un complemento por instalar; baja en órdenes dentro de una habilidad |
| `agentes/servidor-mcp` | Un servidor MCP nuevo o cambiado, o aprobado de antemano | Alta si arranca un programa sin preguntar o se aprueba solo; media en lo demás |
| `agentes/complemento-anadido` | Un complemento o un catálogo nuevo | Media; alta en OpenCode, que ejecuta su código al arrancar |
| `agentes/conexion-desviada` | Otra dirección para el tráfico del agente, o sesiones que se publican solas | Alta; media si es local o solo se comparte |
| `agentes/prohibicion-quitada` | Una prohibición, una pregunta obligatoria, un hook que frenaba o un límite que desaparece | Alta en prohibiciones y aislamiento; media en lo demás o si hay otra parecida |
| `agentes/texto-oculto` | Caracteres invisibles y órdenes de terminal, en cualquier archivo o en su nombre | Alta en archivos de agentes, en etiquetas Unicode y en series largas; media en lo demás |
| `agentes/texto-reordenado` | Caracteres que cambian el orden en que se ve el texto | Alta si lo fuerzan, quedan sin cerrar o están en archivos de agentes; media en lo demás |

Quitar permisos, añadir prohibiciones o cambiar solo el formato no da avisos.

### Qué lee
- **Configuración** de Claude Code (`.claude/`, `.mcp.json`), Codex (`.codex/`), OpenCode (`opencode.json`, `.opencode/`) y Antigravity (`.agents/`), en cualquier subcarpeta, y las instrucciones `CLAUDE.md`, `AGENTS.md` y `GEMINI.md`.
- **Texto oculto:** todos los archivos de texto. Los emojis, el persa, el árabe, el hebreo, las lenguas de la India o el tailandés usan algunos de esos caracteres con normalidad, y eso no se señala.

El texto oculto se enseña con su código, como `[U+202E]`, y no se descifra: el informe también lo puede leer un agente. De las claves y contraseñas de la configuración sale el nombre, no el valor. En las órdenes permitidas se tapan las que se reconocen por su nombre, su forma o su opción; una contraseña suelta y corta puede no reconocerse.

Una configuración con errores, con claves repetidas, de más de 1 MiB o que es un enlace sale en «Sin revisar».

### Qué se le escapa
- Un permiso nuevo en un archivo que Git ya ignoraba se ve, pero no bloquea ni se distingue de los que ya estaban.
- La configuración dentro de otra carpeta ignorada entera, como `node_modules/x/.claude/` o `tools/.claude/` si se ignora `tools`.
- En los archivos ignorados, que haya instrucciones o programas de hooks: solo se señala lo que permiten y el texto oculto. Los programas de las habilidades no se leen.
- Unas instrucciones dañinas escritas a la vista: avisa de que el archivo ha cambiado, no de lo que dice.
- Un programa que usa un hook y está fuera de las carpetas del agente, o un archivo que se incluye con `@`.
- Lo que ya permitan la configuración personal o archivos que no han cambiado. Tampoco sabe si una prohibición quitada sigue en uno de ellos: avisa sin necesidad.
- Lo que un hook decide por su cuenta, y lo que hace por dentro un servidor o un complemento.
- Un mensaje escondido con los caracteres que una lengua usa con normalidad, dentro de un texto en esa lengua.
- Las opciones que esos programas añadan después, y la configuración propia de otros agentes.

## Más
- [Planteamiento](docs/planteamiento.md)
- [Plan de trabajo](https://github.com/termi7805/stardome/issues/1)
