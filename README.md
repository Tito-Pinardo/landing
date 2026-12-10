# titopinardogutierrez.com

Mi web personal: quién soy, qué sé hacer y en qué trabajo, en español e inglés. La portada es **la sala del servidor**: una sala en 3D (Three.js) a pantalla completa por la que te mueves, sin nada repetido fuera. Cada parte de la web (quién soy, habilidades, misiones, trayectoria, laboratorio, ahora mismo, contacto) es una nota del **tablero de corcho** de la pared y se abre como hoja encima de la sala; la cámara se aparta para seguir enseñando lo que toca. La luz es la de la hora en mi casa: sol por la ventana de día, atardecer y estrellas con la lámpara de la mesa de noche, con un reloj en la pared. En la sala todo se toca: el rack, el mismo tablero colgado en la pared (cada nota lleva a su parte), la foto y el CV, la mesa con la terminal, el teléfono para escribirme, el PC de la GPU, la ventana por la que entra Internet y la puerta al blog. Los **recorridos** del laboratorio se ven en ella (un paquete de luz salta de la ventana al rack y de unidad en unidad, narrado paso a paso; la cámara lo sigue y se abre el cajón de cada unidad para ver la placa por dentro), el **modo detective** se juega abriendo cajones del rack hasta dar con la avería, los **enanitos** pasean por la sala (de noche duermen, y si despiertas a uno se levanta enfadado), y una **misión de 1 minuto** para RR. HH. con cuatro retos que acaba en el CV. Si la gráfica no da para más, la sala baja sola la resolución y las sombras. Con el **teclado** la sala es una parada de Tab: las flechas van de una cosa a otra (brilla, sale su nombre y el lector de pantalla lo dice), Intro la abre como un clic (también en el detective) y Esc vuelve. Se gira arrastrando, cada unidad sale como un cajón al pulsarla con su ficha y su enlace, hay vistas de frente, lado y cableado (con paquetes corriendo por los cables) y un recorrido guiado; al llegar a cada zona del tablero el rack enseña lo suyo y el botón «Ver en el rack» de cada misión saca su unidad y marca la nota. Cuenta cuántas unidades has inspeccionado (seis dan un logro). En el móvil las misiones empiezan con tres (y un botón para el resto) y el laboratorio por su primera categoría, para que la página no se haga eterna. En el móvil, sin WebGL o con «Vista rápida», la web se lee como una página de siempre (en el móvil el 3D ni se descarga), con la lista del rack, que es también la versión accesible: al enfocar una fila, su unidad sale. **Hermes**, un compañero sin IA (guionizado), ya no se abre solo: deja un punto en su avatar y ofrece un tour, un atajo para RR. HH. y comentarios si lo pulsas; en el móvil no aparece, para no quitar sitio. El **laboratorio** enseña mi servidor por dentro: 29 recorridos animados en seis categorías (tu visita, un mensaje de contacto, cómo esta web se publica sola desde mi GitLab, una versión nueva que llega por MR, un despliegue que pide sus llaves a OpenBao, un escáner que CrowdSec reconoce en la puerta, una pregunta a mi asistente de IA, una intrusión frenada, la renovación de certificados, el cambio de IP, la actualización de contenedores, una noche de juegos…) en los que un paquete viaja de pieza en pieza mientras Hermes narra cada paso. El mapa muestra el estado real de cada pieza (LEDs) y, si algo cae de verdad, el **modo incidente** lo enseña nada más entrar: la unidad parpadea en rojo con su hora de caída, sale un aviso arriba y Hermes lo comenta (`?averia=plex` lo simula en tu navegador) y se pueden **comparar dos recorridos** a la vez. En **Rompe el servidor** el visitante provoca una avería (muere un disco del pool, se va la luz, Let's Encrypt no responde, se cae la base de datos de la web, se cae el runner del CI, OpenBao arranca sellado, borro un contenedor y lo restauro de la copia de esa noche), ve la pieza rota en rojo y cómo reacciona el resto, y al final un veredicto: cuánto se cayó y qué se perdió. En el **modo detective** el visitante investiga averías reales del homelab buscando pistas en el mapa hasta dar con la causa. Además: árbol de habilidades que crece y filtra los proyectos, un deslizador de antes/después (a mano frente a como código), una terminal (`neofetch`, `top` con el estado real del rack, `ls /rack`, `uptime`…) con **cuatro retos de bandera** sacados de averías reales (una ruta olvidada en Traefik, una instantánea de ZFS, una copia de 0 bytes por el PATH de cron y un log indiscreto). Se comprueban por SHA-256 y `/api/flags` cuenta cuántos visitantes resuelven cada uno, sin nombres, logros y formulario de contacto. La web mide las visitas en **anónimo**: `/api/visita` solo suma contadores por día, paso (entrar, tocar la sala, abrir una zona, recorrido, detective, misión, CV, contacto…) y modo (sala, página o móvil), una vez por pestaña, sin cookies, IP ni identificadores, y nada si el navegador pide no ser rastreado (DNT/GPC); `tools/visitas.sh` enseña el embudo con una llave privada (en `site.toml` solo va su SHA-256). Para quien tenga prisa hay una **vista rápida** con lo esencial y un **tour de un minuto**: ocho paradas en las que la página se mueve sola mientras Hermes narra (se pausa si el visitante toca la página). Un **panel de vista** en la barra elige tema claro u oscuro, quita las animaciones y los enanitos, y de 23:00 a 7:00 (hora de casa) los enanitos duermen. Al **entrar en una unidad** del rack, su frontal 1U se convierte en el de la página y la unidad sale como un cajón (View Transitions entre páginas); al volver, al revés, y entre unidades vecinas las bandejas se deslizan.

Cada pieza del servidor tiene su propia **unidad del rack**: una página a la que se entra como si sacaras un servidor de 1U (`/es/<pieza>/`, 25 en total, del router a los discos). Cada una enseña su mapa por dentro con recorridos animados, qué uso de cada habilidad, sus averías reales como adivinanza, cómo se construyó y por qué. La de **XPIFY** (mi proyecto final) trae además el cálculo de XP real para jugar con él, y la de **Hermes** un simulador de VRAM con las medidas reales y el turno de chat fase a fase. Se llega desde su pieza del laboratorio, desde la lista «El rack, unidad a unidad» de la portada (que se enciende al filtrar por habilidad), desde su misión, pasando de una unidad a la de arriba o la de abajo, o con `ssh <pieza>` en la terminal. Todo suena a sala de servidores (Web Audio sintetizado, sin ficheros), con un botón para silenciarlo y `sound on|off` en la terminal.

Los postmortems más útiles del homelab están además como **artículos** (`/es/blog/`): síntoma, diagnóstico paso a paso, causa, arreglo y lección, cada uno con su fecha, datos estructurados (TechArticle) y enlace a la unidad donde pasó. La portada enseña los tres últimos y cada unidad enlaza los suyos. Cada artículo tiene un **tipo** (avería, casi, mejora medida, montaje, resumen semanal o cambios del mes) y los postmortems llevan una **ficha** con impacto, cómo se detectó, tiempo caído y lección. El índice se filtra por tipo, tecnología y unidad, y se busca en el texto entero con `/{lang}/blog/index.json`, que se pide al empezar a escribir. Los filtros viajan en la URL. Cada lunes sale un **resumen semanal** con las versiones, vulnerabilidades y noticias de fuera que afectan al homelab, escrito por `tools/digest` y publicado solo si lo apruebo en Matrix (ver [docs/digest.md](docs/digest.md)).

La página de **repos** (`/es/repos/`) enseña los repositorios de mi GitLab, que son privados: para qué sirve cada uno, con qué está hecho, sus commits (en total, en 30 días y por semana) y los últimos cambios, que también salen en «Ahora mismo». Qué repos salen y su texto están en el contenido (`[[forge]]` de `site.toml`; los de BattlePros reutilizan el mapa de repos de su unidad). La actividad la escribe el host cada 15 minutos en `forja.json`, junto al estado del homelab (`publish_landing_forja.py` en infra-tf), así que la web no tiene credenciales ni red hacia Forgejo. Los mensajes se filtran dos veces, allí y en `src/forge.rs`: nada de direcciones, nombres internos, números de CT, secretos ni temas de seguridad; infra-tf sale solo con cifras y enlaza a su copia pública. Si `forja.json` falta o tiene más de 6 horas, la página dice para qué sirve cada repo, sin cifras.

## Cómo está hecha

- **Rust + Axum.** Las páginas se renderizan una vez al arrancar (plantillas `askama` compiladas) y se sirven desde memoria con ETag. Detrás de Cloudflare casi ninguna visita llega al servidor.
- **PostgreSQL + sqlx.** Las consultas se comprueban en compilación (los datos de `.sqlx/` permiten compilar sin base de datos). Los límites de envío del formulario se calculan con una sola consulta indexada, y la IP nunca se guarda: solo un hash con sal. El formulario pide el **motivo** (oferta de trabajo, proyecto, homelab u otro) y las ofertas llegan a Matrix destacadas en la primera línea del aviso.
- **Aviso a Matrix con bandeja de salida.** El mensaje se guarda primero y el aviso se reintenta (`FOR UPDATE SKIP LOCKED`) hasta que Matrix devuelve un `event_id`.
- **Casi sin dependencias en el navegador.** CSS y JS propios (unos 28 KB en total con brotli). La única excepción es el rack 3D: Three.js recortado y empaquetado con esbuild en `static/rack3d.min.js` (unos 120 KB con brotli), servido desde el propio servidor (la CSP no deja cargar nada de fuera) y pedido solo al acercarse a la sala. Todo funciona sin JavaScript; el rack 3D, el mapa, la terminal y los logros son una mejora encima.
- **Seguridad.** CSP estricta sin nada en línea, cabeceras HSTS/COOP/etc., Turnstile opcional, campo trampa, límites por IP y globales (que se cumplen aunque lleguen miles de envíos a la vez), formularios solo desde la propia web (`Sec-Fetch-Site`/`Origin`) y errores de la API que no describen su interior.
- **Trampas para IA en el contacto** (`src/aitrap.rs`). No bloquean; marcan el aviso a Matrix con lo que se vio:
  - una nota que solo leen las máquinas pide una palabra clave, que sale de la sal secreta y no está en el repositorio;
  - un campo invisible pide el nombre del modelo;
  - el navegador mide cómo se rellenó: un mensaje largo sin teclas ni pegado, o escrito más rápido de lo humano;
  - se buscan frases de plantilla («[tu nombre]»).

  El mensaje llega siempre; un bot de spam que rellena el campo trampa se sigue descartando.
- **CI/CD en mi propio GitLab.** El origen del repositorio está en casa (empezó en Forgejo el 14-10 y pasó a GitLab CE el 20-11). Cada push pasa el CI ([`.gitlab-ci.yml`](.gitlab-ci.yml)): formato, clippy, pruebas contra PostgreSQL, compilación, contenido válido, JS minificado válido y gitleaks sobre todo el historial. Lo hace en un runner sin secretos. Con `main` en verde, otro runner pasa un control de fugas a lo que aún no es público, despliega con Ansible y empuja ese commit aquí: este repositorio de GitHub es la copia pública y solo recibe lo que ya está desplegado. Cada resultado llega a Element. El CI de GitHub ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) repite las comprobaciones sobre la copia.

## Estructura

| Ruta | Qué hay |
|---|---|
| `content/site.toml` | Datos que no dependen del idioma: tecnologías, proyectos, piezas y grupos del servidor, recorridos y los repos de `/repos/` (`[[forge]]`) |
| `content/es.toml`, `content/en.toml` | Textos, con las mismas claves (el servidor no arranca si falta alguna) |
| `content/articles/*.toml` | Artículos: fecha, unidad, tecnologías, `kind` y textos ES/EN por secciones (con `impact`/`detected`/`downtime` en los postmortems y `links` a fuentes de fuera); se descubren solos (basta con añadir el fichero, con el slug como nombre) y se ordenan por fecha |
| `content/units/*.toml` | Unidades del rack (una por pieza del servidor): mapa, recorridos, averías y textos ES/EN; se validan contra `site.toml` y el orden del rack está en `src/unit.rs` |
| `templates/` | Plantillas HTML (y el avatar de Hermes en SVG) |
| `static/` | CSS (`app.css` común; `home.css`, `unit.css`, `blog.css` y `repos.css`, solo en sus páginas; se minifica al arrancar), JS (`app.js` para la portada, `unit.js` para las unidades, `sound.js` para el sonido, `prefs.js` para el panel de vista: tema, animaciones, enanitos y la noche en casa; `repos.js` pasa las fechas de `/repos/` a «hace 3 horas»), imágenes y CV (se compilan dentro del binario) |
| `tools/rack3d/` | Fuente de la sala 3D (`src/rack3d.js`: rack, cámara, recorridos y misión; `src/room.js`: paredes, tablero, mesa, ventana y puerta; `src/drawer.js`: lo de dentro de los cajones; `src/gnomes.js`: los enanitos) y su empaquetado: `npm ci && npm run build` escribe `static/rack3d.min.js`, que se versiona (el servidor no necesita Node). Three.js y esbuild van fijados en `package.json` |
| `tools/ux/` | Banco de pruebas de experiencia: visitas típicas con Playwright que sacan capturas y cifras (paneles que se pisan, scroll lateral, accesibilidad con axe…) sobre la portada generada con `landing dump-site` (`/repos/` con la muestra `tools/ux/forja-ejemplo.json`). Uso y visitas en `tools/ux/README.md`; registro de vueltas en `docs/UX.md` |
| `tools/visitas.sh` | Embudo de la medida anónima de visitas (`tools/visitas.sh [días]`): cuántas pestañas llegan a cada paso, por modo, y qué porcentaje de las que entran. Lee la llave de `~/.config/landing/visitas.token` |
| `assets/og/` | Fuentes (Inter Display y JetBrains Mono, recortadas a alfabeto latino; licencia OFL en `OFL.txt`) de las imágenes para compartir: cada unidad y artículo tiene la suya en `/og/{es,en}/{unit,blog}/<id>.png` (`src/og.rs`: SVG pasado a PNG con resvg la primera vez que se pide y guardado en memoria). `landing dump-og <dir>` las escribe todas para verlas |
| `migrations/` | Esquema de PostgreSQL |
| `src/` | Servidor |
| `.gitlab-ci.yml` | CI/CD en GitLab (comprobar y desplegar); `.github/workflows/`, el CI de la copia pública |
| `docs/PLAN.md` | Plan, decisiones y fases |

## Desarrollo

```sh
# PostgreSQL local y esquema para las macros de sqlx
export DATABASE_URL=postgres://postgres@127.0.0.1:5432/landing
cargo sqlx migrate run

cargo test                       # pruebas unitarias y de extremo a extremo (PostgreSQL real)
cargo clippy --all-targets -- -D warnings
cargo fmt --check

IP_HASH_SALT=una-sal-larga-de-desarrollo cargo run   # http://127.0.0.1:8080
cargo sqlx prepare -- --all-targets   # al cambiar alguna consulta
```

## Configuración (variables de entorno)

| Variable | Obligatoria | Para qué |
|---|---|---|
| `DATABASE_URL` | sí | Conexión a PostgreSQL |
| `IP_HASH_SALT` | sí | Sal secreta (16+ caracteres) del hash de IP |
| `BIND_ADDR` | no | Por defecto `127.0.0.1:8080` |
| `PUBLIC_URL` | no | URL canónica (por defecto `https://titopinardogutierrez.com`) |
| `TRUST_PROXY_HEADERS` | no | `true` solo si el tráfico llega únicamente por Traefik y Cloudflare |
| `DB_MAX_CONNECTIONS` | no | Tamaño del pool (8) |
| `LANDING_MAX_CONEXIONES` | no | Conexiones abiertas a la vez (8192); las que sobran esperan en la cola del kernel |
| `LANDING_ESPERA_CABECERAS` | no | Segundos sin petición antes de cerrar una conexión (10); mayor que lo que el proxy guarda una conexión quieta |
| `MATRIX_HOMESERVER`, `MATRIX_ACCESS_TOKEN`, `MATRIX_ROOM_ID` | no (juntas) | Aviso de mensajes nuevos |
| `TURNSTILE_SITE_KEY`, `TURNSTILE_SECRET` | no (juntas) | Captcha de Cloudflare |
| `GITHUB_USER` | no | Actividad pública reciente en "Ahora mismo" |
| `HOMELAB_STATUS_FILE` | no | JSON con `services_up`, `services_total`, `uptime_30d`, `updated_at`. En la misma carpeta se lee `forja.json`, la actividad de los repos de GitLab para `/repos/` |

`landing check` valida el contenido sin arrancar el servidor.
