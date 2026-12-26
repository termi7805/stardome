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

La primera versión lleva `claves`, `trampas` y `agentes`. De momento funcionan [`trampas`](../README.md#módulo-trampas) y [`agentes`](../README.md#módulo-agentes); sus reglas están en el README.

### Qué recibe y qué devuelve un módulo
Recibe los archivos cambiados, cada uno con su antes, su después y las líneas añadidas y quitadas. En el proyecto entero, todo es nuevo y no hay antes. Devuelve avisos con archivo, tramo, gravedad, regla, explicación y arreglo, la lista de lo que no ha podido revisar y la de lo que no le corresponde.

- **No tiene que saber qué es nuevo.** Stardome lo llama otra vez con la versión anterior de esos archivos y descuenta los avisos que ya estaban.
- **El tramo debe incluir lo que hace único al aviso.** En una prueba desactivada, la marca y también la función: si solo se señala la marca, desactivar otra prueba parecería el mismo aviso movido.
- **Puede decir de dónde viene un aviso.** Si la línea ha cambiado pero el aviso es el mismo, el módulo indica dónde estaba (`was`). Stardome solo lo acepta si en la versión anterior había un aviso de esa regla en ese punto.
- **Lo que desaparece se señala en la versión anterior.** Una prueba borrada solo se ve al comparar. En la segunda llamada no hay antes, así que ese aviso es siempre nuevo.
- **Lo que no ha podido revisar y lo que no le corresponde son cosas distintas.** Lo primero deja la revisión incompleta. Lo segundo se cuenta en el resultado, para que un documento no la deje incompleta ni parezca revisado.
- **Los archivos binarios también le llegan.** Un byte nulo no puede servir para esconder algo.
- **Tiene un límite de tiempo.** Si lanza otro programa, debe pararlo antes de que se cumpla.

## Avisos
- **Huella.** Sale de la regla y del texto de las líneas señaladas, sin contar la sangría, los finales de línea ni las líneas vacías. Dos avisos iguales en un archivo se distinguen por su orden. No incluye el nombre del archivo, para aguantar que cambie: lo que identifica un aviso es el archivo más la huella.
- **Nuevo.** Un aviso es nuevo si no tiene pareja en la versión anterior. Se busca primero en la misma línea, después en el mismo archivo y al final en los demás archivos cambiados. Copiar código con un aviso sí cuenta como nuevo.
- **Bloqueo.** Hasta que exista la configuración, bloquean los avisos nuevos de gravedad alta. En el proyecto entero, todos los de gravedad alta.

## Configuración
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
- Quien puede escribir en `.git` puede mover la rama base o esconder archivos nuevos con `.git/info/exclude`. Para evitar lo primero, se indica el commit con `--base`.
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
| `toml`, solo con su lector, para la configuración de Codex | TOML tiene demasiados casos para un lector propio. Es la biblioteca habitual en Rust, no usa C, da la posición de cada valor y limita la profundidad. Servirá también para la configuración de Stardome |
| Lector propio para JSON y para la cabecera de las habilidades | Hace falta la posición de cada valor, admitir comentarios y ver las claves repetidas, que otros lectores callan. De YAML solo se lee lo que usan esas cabeceras; lo demás sale en «Sin revisar» |
| Repositorio propio | Nadie está obligado a tenerlo, y publica a su ritmo |
| Usar herramientas existentes para claves, dependencias y patrones | Ya lo hacen bien |

## Por decidir
- Licencia, y cuándo se hace público el repositorio.
- Cómo se publican las versiones.
- Si se sigue adelante, según la [medida en proyectos reales](https://github.com/termi7805/stardome/issues/8).
