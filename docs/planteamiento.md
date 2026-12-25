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

La primera versión lleva `claves`, `trampas` y `agentes`.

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
- Las herramientas externas van en versiones fijadas, y se comprueba que son las auténticas.
- Las claves encontradas salen siempre tapadas.
- Una revisión incompleta se cuenta como incompleta, no como limpia.

## Con Stardust
Stardome detecta. [Stardust](https://github.com/termi7805/project-stardust/issues/117) sabe qué agente hizo cada cambio, enseña los avisos junto a la línea, pide las correcciones y repite la revisión. Con el historial, propone normas para que el agente no repita el fallo.

Stardust no depende de Stardome: entiende SARIF, venga de donde venga. Stardome tampoco depende de Stardust.

## Límites conocidos
- No encuentra bien fallos de lógica ni permisos mal pensados.
- Puede dar avisos falsos y dejar problemas sin detectar.
- Un módulo propio aprobado por la persona es código que se ejecuta en su equipo. El aislamiento cambia según el sistema.

## Decisiones
| Decisión | Motivo |
|---|---|
| Rust, un solo ejecutable | Fácil de instalar en Linux, macOS y Windows |
| SARIF como salida | Es un estándar que ya leen y generan otras herramientas |
| Repositorio propio | Nadie está obligado a tenerlo, y publica a su ritmo |
| Usar herramientas existentes para claves, dependencias y patrones | Ya lo hacen bien |

## Por decidir
- Licencia, y cuándo se hace público el repositorio.
- Cómo se publican las versiones.
- Si se sigue adelante, según la [medida en proyectos reales](https://github.com/termi7805/stardome/issues/8).
