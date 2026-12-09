// Pruebas malintencionadas, SOLO contra la copia de pruebas (ESCRIBE=1).
// NIVEL = peticiones por segundo. ATAQUE elige cual:
//   visitas         POST /api/visita sin parar: todas suman en la misma fila
//                   de visit_steps (cerrojo de fila en Postgres).
//   form_una_ip     formularios validos desde una IP: tras 3, todo 429; mide
//                   lo que cuesta la consulta de limites.
//   form_muchas_ip  formularios con una IP distinta cada vez: pasan el
//                   limite por IP y chocan con el global (60/h).
//   cuerpo_grande   64 KB a /api/contact: el limite de 16 KB debe cortarlo.
//   json_roto       JSON mal formado a /api/contact.
//   paginas_404     rutas inventadas: cuanto cuesta pintar el 404.
//   og              imagenes para compartir, buenas (cache) y malas (404).
//   flags           retos falsos a /api/flags.
import http from 'k6/http';
import { check } from 'k6';
import { BASE, ESCRIBE, NIVEL, opcionesBase, cabeceras } from './comun.js';

const ATAQUE = __ENV.ATAQUE || 'visitas';
const ritmo = Number(NIVEL);
export const options = Object.assign(opcionesBase(), {
  tags: { nivel: NIVEL, ataque: ATAQUE },
  scenarios: {
    abuso: {
      executor: 'constant-arrival-rate',
      rate: ritmo,
      timeUnit: '1s',
      duration: __ENV.DURACION || '60s',
      preAllocatedVUs: Math.min(Math.max(50, ritmo), 2000),
      maxVUs: Math.min(Math.max(200, ritmo * 4), Number(__ENV.MAXVUS || 4000)),
    },
  },
});

export function setup() {
  if (!ESCRIBE) throw new Error('abuso.js solo contra la copia de pruebas (ESCRIBE=1)');
}

const JSONH = { 'Content-Type': 'application/json' };
const esperados = http.expectedStatuses({ min: 200, max: 299 }, 400, 404, 413, 415, 422, 429);
const azar = () => Math.random().toString(36).slice(2, 10);
const ipAzar = () => `100.${64 + Math.floor(Math.random() * 64)}.${Math.floor(Math.random() * 256)}.${Math.floor(Math.random() * 256)}`;

function formulario(extra) {
  return JSON.stringify(Object.assign({
    name: 'Abuso k6', email: `k6+${azar()}@example.com`, topic: 'other',
    message: 'Prueba malintencionada de carga contra la copia de pruebas.',
  }, extra || {}));
}

export default function () {
  let r;
  const op = { tags: { tipo: ATAQUE }, responseCallback: esperados };
  switch (ATAQUE) {
    case 'visitas':
      r = http.post(`${BASE}/api/visita`, JSON.stringify({ step: 'entrada', mode: 'sala' }),
        Object.assign(op, { headers: cabeceras(JSONH) }));
      break;
    case 'form_una_ip':
      r = http.post(`${BASE}/api/contact?lang=es`, formulario(),
        Object.assign(op, { headers: cabeceras(Object.assign({ 'CF-Connecting-IP': '100.64.0.1' }, JSONH)) }));
      break;
    case 'form_muchas_ip':
      r = http.post(`${BASE}/api/contact?lang=es`, formulario(),
        Object.assign(op, { headers: cabeceras(Object.assign({ 'CF-Connecting-IP': ipAzar() }, JSONH)) }));
      break;
    case 'cuerpo_grande':
      r = http.post(`${BASE}/api/contact?lang=es`, formulario({ message: 'x'.repeat(64 * 1024) }),
        Object.assign(op, { headers: cabeceras(JSONH) }));
      break;
    case 'json_roto':
      r = http.post(`${BASE}/api/contact?lang=es`, '{"name": "a", "message": ' + azar(),
        Object.assign(op, { headers: cabeceras(JSONH) }));
      break;
    case 'paginas_404':
      r = http.get(`${BASE}/es/${azar()}/${azar()}/`, Object.assign(op, { headers: cabeceras() }));
      break;
    case 'og':
      r = http.get(Math.random() < 0.5 ? `${BASE}/og/es/unit/amp.png` : `${BASE}/og/es/unit/${azar()}.png`,
        Object.assign(op, { headers: cabeceras() }));
      break;
    case 'flags':
      r = http.post(`${BASE}/api/flags`, JSON.stringify({ flag: `flag{${azar()}}` }),
        Object.assign(op, { headers: cabeceras(JSONH) }));
      break;
    default:
      throw new Error(`ATAQUE desconocido: ${ATAQUE}`);
  }
  check(r, { 'responde (sin 5xx ni cortes)': (x) => x.status > 0 && x.status < 500 });
}

export { handleSummary } from './resumen.js';
