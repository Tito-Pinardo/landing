// Saturacion: peticiones por segundo fijas (NIVEL), sin pausas, mezcla de
// paginas y estaticos como la de un dia con mucho trafico. Busca el codo:
// a partir de que ritmo se dispara la latencia o salen errores.
import http from 'k6/http';
import { check } from 'k6';
import { NIVEL, BASE, opcionesBase, cabeceras, paginas, una } from './comun.js';

const ritmo = Number(NIVEL);
export const options = Object.assign(opcionesBase(), {
  scenarios: {
    saturacion: {
      executor: 'constant-arrival-rate',
      rate: ritmo,
      timeUnit: '1s',
      duration: __ENV.DURACION || '60s',
      preAllocatedVUs: Math.min(Math.max(50, ritmo), 2000),
      maxVUs: Math.min(Math.max(200, ritmo * 4), Number(__ENV.MAXVUS || 4000)),
    },
  },
  thresholds: { http_req_failed: ['rate<0.01'], http_req_duration: ['p(95)<1000'],
    'http_req_duration{tipo:html}': ['p(95)<800'], 'http_req_duration{tipo:estatico}': ['p(95)<500'] },
});

export function setup() {
  return paginas();
}

const ESTATICOS = ['/static/app.css', '/static/app.js', '/static/home.css', '/static/favicon.svg'];

export default function (p) {
  const d = Math.random();
  const ruta = d < 0.5 ? una(p.todas) : d < 0.6 ? una(p.portadas) : una(ESTATICOS);
  const r = http.get(`${BASE}${ruta}`, { headers: cabeceras(), tags: { tipo: ruta.startsWith('/static/') ? 'estatico' : 'html' } });
  check(r, { '200': (x) => x.status === 200 });
}

export { handleSummary } from './resumen.js';
