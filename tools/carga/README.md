# Pruebas de carga (k6)

Pruebas de rendimiento, saturación y abuso de la landing **desde dentro de
casa**: k6 corre en otra máquina de la red local (macOS, Windows o Linux)
y ataca la landing directa,
una copia de pruebas o el proxy inverso interno. Nada sale a internet ni pasa
por Cloudflare.

| Fichero | Qué hace |
|---|---|
| `escenarios/navegacion.js` | Usuarios reales: portada con sus CSS/JS, leen unos segundos, abren unidades, blog o artículos. Nivel = usuarios a la vez. |
| `escenarios/formularios.js` | Usuarios que entran, escriben y mandan el formulario de contacto. Solo contra la copia. |
| `escenarios/saturacion.js` | Peticiones por segundo fijas y sin pausas (mezcla de páginas y estáticos), para encontrar el codo. |
| `escenarios/abuso.js` | Pruebas malintencionadas (`-a`): `visitas`, `form_una_ip`, `form_muchas_ip`, `cuerpo_grande`, `json_roto`, `paginas_404`, `og`, `flags`. Solo contra la copia. |
| `lanzar.sh` | Lanza un escenario en el generador por escalones y mientras toma muestras de CPU/RAM de los servidores y del router. |
| `informe.py` | Junta todos los escalones en un HTML con gráficas para comparar según sube la carga y según el tipo de carga. |
| `muestras.py` | En el host: CPU (cgroup) y RAM de los CT y CPU del router cada segundo (lo lanza `lanzar.sh`). |

## Uso

```sh
# usuarios a la vez: 10, 50, 100, 250, 500 y 1000
tools/carga/lanzar.sh navegacion real 10 50 100 250 500 1000
tools/carga/lanzar.sh formularios copia 10 50 100 250
# peticiones por segundo
tools/carga/lanzar.sh saturacion copia 50 100 250 500 1000 2000
tools/carga/lanzar.sh abuso copia 100 500 1000 -a visitas
# informe de todo lo del dia
python3 tools/carga/informe.py ~/carga-resultados/AAAAMMDD
```

Mientras corre cada escalón, su panel en vivo está en `http://localhost:5665` del
portátil (`PANEL_PUERTO` para otro puerto).

Opciones: `-d 60s` duración de cada escalón, `-e texto` etiqueta (p. ej.
«antes» / «después» de una optimización), `PAUSA=20` segundos entre escalones.
Si un escalón pasa del 50 % de fallos, no sube más.

Cada escalón deja en `~/carga-resultados/AAAAMMDD/`:

- `<serie>-<nivel>.json`: el resumen de k6 (latencias, peticiones, fallos, por tipo).
- `<serie>-<nivel>.html`: el panel web de k6 con la evolución segundo a segundo.
- `<serie>-<nivel>.metricas.csv`: CPU y RAM de la landing y del proxy, y CPU del router.

## Destinos

- `real`: la landing de verdad, directa. **Solo lecturas**: los escenarios que
  escriben se niegan.
- `copia`: una segunda instancia en la misma máquina, otro puerto y su propia
  base de datos, sin avisos de mensajes. Cada escalón empieza con sus tablas
  vacías.
- `traefik`: la landing de verdad a través del proxy, con su nombre público
  resuelto a la IP interna (mide los límites de peticiones del proxy).

Cada usuario virtual se presenta con una IP pública inventada
(`CF-Connecting-IP`, rango 100.64.0.0/10) para que los límites por IP se
comporten como con visitas distintas.

## Configuración

`~/.config/carga.env` (fuera del repo, con las direcciones de casa):

```sh
MAC=usuario@portatil            # donde corre k6 (~/k6-pruebas/bin/k6)
DIRECTO_REAL=http://<landing>:8080
DIRECTO_COPIA=http://<landing>:8081
TRAEFIK_URL=https://titopinardogutierrez.com
TRAEFIK_IP=<proxy interno>
PVE=root@<host>                 # para las muestras (muestras.py)
CT_LANDING=<id>  CT_TRAEFIK=<id>
ROUTER_IP=<router>  ROUTER_HUELLA=<sha256 del certificado>
LANDING_SSH=root@<landing>  COPIA_DB=landing_pruebas
```

k6 en el generador: el binario oficial de la release (comprobar la suma con
`k6-vX.Y.Z-checksums.txt`) en `~/k6-pruebas/bin/k6` (`k6.exe` en Windows).

### Generador

Por defecto k6 corre en `$MAC` (macOS). Para otro, un segundo fichero que
lee el primero y se pasa con `CARGA_ENV`:

```sh
# ~/.config/carga-windows.env
source ~/.config/carga.env
GEN=usuario@pc       # OpenSSH Server de Windows; cmd.exe como shell
GEN_SO=windows
```

`GEN_SO=linux` para un Linux. Lo normal es una máquina dedicada en la red
de casa, con k6 instalado por la infraestructura como código, más puertos
de salida (`ip_local_port_range` 1024-65535, `tcp_tw_reuse`) y más ficheros
abiertos. Con los valores de serie de Linux, a partir de unos miles de
usuarios a la vez k6 se queda sin puertos (`connect: cannot assign requested
address`): son fallos del generador, no de la web. `MAXVUS` sube el techo de usuarios virtuales de
`saturacion` y `abuso` (4000 por defecto).

```bash
CARGA_ENV=~/.config/carga-windows.env ./lanzar.sh saturacion copia 2000 4000 6000
```

**Qué limita a quién** (09-12): por WiFi y VPN un portátil no pasa de ~2000
pet/s; por cable de 1 Gbps, ~6000 páginas/s (el cable lleno; la landing a
menos de un núcleo). Antes de medir, mirar la carga del host (`uptime`): con
el host ocupado las cifras no valen.

## Auditoría de seguridad

`auditoria.sh <url>` se ejecuta **en el CT 138** contra una instancia de
pruebas (nunca producción: manda formularios de verdad):

- **fuerza bruta** de la llave de `/api/visitas` y de las banderas (ffuf con SecLists);
- **ráfaga** al formulario (k6, `escenarios/rafaga.js`): el tope por IP se cumple y ninguna respuesta enseña rutas, trazas ni SQL;
- **inyección SQL** con sqlmap en cada entrada (JSON, formulario, consulta y ruta);
- **recorrido de rutas** (LFI) y rutas escondidas;
- **nuclei** y **OWASP ZAP** (araña y escaneo activo).

El fuzzing del código va aparte, en `fuzz/` (`fuzz/README.md`). Resultados
del 10-12 en la nota de Obsidian «Web personal - Auditoria de seguridad
2026-12-10».

