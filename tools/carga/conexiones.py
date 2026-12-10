#!/usr/bin/env python3
"""Abre muchas conexiones keep-alive a la vez y las deja quietas.

Mide lo que cuesta a la web cada conexión abierta sin peticiones (lo que
hace un navegador o un proxy que guarda la conexión para la siguiente):
abre N conexiones, en cada una pide una página y la lee entera, y luego
las mantiene abiertas sin decir nada durante `--espera` segundos. Cada
`--paso` conexiones dice cuántas siguen vivas, para cruzarlo con la
memoria del servicio.

    conexiones.py http://web:8081/es/ 20000 --paso 2000 --espera 60

Se lanza en el generador (tools/carga/README.md): necesita muchos
ficheros abiertos (`ulimit -n`) y puertos de salida.
"""

import argparse
import asyncio
import sys
import time
from urllib.parse import urlsplit


async def abrir(host, puerto, peticion, vivas, fallos):
    try:
        r, w = await asyncio.wait_for(asyncio.open_connection(host, puerto), 30)
        w.write(peticion)
        await w.drain()
        # Cabeceras y cuerpo (Content-Length): la conexión queda libre para
        # la siguiente petición, como la deja un navegador.
        cab = await asyncio.wait_for(r.readuntil(b"\r\n\r\n"), 30)
        largo = 0
        for linea in cab.split(b"\r\n"):
            if linea.lower().startswith(b"content-length:"):
                largo = int(linea.split(b":", 1)[1])
        if largo:
            await asyncio.wait_for(r.readexactly(largo), 30)
        vivas.append((r, w))
    except Exception as e:  # noqa: BLE001 - se cuenta y se sigue
        fallos[type(e).__name__] = fallos.get(type(e).__name__, 0) + 1


async def main():
    a = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    a.add_argument("url")
    a.add_argument("total", type=int)
    a.add_argument("--paso", type=int, default=1000)
    a.add_argument("--espera", type=int, default=60, help="segundos quietas al final")
    a.add_argument("--a-la-vez", type=int, default=500, help="aperturas simultáneas")
    o = a.parse_args()

    u = urlsplit(o.url)
    host, puerto = u.hostname, u.port or 80
    peticion = (
        f"GET {u.path or '/'} HTTP/1.1\r\nHost: {u.netloc}\r\n"
        "Accept-Encoding: br\r\nUser-Agent: carga-conexiones\r\n\r\n"
    ).encode()

    vivas, fallos = [], {}
    sem = asyncio.Semaphore(o.a_la_vez)

    async def una():
        async with sem:
            await abrir(host, puerto, peticion, vivas, fallos)

    inicio = time.time()
    hechas = 0
    while hechas < o.total:
        n = min(o.paso, o.total - hechas)
        await asyncio.gather(*(una() for _ in range(n)))
        hechas += n
        # Las que el servidor ya cerró por su lado.
        vivas[:] = [(r, w) for r, w in vivas if not r.at_eof()]
        print(f"{time.time() - inicio:6.1f}s abiertas={hechas} vivas={len(vivas)} "
              f"fallos={sum(fallos.values())} {fallos or ''}", flush=True)
        await asyncio.sleep(2)

    for s in range(0, o.espera, 5):
        await asyncio.sleep(5)
        vivas[:] = [(r, w) for r, w in vivas if not r.at_eof()]
        print(f"{time.time() - inicio:6.1f}s quietas vivas={len(vivas)}", flush=True)

    for _, w in vivas:
        w.close()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        sys.exit(130)
