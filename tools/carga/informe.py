#!/usr/bin/env python3
"""Informe comparativo de las pruebas de carga (tools/carga/README.md).

    python3 tools/carga/informe.py <carpeta de resultados>... [-o informe.html]

Junta todos los escalones (<serie>-<nivel>.json de k6 y .metricas.csv del
host) y dibuja, por tipo de carga, como cambian latencia, peticiones/s,
fallos y CPU/RAM de los servidores segun sube la carga. Un HTML sin
dependencias: se abre en cualquier navegador.
"""
import argparse
import csv
import html
import json
import pathlib
import statistics
import time

GRUPOS = [
    ("usuarios", "Usuarios navegando y mandando formularios",
     "Usuarios a la vez", lambda p: p["escenario"] in ("navegacion", "formularios")),
    ("saturacion", "Saturación: peticiones por segundo fijas",
     "Peticiones por segundo pedidas", lambda p: p["escenario"] == "saturacion"),
    ("ataques", "Pruebas malintencionadas (contra la copia de pruebas)",
     "Peticiones por segundo pedidas", lambda p: p["escenario"] == "abuso"),
]
METRICAS = [
    ("p50", "Latencia mediana (ms)", "ms"),
    ("p95", "Latencia p95 (ms)", "ms"),
    ("p99", "Latencia p99 (ms)", "ms"),
    ("rps", "Peticiones por segundo conseguidas", "/s"),
    ("fallos", "Fallos (%)", "%"),
    ("cpu_landing", "CPU de la landing (CT, % de un núcleo, media)", "%"),
    ("cpu_traefik", "CPU de Traefik (CT, % de un núcleo, media)", "%"),
    ("cpu_router", "CPU del router (media; con la VPN, k6 pasa por su WireGuard)", "%"),
    ("mem_landing", "RAM de la landing (CT, MB, máximo)", "MB"),
]
NOMBRE_DESTINO = {"real": "landing real, directo", "copia": "copia de pruebas, directo",
                  "traefik": "landing real, por Traefik"}


def serie_de(p):
    base = p["escenario"] + (f" · {p['ataque']}" if p["ataque"] else "")
    ronda = f" ({p['etiqueta']})" if p.get("etiqueta") else ""
    return f"{base} — {NOMBRE_DESTINO.get(p['destino'], p['destino'])}{ronda}"


def leer(carpetas, ct_landing, ct_traefik):
    filas = []
    for c in carpetas:
        for f in sorted(pathlib.Path(c).glob("*.json")):
            try:
                d = json.loads(f.read_text())
            except ValueError:
                continue
            if "prueba" not in d:
                continue
            p, m = d["prueba"], d["metrics"]
            dur = m.get("http_req_duration", {}).get("values", {})
            fila = {
                "serie": serie_de(p), "prueba": p, "nivel": p["nivel"],
                "p50": dur.get("med"), "p95": dur.get("p(95)"), "p99": dur.get("p(99)"), "max": dur.get("max"),
                "rps": m.get("http_reqs", {}).get("values", {}).get("rate"),
                "peticiones": m.get("http_reqs", {}).get("values", {}).get("count"),
                "fallos": 100 * m.get("http_req_failed", {}).get("values", {}).get("rate", 0),
                "html": f.with_suffix(".html").name if f.with_suffix(".html").exists() else None,
                "fichero": f.name,
            }
            for k, v in m.items():  # p95 por tipo de peticion
                if k.startswith("http_req_duration{tipo:"):
                    fila[f"p95 {k[23:-1]}"] = v["values"].get("p(95)")
            csvf = f.with_name(f.stem + ".metricas.csv")
            if csvf.exists():
                ini = int(p.get("inicio") or 0) + 10  # fuera la subida
                cpu = {ct_landing: [], ct_traefik: [], "router": []}
                mem = []
                for ts, ct, c_, mb in csv.reader(csvf.open()):
                    if int(ts) < ini or ct not in cpu:
                        continue
                    cpu[ct].append(float(c_))
                    if ct == ct_landing:
                        mem.append(float(mb))
                if cpu[ct_landing]:
                    fila["cpu_landing"] = statistics.mean(cpu[ct_landing])
                    fila["cpu_landing_max"] = max(cpu[ct_landing])
                if cpu[ct_traefik]:
                    fila["cpu_traefik"] = statistics.mean(cpu[ct_traefik])
                if cpu["router"]:
                    fila["cpu_router"] = statistics.mean(cpu["router"])
                    fila["cpu_router_max"] = max(cpu["router"])
                if mem:
                    fila["mem_landing"] = max(mem)
            filas.append(fila)
    return filas


PLANTILLA = """<!DOCTYPE html>
<html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Pruebas de carga de la landing</title>
<style>
.viz-root{color-scheme:light;--surface-1:#fff;--surface-2:#f6f6f4;--text-primary:#191919;--text-secondary:#666;
 --grid:#e6e6e3;--axis:#bdbdb8;
 --s1:#257de0;--s2:#f47230;--s3:#00b894;--s4:#f2a600;--s5:#ee7fac;--s6:#008a17;--s7:#6a4ce2;--s8:#ec4647}
@media (prefers-color-scheme:dark){:root:where(:not([data-theme="light"])) .viz-root{color-scheme:dark;
 --surface-1:#191919;--surface-2:#222;--text-primary:#efefef;--text-secondary:#9c9c9c;--grid:#2e2e2e;--axis:#4a4a4a;
 --s1:#338ced;--s2:#e76624;--s3:#00a888;--s4:#d28e05;--s5:#e24d8b;--s6:#0aac23;--s7:#9887ef;--s8:#eb6263}}
:root[data-theme="dark"] .viz-root{color-scheme:dark;--surface-1:#191919;--surface-2:#222;--text-primary:#efefef;
 --text-secondary:#9c9c9c;--grid:#2e2e2e;--axis:#4a4a4a;--s1:#338ced;--s2:#e76624;--s3:#00a888;--s4:#d28e05;
 --s5:#e24d8b;--s6:#0aac23;--s7:#9887ef;--s8:#eb6263}
body{margin:0}
.viz-root{background:var(--surface-1);color:var(--text-primary);font:14px/1.45 system-ui,-apple-system,sans-serif;
 padding:24px;min-height:100vh;box-sizing:border-box}
h1{font-size:22px;margin:0 0 4px}h2{font-size:18px;margin:36px 0 4px}h3{font-size:14px;margin:0 0 6px;font-weight:600}
.sub{color:var(--text-secondary);margin:0 0 12px}
.leyenda{display:flex;flex-wrap:wrap;gap:6px 18px;margin:10px 0 14px}
.leyenda button{all:unset;cursor:pointer;display:inline-flex;align-items:center;gap:6px;color:var(--text-primary)}
.leyenda button[aria-pressed="false"]{opacity:.4}
.leyenda i{width:14px;height:3px;border-radius:2px;display:inline-block}
.rejilla{display:grid;grid-template-columns:repeat(auto-fill,minmax(420px,1fr));gap:18px}
.graf{background:var(--surface-2);border-radius:8px;padding:12px 12px 6px;position:relative}
svg{display:block;width:100%;height:auto;overflow:hidden}
svg text{fill:var(--text-secondary);font-size:11px}
.punta{position:absolute;pointer-events:none;background:var(--surface-1);color:var(--text-primary);
 border:1px solid var(--axis);border-radius:6px;padding:6px 8px;font-size:12px;white-space:nowrap;display:none;
 box-shadow:0 2px 8px rgba(0,0,0,.15);z-index:2}
details{margin-top:14px}summary{cursor:pointer;color:var(--text-secondary)}
table{border-collapse:collapse;font-size:12px;margin-top:8px;font-variant-numeric:tabular-nums}
th,td{padding:3px 8px;text-align:right;border-bottom:1px solid var(--grid)}th:first-child,td:first-child{text-align:left}
a{color:var(--s1)}
.nota{color:var(--text-secondary);font-size:12px;margin-top:6px}
</style></head>
<body><div class="viz-root">
<h1>Pruebas de carga de la landing</h1>
<p class="sub">__SUB__</p>
<div id="raiz"></div>
</div>
<script>
const DATOS = __DATOS__;
const GRUPOS = __GRUPOS__;
const METRICAS = __METRICAS__;
const raiz = document.getElementById('raiz');
const ns = 'http://www.w3.org/2000/svg';
const el = (t, a, p) => { const e = document.createElementNS(ns, t); for (const k in a) e.setAttribute(k, a[k]); if (p) p.appendChild(e); return e; };
const fmt = (v, u) => v == null ? '–' : (Math.abs(v) >= 100 ? Math.round(v).toLocaleString('es') : v.toLocaleString('es', {maximumFractionDigits: 1})) + (u === '%' ? ' %' : u ? ' ' + u : '');

for (const [gid, titulo, ejeX] of GRUPOS) {
  const filas = DATOS.filter(f => f.grupo === gid);
  if (!filas.length) continue;
  const series = [...new Set(filas.map(f => f.serie))].sort();
  const color = s => `var(--s${(series.indexOf(s) % 8) + 1})`;
  const ocultas = new Set();
  const sec = document.createElement('section');
  sec.innerHTML = `<h2>${titulo}</h2><p class="sub">Eje horizontal: ${ejeX.toLowerCase()} (escala logarítmica). Cada punto es un escalón de la prueba.</p>`;
  const ley = document.createElement('div'); ley.className = 'leyenda';
  const rej = document.createElement('div'); rej.className = 'rejilla';
  sec.append(ley, rej); raiz.appendChild(sec);
  const dibujos = [];
  for (const s of series) {
    const b = document.createElement('button'); b.setAttribute('aria-pressed', 'true');
    b.innerHTML = `<i style="background:${color(s)}"></i>${s}`;
    b.onclick = () => { ocultas.has(s) ? ocultas.delete(s) : ocultas.add(s); b.setAttribute('aria-pressed', !ocultas.has(s)); dibujos.forEach(f => f()); };
    ley.appendChild(b);
  }
  const niveles = [...new Set(filas.map(f => f.nivel))].sort((a, b) => a - b);
  for (const [clave, nombre, unidad] of METRICAS) {
    if (!filas.some(f => f[clave] != null)) continue;
    const caja = document.createElement('div'); caja.className = 'graf';
    caja.innerHTML = `<h3>${nombre}</h3>`;
    const punta = document.createElement('div'); punta.className = 'punta'; caja.appendChild(punta);
    rej.appendChild(caja);
    const W = 460, H = 220, m = {l: 48, r: 12, t: 8, b: 28};
    const svg = el('svg', {viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': nombre}, caja);
    const dibujar = () => {
      svg.replaceChildren();
      const vis = filas.filter(f => !ocultas.has(f.serie) && f[clave] != null);
      const xmin = Math.log10(Math.max(1, niveles[0])), xmax = Math.log10(Math.max(niveles[niveles.length - 1], niveles[0] * 1.5));
      const X = v => m.l + (Math.log10(Math.max(1, v)) - xmin) / ((xmax - xmin) || 1) * (W - m.l - m.r);
      // Escala minima por unidad: con todo a 0 no se inventan decimales.
      const suelo = {'%': 5, ms: 10, '/s': 5, MB: 100}[unidad] || 1;
      let ymax = Math.max(suelo, ...vis.map(f => f[clave]));
      const paso = Math.pow(10, Math.floor(Math.log10(ymax / 4)));
      const tick = [1, 2, 2.5, 5, 10].map(k => k * paso).find(k => ymax / k <= 5);
      const marcas = Math.ceil(ymax / tick - 1e-9);
      ymax = marcas * tick;
      const Y = v => H - m.b - v / ymax * (H - m.t - m.b);
      for (let i = 0; i <= marcas; i++) {
        const v = i * tick;
        el('line', {x1: m.l, x2: W - m.r, y1: Y(v), y2: Y(v), stroke: 'var(--grid)', 'stroke-width': 1}, svg);
        el('text', {x: m.l - 6, y: Y(v) + 4, 'text-anchor': 'end'}, svg).textContent = fmt(v, '').trim();
      }
      for (const n of niveles) el('text', {x: X(n), y: H - 8, 'text-anchor': 'middle'}, svg).textContent = n;
      el('line', {x1: m.l, x2: W - m.r, y1: H - m.b, y2: H - m.b, stroke: 'var(--axis)', 'stroke-width': 1}, svg);
      for (const s of series) {
        if (ocultas.has(s)) continue;
        const pts = vis.filter(f => f.serie === s).sort((a, b) => a.nivel - b.nivel);
        if (!pts.length) continue;
        el('path', {d: pts.map((f, i) => `${i ? 'L' : 'M'}${X(f.nivel)},${Y(f[clave])}`).join(''), fill: 'none',
          stroke: color(s), 'stroke-width': 2, 'stroke-linejoin': 'round', 'stroke-linecap': 'round'}, svg);
        for (const f of pts) {
          el('circle', {cx: X(f.nivel), cy: Y(f[clave]), r: 4, fill: color(s), stroke: 'var(--surface-2)', 'stroke-width': 2}, svg);
          const hit = el('circle', {cx: X(f.nivel), cy: Y(f[clave]), r: 12, fill: 'transparent'}, svg);
          hit.onmouseenter = () => {
            punta.innerHTML = `<b>${s}</b><br>${ejeX}: ${f.nivel}<br>${nombre}: <b>${fmt(f[clave], unidad)}</b>` +
              (f.fallos ? `<br>fallos: ${fmt(f.fallos, '%')}` : '');
            punta.style.display = 'block';
            const r = svg.getBoundingClientRect(), k = r.width / W;
            punta.style.left = Math.min(X(f.nivel) * k + 12, r.width - punta.offsetWidth) + 'px';
            punta.style.top = (Y(f[clave]) * k + 20) + 'px';
          };
          hit.onmouseleave = () => { punta.style.display = 'none'; };
        }
      }
    };
    dibujos.push(dibujar); dibujar();
  }
  // Tabla con todos los numeros y el panel de k6 de cada escalon.
  const extra = [...new Set(filas.flatMap(f => Object.keys(f).filter(k => k.startsWith('p95 '))))].sort();
  const det = document.createElement('details');
  det.innerHTML = `<summary>Tabla con todos los números de este apartado</summary>`;
  const t = document.createElement('table');
  t.innerHTML = `<tr><th>Serie</th><th>Nivel</th><th>Peticiones</th><th>Pet./s</th><th>Fallos</th><th>Mediana</th><th>p95</th><th>p99</th><th>Máx.</th>` +
    extra.map(k => `<th>${k} (ms)</th>`).join('') + `<th>CPU landing</th><th>máx.</th><th>CPU Traefik</th><th>CPU router</th><th>máx.</th><th>RAM landing</th><th>Panel k6</th></tr>` +
    filas.sort((a, b) => a.serie.localeCompare(b.serie) || a.nivel - b.nivel).map(f =>
      `<tr><td>${f.serie}</td><td>${f.nivel}</td><td>${fmt(f.peticiones, '')}</td><td>${fmt(f.rps, '')}</td><td>${fmt(f.fallos, '%')}</td>` +
      `<td>${fmt(f.p50, 'ms')}</td><td>${fmt(f.p95, 'ms')}</td><td>${fmt(f.p99, 'ms')}</td><td>${fmt(f.max, 'ms')}</td>` +
      extra.map(k => `<td>${fmt(f[k], '')}</td>`).join('') +
      `<td>${fmt(f.cpu_landing, '%')}</td><td>${fmt(f.cpu_landing_max, '%')}</td><td>${fmt(f.cpu_traefik, '%')}</td><td>${fmt(f.cpu_router, '%')}</td><td>${fmt(f.cpu_router_max, '%')}</td><td>${fmt(f.mem_landing, 'MB')}</td>` +
      `<td>${f.html ? `<a href="${f.html}">abrir</a>` : '–'}</td></tr>`).join('');
  det.appendChild(t); sec.appendChild(det);
}
</script></body></html>
"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("carpetas", nargs="+")
    ap.add_argument("-o", "--salida")
    ap.add_argument("--ct-landing", default="125")
    ap.add_argument("--ct-traefik", default="209")
    a = ap.parse_args()
    filas = leer(a.carpetas, a.ct_landing, a.ct_traefik)
    for f in filas:
        f["grupo"] = next((g for g, _, _, es in GRUPOS if es(f["prueba"])), "otros")
        del f["prueba"]
    salida = pathlib.Path(a.salida or pathlib.Path(a.carpetas[0]) / "informe.html")
    sub = (f"{len(filas)} escalones · generado el {time.strftime('%d-%m-%Y %H:%M')}. "
           "Todo desde dentro de casa (sin Cloudflare): k6 en el Mac contra la landing directa, "
           "su copia de pruebas y el Traefik interno.")
    salida.write_text(PLANTILLA
                      .replace("__SUB__", html.escape(sub))
                      .replace("__DATOS__", json.dumps(filas, ensure_ascii=False))
                      .replace("__GRUPOS__", json.dumps([g[:3] for g in GRUPOS], ensure_ascii=False))
                      .replace("__METRICAS__", json.dumps(METRICAS, ensure_ascii=False)))
    print(salida)


if __name__ == "__main__":
    main()
