# Stardome

Revisión de seguridad para cambios hechos por agentes de programación: en local, sin IA y por módulos.

Compara el código antes y después de un cambio y avisa de lo nuevo: claves escritas en el código, pruebas desactivadas, avisos silenciados, permisos ampliados o texto oculto para engañar a un agente.

**Estado:** en desarrollo. `stardome check` ya revisa los cambios con su primer módulo, [`trampas`](#módulo-trampas). Las claves, los permisos ampliados y el texto oculto todavía no se revisan.

## Compilar
Hace falta Rust 1.100 o posterior. Para usarlo, Git.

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
- Los archivos ignorados por Git.
- Los cambios que solo tocan los finales de línea o los permisos del archivo.
- Las otras carpetas de trabajo (`git worktree`) del mismo repositorio, que se revisan por su cuenta.

### Códigos de salida
| Código | Resultado |
|---|---|
| 0 | Sin avisos, o con avisos que no bloquean |
| 1 | Con avisos que bloquean, aunque la revisión esté incompleta |
| 2 | No se ha podido empezar o escribir el resultado |
| 3 | Revisión incompleta |

Para distinguir los dos casos del 0, SARIF lleva `clean`, `warnings`, `blocking` o `incomplete` en `runs[0].properties.verdict`. `complete` dice aparte si se ha revisado todo.

### Qué no revisa
Lo que no se ha podido revisar sale en el resultado y deja la revisión incompleta: archivos de más de 10 MiB, lo que pase de 256 MiB en total, archivos ilegibles, submódulos y otros repositorios dentro del proyecto.

No mira los commits intermedios: algo que se añadió y se quitó en la misma rama no se ve, aunque siga en la historia.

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

## Más
- [Planteamiento](docs/planteamiento.md)
- [Plan de trabajo](https://github.com/termi7805/stardome/issues/1)
