# Fuzzing

Manda millones de entradas raras a lo que lee datos de fuera, en busca de
pánicos, cuelgues y errores 500. Se ejecuta en el CT 138 «carga» (Rust
nightly y cargo-fuzz instalados por infra-tf, rol `carga`); no forma parte
del CI.

| Objetivo | Qué prueba |
|---|---|
| `peticion` | Peticiones HTTP enteras (método, ruta, una cabecera, cuerpo) contra el router real, con una base que no existe. Falla con un pánico o un 500. |
| `formulario` | El formulario de contacto (urlencoded): validación, campo trampa y detección de IA. Lo validado cumple los límites. |
| `cabeceras` | Accept-Language, IP del cliente tras el proxy y origen del formulario. |

```bash
# en el CT 138, con el repo copiado (sin target/)
cd fuzz
cargo fuzz run formulario -- -max_total_time=600
cargo fuzz run peticion -- -max_total_time=600 -rss_limit_mb=4096
```

Un fallo deja la entrada en `fuzz/artifacts/<objetivo>/`; se reproduce con
`cargo fuzz run <objetivo> <fichero>`. El corpus (`fuzz/corpus/`) no se sube
al repo.
