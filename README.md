# Stardome

Revisión de seguridad para cambios hechos por agentes de programación: en local, sin IA y por módulos.

Compara el código antes y después de un cambio y avisa de lo nuevo: claves escritas en el código, pruebas desactivadas, avisos silenciados, permisos ampliados o texto oculto para engañar a un agente.

**Estado:** en desarrollo. `stardome check` ya sabe qué ha cambiado y da el resultado, pero **todavía no tiene ningún módulo que analice el contenido**. Por eso termina siempre como revisión incompleta.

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

## Más
- [Planteamiento](docs/planteamiento.md)
- [Plan de trabajo](https://github.com/termi7805/stardome/issues/1)
