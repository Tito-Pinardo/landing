// Usuarios que entran, escriben y mandan el formulario de contacto. Solo
// contra la copia de pruebas (ESCRIBE=1): cada envio que pasa los limites es
// una fila en contact_messages. Con IPS=1 cada usuario es una IP distinta.
// Limites de la landing: 3 por IP y hora, 10 por IP y dia, 60 en total por
// hora: pasado eso, 429 (lo esperado) y solo cuesta la consulta de limites.
import http from 'k6/http';
import { check, sleep } from 'k6';
import { Counter } from 'k6/metrics';
import { BASE, ESCRIBE, NIVEL, opcionesBase, cabeceras, pausa } from './comun.js';

const enviados = new Counter('formularios_guardados');
const frenados = new Counter('formularios_limitados');

export const options = Object.assign(opcionesBase(), {
  scenarios: {
    formularios: {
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
  thresholds: { 'http_req_duration{tipo:formulario}': ['p(95)<1000'], 'http_req_duration{tipo:html}': ['p(95)<800'] },
});

export function setup() {
  if (!ESCRIBE) throw new Error('formularios.js solo contra la copia de pruebas (ESCRIBE=1)');
}

export default function () {
  const r0 = http.get(`${BASE}/es/`, { headers: cabeceras(), tags: { tipo: 'html' } });
  check(r0, { 'pagina 200': (x) => x.status === 200 });
  sleep(pausa(2, 8)); // escribe el mensaje
  const cuerpo = {
    name: `Prueba k6 ${__VU}-${__ITER}`,
    email: `k6+${__VU}.${__ITER}@example.com`,
    company: 'Pruebas de carga',
    topic: 'other',
    message: `Mensaje de prueba de carga numero ${__ITER} del usuario ${__VU}. `.repeat(3),
    typed: 180, pasted: false, elapsed_ms: 40000,
  };
  const r = http.post(`${BASE}/api/contact?lang=es`, JSON.stringify(cuerpo),
    { headers: cabeceras({ 'Content-Type': 'application/json' }), tags: { tipo: 'formulario' },
      responseCallback: http.expectedStatuses(200, 429) });
  check(r, { 'formulario 200 o 429': (x) => x.status === 200 || x.status === 429 });
  if (r.status === 200) enviados.add(1);
  if (r.status === 429) frenados.add(1);
  sleep(pausa(5, 15));
}

export { handleSummary } from './resumen.js';
