# Planteamiento de Stardome

## Para qué
Que el código que escriben los agentes llegue con menos fallos de seguridad, y que la persona los vea antes de aprobarlo.

Las herramientas actuales ya buscan bien claves y dependencias vulnerables. Stardome las usa y añade lo que suele salir mal cuando programa un agente. Que esto no lo ofrezca nadie más está por comprobar: se hará antes de anunciarlo ([#8](https://github.com/termi7805/stardome/issues/8)).

## Principios
1. **Sin IA para detectar.** El mismo cambio da siempre los mismos avisos.
2. **En local.** El código no sale del equipo. Lo que necesite internet lo dice y está apagado hasta que se activa.
3. **Solo lo nuevo.** Se avisa de lo que introduce el cambio. Lo anterior se revisa cuando se pide.
4. **El agente no se evalúa a sí mismo.** No puede aflojar las reglas ni silenciar sus avisos.
5. **Sin falsas garantías.** Dice qué ha revisado y qué no. Nunca que el código es seguro.
6. **Opcional.** Funciona solo, y nadie está obligado a tenerlo.

## Cómo funciona
```mermaid
flowchart LR
  G[Antes y después<br>del cambio] --> M[Módulos]
  C[Configuración de<br>la rama base] --> M
  M --> U[Unir y quitar<br>repetidos]
  U --> N[Separar<br>lo nuevo]
  N --> D[Aplicar<br>descartes]
  D --> T[Terminal]
  D --> S[SARIF]
```

```
stardome init             crea la configuración
stardome check            revisa el proyecto entero
stardome check --changes  revisa solo lo nuevo
stardome explain <regla>  explica un aviso
stardome ignore <id>      descarta un aviso, con motivo
```

## Módulos
| Módulo | Qué detecta | Con qué |
|---|---|---|
| `claves` | Contraseñas y claves | Betterleaks |
| `trampas` | Pruebas quitadas, avisos silenciados, errores ignorados | Propio |
| `agentes` | Cambios en instrucciones, hooks, permisos y MCP; texto oculto | Propio |
| `dependencias` | Versiones con fallos conocidos | OSV-Scanner |
| `defensas` | Protecciones debilitadas | Propio |
| `entorno` | Cambios de riesgo en CI, Docker y scripts de instalación | Propio |
| `patrones` | Inyección, criptografía débil y similares | Opengrep |
| `paquetes` | Dependencias nuevas que no existen, muy recientes o con nombre engañoso | Propio, con internet |

La primera versión lleva `claves`, `trampas` y `agentes`. Ya funcionan los tres: [`claves`](../README.md#módulo-claves), [`trampas`](../README.md#módulo-trampas) y [`agentes`](../README.md#módulo-agentes). Sus reglas están en el README.

### Qué recibe y qué devuelve un módulo
Recibe los archivos cambiados, cada uno con su antes, su después y las líneas añadidas y quitadas. En el proyecto entero, todo es nuevo y no hay antes. Devuelve avisos con archivo, tramo, gravedad, regla, explicación y arreglo, la lista de lo que no ha podido revisar y la de lo que no le corresponde.

- **No tiene que saber qué es nuevo.** Stardome lo llama otra vez con la versión anterior de esos archivos y descuenta los avisos que ya estaban.
- **El tramo debe incluir lo que hace único al aviso.** En una prueba desactivada, la marca y también la función: si solo se señala la marca, desactivar otra prueba parecería el mismo aviso movido.
- **Puede decir de dónde viene un aviso.** Si la línea ha cambiado pero el aviso es el mismo, el módulo indica dónde estaba (`was`). Stardome solo lo acepta si en la versión anterior había un aviso de esa regla en ese punto.
- **Lo que desaparece se señala en la versión anterior.** Una prueba borrada solo se ve al comparar. En la segunda llamada no hay antes, así que ese aviso es siempre nuevo.
- **Lo que no ha podido revisar y lo que no le corresponde son cosas distintas.** Lo primero deja la revisión incompleta. Lo segundo se cuenta en el resultado, para que un documento no la deje incompleta ni parezca revisado.
- **Dice qué más importa** (`detail` y `context`), para que un [descarte](#descartes) deje de valer si cambia.
- **Declara sus reglas** (`rules`). Con ellas se comprueba la configuración, y una prueba falla si a alguna le falta su explicación. Para añadir un módulo basta con una línea en el registro, `modules()`, y los textos de sus reglas.
- **Los archivos binarios también le llegan.** Un byte nulo no puede servir para esconder algo.
- **Tiene un límite de tiempo.** Si lanza otro programa, debe pararlo cuando se cumpla.
- **Puede prepararse antes de empezar** (`prepare`). Es el único momento en que puede preguntar algo a la persona, y no cuenta para el límite de tiempo.

## Avisos
- **Huella.** Sale de la regla y del texto de las líneas señaladas, sin contar la sangría, los finales de línea ni las líneas vacías. Dos avisos iguales en un archivo se distinguen por su orden. No incluye el nombre del archivo, para aguantar que cambie: lo que identifica un aviso es el archivo más la huella.
- **Nuevo.** Un aviso es nuevo si no tiene pareja en la versión anterior. Se busca primero en la misma línea, después en el mismo archivo y al final en los demás archivos cambiados. Copiar código con un aviso sí cuenta como nuevo.
- **Bloqueo.** Con el perfil recomendado bloquean los avisos nuevos de gravedad alta. En el proyecto entero, todos los de gravedad alta. Se cambia en la [configuración](#configuración).

## Archivos ignorados por Git
Solo se revisa la configuración de agentes, y solo la recibe el módulo que la pide (`reads_ignored`).

**Qué cuenta como nuevo.** Git no guarda la versión anterior de un archivo ignorado, así que no se puede saber. Stardome lo dice: enseña siempre lo que hay, sin marcarlo como nuevo y sin bloquear. Es nuevo, y bloquea, si el archivo se ignora desde este cambio: Git lo tenía antes, o con los `.gitignore` de la base no lo ignoraría. Eso se pregunta a Git, con los `.gitignore` de la base copiados en una carpeta temporal que se borra al terminar.

Un `.gitignore` que a su vez está ignorado no tiene fecha, igual que `.git/info/exclude` o el ignore global: no hace nuevo a un archivo.

| Opción descartada | Motivo |
|---|---|
| Guardar fuera del proyecto una huella de lo ya visto | El agente trabaja con el mismo usuario: puede escribir ese archivo o ejecutar `stardome check` y dar por visto lo suyo. Además, el mismo cambio daría avisos distintos en cada equipo, y habría que resolver dos ejecuciones a la vez y archivos dañados |
| Bloquear siempre lo grave | Un permiso concedido hace meses bloquearía cada ejecución, y se acabaría por no usar Stardome |
| Usar la fecha del archivo | Cambia con cada permiso nuevo, no dice cuál es, y se puede falsear |
| Bloquear lo que la persona no haya aceptado | Ya se puede [aceptar cada permiso](#descartes), y deja de salir. Bloquear el resto afectaría a todo el equipo, porque cada uno tiene su archivo: está por decidir |

**Aparte de lo demás.** Los archivos ignorados se comparan por separado de los que sigue Git. Una prohibición quitada de un archivo versionado se señala aunque esté en uno ignorado, porque los demás la pierden.

**Qué se busca.** Git da los archivos ignorados y las carpetas ignoradas enteras, sin entrar en ellas. Stardome solo entra en las de agentes, sin seguir enlaces ni pasar a otros repositorios ni a `node_modules`, primero lo menos profundo y con un límite de 100 000 archivos.

## Descartes
Están explicados en el [README](../README.md#descartes). Estos son los motivos.

**Solo cuenta la rama base.** Un agente puede ejecutar `stardome ignore` y escribir un motivo convincente. Lo que no puede hacer es que valga en su propio cambio: se señala con un aviso alto, y lo acepta quien lo lleva a la rama base. Sin una rama base clara no se aplica ninguno, al revés que la configuración, porque no se sabe quién los escribió.

**Se compara con el último commit de la base.** Una entrada que ya está allí no se señala aunque la rama sea antigua. Vale una entrada igual o más estricta; alargar la fecha, subir la gravedad o cambiar el motivo la hace nueva.

**La huella de un descarte no es el `id`.** El `id` solo mira la regla y las líneas señaladas, y eso no basta: el mismo permiso puede estar en otro agente, y el error que se ignora puede ser otro. La huella añade lo que el módulo declara de cada aviso:
- `detail`: lo que se ha juzgado y no se ve en las líneas.
- `context`: el tramo de alrededor que importa. Si pasa de 16 KiB, cuenta el archivo entero.

También entran el orden del aviso y cuántos hay iguales. Si no, bastaría con añadir otro igual por encima para que el descarte pasara al nuevo. Los avisos sin línea usan el archivo entero.

**La regla no entra en la huella.** Va a la vista en `rule`, que admite nombres como `stardome:traps/x`. Cambiar el nombre de una regla solo obliga a cambiar ese campo.

**Nunca se descartan los avisos sobre la configuración o los descartes.** Solo salen mientras el cambio no está en la rama base, así que descartarlos no ahorra nada, y permitiría abrir la puerta sin que nadie lo viera.

| Opción descartada | Motivo |
|---|---|
| Añadir una sal a la huella, o hacerla lenta de calcular | La sal iría en el mismo archivo, y una contraseña corta se prueba igual. Es más simple no guardar nada que Git no tenga ya |
| Seguir los cambios de nombre con el parecido entre archivos | Un agente podría llevar una clave de las pruebas al producto con un archivo parecido |
| Un archivo por descarte | Nunca habría conflictos, pero se revisa peor. Las entradas van ordenadas, y solo chocan si caen en el mismo sitio |
| Comentarios en el código | Los puede escribir quien hace el cambio |

## Cómo se usa Betterleaks
Stardome le envía los archivos por la entrada estándar, como si fueran un cambio de Git en el que todo es nuevo (`stdin --git-diff`), y lee la respuesta en JSON. Así no se escribe ninguna clave en el disco.

- **Con un nombre neutro.** Cada archivo va como `7/file.js`: solo se conserva el tipo. Un nombre raro no puede confundirlo, ni uno como `jquery.js` hacer que lo salte.
- **Sin su entorno.** No recibe variables, y arranca en la carpeta donde está instalado, no en el proyecto.
- **Sin red.** La versión 2 solo comprueba claves si se le pide. Aun así, se le dice que no con `--validate=false` y `--analyze=false`.
- **Se comprueba que lo ha leído todo.** Tiene que decir que ha terminado y dar el mismo número de avisos y de bytes que se le han enviado. Si algo no cuadra, el módulo falla y la revisión queda incompleta.
- **Solo se usan el tipo y la posición.** El resto de su respuesta, que incluye la clave, se descarta en memoria. Su opción `--redact` no sirve: deja a la vista las claves codificadas en base64 y puede tapar trozos de otros campos.

Para cambiar de versión hay que actualizar las sumas de `src/secrets/tool.rs` y pasar la prueba con el programa real en el `PATH`: `cargo test --test secrets -- --ignored`.

## Configuración
Los perfiles, los módulos y las excepciones ya funcionan; están en el [README](../README.md#configuración). Las reglas y los módulos propios todavía no: usarlos da un error claro.

```toml
perfil = "recomendado"

[modulos]
claves = "bloquea"
trampas = "avisa"
patrones = "no"

[modulos.empresa]
orden = "python3 seguridad/revisar.py"

[[reglas]]
id = "sin-http"
busca = 'http://'
en = "src/**"
gravedad = "media"
mensaje = "Usa https para las conexiones"
```

**De dónde sale.** Del último commit de la rama base, y no del punto en que se separó la rama: si no, bastaría con partir de un commit antiguo para recuperar una configuración más floja. El aviso sobre el propio `stardome.toml` sí compara con ese punto común, para señalar solo lo que hace el cambio.

**En el proyecto entero.** También manda la rama base. Usar la de la carpeta permitiría a un agente apagar avisos con solo escribir el archivo. A cambio, para probar una configuración hay que llevarla a la rama base.

**Lo apagado no se olvida.** Un aviso apagado en una carpeta cuenta como nuevo si el código sale de ella: nadie lo había visto.

**Lo que no está disponible no se calla.** Pedir un módulo que aún no existe deja la revisión incompleta. Apagarlo no.

Se puede extender de dos formas:
- **Reglas propias:** un texto que buscar y un mensaje. No ejecutan código.
- **Módulos propios:** cualquier programa que reciba los cambios y devuelva SARIF. Necesitan aprobación y funcionan aislados.

## Seguridad de la propia herramienta
- Revisa código que puede ser hostil: no lo compila, no lo ejecuta y no confía en la configuración que traiga el cambio.
- Lee el repositorio con órdenes básicas de `git`, que no ejecutan filtros ni programas de comparación, y anula lo que su configuración podría lanzar. Los archivos los lee Stardome, sin seguir enlaces.
- Limpia el texto que viene del repositorio para que no pueda alterar la terminal ni cambiar el orden de lo que se lee.
- Las herramientas externas van en versiones fijadas, y se comprueba que son las auténticas.
- Las claves encontradas salen siempre tapadas.
- Una revisión incompleta se cuenta como incompleta, no como limpia.

## Con Stardust
Stardome detecta. [Stardust](https://github.com/termi7805/project-stardust/issues/117) sabe qué agente hizo cada cambio, enseña los avisos junto a la línea, pide las correcciones y repite la revisión. Con el historial, propone normas para que el agente no repita el fallo.

Stardust no depende de Stardome: entiende SARIF, venga de donde venga. Stardome tampoco depende de Stardust.

## Límites conocidos
- No encuentra bien fallos de lógica ni permisos mal pensados.
- Puede dar avisos falsos y dejar problemas sin detectar.
- Quien puede escribir en `.git` puede mover la rama base o esconder archivos nuevos con `.git/info/exclude`; si son configuración de agentes, se ven pero no bloquean. Para evitar lo primero, se indica el commit con `--base`.
- En Windows, la configuración del proyecto puede hacer que Git abra una ruta de red. Está sin resolver.
- Un módulo propio aprobado por la persona es código que se ejecuta en su equipo. El aislamiento cambia según el sistema.

## Decisiones
| Decisión | Motivo |
|---|---|
| Rust, un solo ejecutable | Fácil de instalar en Linux, macOS y Windows |
| SARIF como salida | Es un estándar que ya leen y generan otras herramientas |
| Usar el `git` instalado, blindado, y no una biblioteca | Entiende todos los tipos de repositorio con muchas menos dependencias. Las pruebas de ataque comprueban que no ejecuta nada del proyecto |
| Los avisos que no bloquean terminan con código 0 | Otro código detendría los hooks y los scripts que usan Stardome |
| Lector propio para `trampas`, y no tree-sitter | Las reglas necesitan distinguir código, comentarios y cadenas, y saber dónde empieza y acaba cada bloque, no el árbol completo. Un lector propio no añade dependencias ni código en C que lea texto hostil, y no pide un compilador de C en cada sistema. A cambio, no entiende la gramática entera: si algo no cuadra, lo dice |
| `trampas` y `agentes` dan como mucho 1000 avisos por archivo, primero los graves | Un archivo hostil de 3 MB producía cientos de miles y agotaba la memoria. Si se llega al límite, la revisión queda incompleta |
| En `agentes`, la gravedad alta es para lo que se ejecuta o se permite sin otra aprobación, o parece otra cosa | Los agentes cambian sus instrucciones a menudo. Si cada cambio bloqueara, se dejaría de leer el aviso que importa |
| `agentes` no descifra el texto oculto | El informe puede acabar en otro agente: descifrarlo le entregaría el mensaje |
| `toml`, solo con su lector, para la configuración de Codex | TOML tiene demasiados casos para un lector propio. Es la biblioteca habitual en Rust, no usa C, da la posición de cada valor y limita la profundidad. Lee también la configuración de Stardome |
| Lector propio para JSON y para la cabecera de las habilidades | Hace falta la posición de cada valor, admitir comentarios y ver las claves repetidas, que otros lectores callan. De YAML solo se lee lo que usan esas cabeceras; lo demás sale en «Sin revisar» |
| La configuración de agentes que Git ignora se enseña siempre y no bloquea | No se sabe desde cuándo está, y guardar lo ya visto permitiría a un agente darlo por visto. [Más](#archivos-ignorados-por-git) |
| Un error en la configuración no detiene la revisión: se usa el perfil recomendado y queda incompleta | Si la detuviera, no se podría revisar el cambio que lo arregla |
| Rebajar la configuración da un aviso alto, que bloquea | Afecta a todas las revisiones siguientes: tiene que aceptarlo una persona |
| En las excepciones manda la última que coincide | Es lo más fácil de explicar y de leer, igual que en `.gitignore` |
| `curl` y `tar` del sistema para descargar Betterleaks | Una biblioteca de HTTPS y otra para descomprimir añadirían decenas de dependencias para usarlas una vez. No hace falta fiarse de ellos: lo que cuenta es la suma SHA-256 |
| Sin terminal no se descarga nada | Un agente o un script no debe instalar programas sin que la persona lo vea |
| `toml_datetime`, para la caducidad | Es la biblioteca de fechas que ya usa `toml`: no añade ninguna nueva |
| La caducidad usa el reloj del equipo, en UTC | El mismo día vale igual en todos los equipos. La fecha de un commit la elige quien lo hace |
| Repositorio propio | Nadie está obligado a tenerlo, y publica a su ritmo |
| Usar herramientas existentes para claves, dependencias y patrones | Ya lo hacen bien |

## Por decidir
- Si los permisos ignorados por Git que nadie ha aceptado pueden bloquear, como una opción de la configuración.
- Licencia, y cuándo se hace público el repositorio.
- Cómo se publican las versiones.
- Si se sigue adelante, según la [medida en proyectos reales](https://github.com/termi7805/stardome/issues/8).
