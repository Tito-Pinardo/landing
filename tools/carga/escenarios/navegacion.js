// Usuarios reales navegando: portada con todos sus recursos, se quedan
// leyendo unos segundos, abren alguna unidad o el blog, y se van.
// Escalon = NIVEL usuarios a la vez durante DURACION.
import http from 'k6/http';
import { check, sleep, group } from 'k6';
import { BASE, ESCRIBE, NIVEL, opcionesBase, cabeceras, paginas, recursosDe, una, pausa } from './comun.js';

export const options = Object.assign(opcionesBase(), {
  scenarios: {
    navegacion: {
      executor: 'ramping-vus',
      startVUs: 0,
      stages: [
        { duration: '15s', target: Number(NIVEL) },
        { duration: __ENV.DURACION || '60s', target: Number(NIVEL) },
        { duration: '5s', target: 0 },
      ],
      gracefulRampDown: '5s',
    },
  },
  thresholds: { http_req_failed: ['rate<0.01'], 'http_req_duration{tipo:html}': ['p(95)<800'],
    'http_req_duration{tipo:estatico}': ['p(95)<500'], 'http_req_duration{tipo:api}': ['p(95)<500'] },
});

export function setup() {
  return paginas();
}

function abrir(ruta, sitio) {
  const r = http.get(`${BASE}${ruta}`, { headers: cabeceras(), tags: { tipo: 'html' } });
  check(r, { 'pagina 200': (x) => x.status === 200 });
  const recursos = recursosDe(r.body).filter((p) => !sitio.cache.has(p));
  if (recursos.length) {
    // El navegador los pide en paralelo y luego los tiene en cache.
    const rs = http.batch(recursos.map((p) => ['GET', `${BASE}${p}`, null,
      { headers: cabeceras(), tags: { tipo: 'estatico' } }]));
    rs.forEach((x) => check(x, { 'estatico 200': (y) => y.status === 200 }));
    recursos.forEach((p) => sitio.cache.add(p));
  }
  return r;
}

export default function (p) {
  const sitio = { cache: new Set() };
  const lang = Math.random() < 0.8 ? 'es' : 'en';
  group('portada', () => abrir(`/${lang}/`, sitio));
  if (ESCRIBE) {
    http.post(`${BASE}/api/visita`, JSON.stringify({ step: 'entrada', mode: Math.random() < 0.6 ? 'sala' : 'movil' }),
      { headers: cabeceras({ 'Content-Type': 'application/json' }), tags: { tipo: 'api' } });
  }
  sleep(pausa(3, 10));
  const mios = (l) => l.filter((x) => x.startsWith(`/${lang}/`));
  const n = Math.floor(pausa(1, 4));
  for (let i = 0; i < n; i++) {
    const d = Math.random();
    if (d < 0.6) group('unidad', () => abrir(una(mios(p.unidades)), sitio));
    else if (d < 0.8) group('blog', () => abrir(una(mios(p.blogs)), sitio));
    else group('articulo', () => abrir(una(mios(p.articulos)), sitio));
    sleep(pausa(5, 20));
  }
}

export { handleSummary } from './resumen.js';
