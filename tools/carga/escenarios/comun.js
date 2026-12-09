// Comun a todos los escenarios de k6 (tools/carga/README.md).
//
// Variables de entorno (las pone lanzar.sh):
//   BASE      URL de la landing (directo al CT o por Traefik).
//   HOST_IP   si se va por Traefik: IP del Traefik interno; BASE lleva el
//             nombre publico y k6 lo resuelve a esa IP (sin salir de casa).
//   ESCRIBE   "1" solo contra la copia de pruebas: manda visitas y
//             formularios. Contra la landing real, solo lecturas.
//   IPS       "1" para que cada usuario virtual parezca otra IP
//             (CF-Connecting-IP, que la landing cree si viene de su proxy).
//   NIVEL     usuarios (o peticiones/s) del escalon, para el informe.
import http from 'k6/http';
import { check } from 'k6';

export const BASE = __ENV.BASE;
export const ESCRIBE = __ENV.ESCRIBE === '1';
export const NIVEL = __ENV.NIVEL || '0';

// k6 no tiene URL: esquema://host[:puerto]/ruta
export function partes(u) {
  const m = /^(\w+):\/\/([^/:]+)(?::\d+)?(\/[^?#]*)?/.exec(u);
  return { host: m[2], ruta: m[3] || '/' };
}

export function opcionesBase() {
  const o = {
    discardResponseBodies: false,
    insecureSkipTLSVerify: false,
    summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
    tags: { nivel: NIVEL },
  };
  if (__ENV.HOST_IP) {
    o.hosts = { [partes(BASE).host]: __ENV.HOST_IP };
  }
  return o;
}

// Una IP publica inventada por usuario virtual (estable en toda su visita).
export function ipFalsa() {
  const v = __VU;
  return `100.${64 + (v >> 16) % 64}.${(v >> 8) & 255}.${v & 255}`;
}

export function cabeceras(extra) {
  const h = Object.assign({
    'User-Agent': 'Mozilla/5.0 (Macintosh; Intel Mac OS X 15_2) k6-pruebas-de-casa',
    'Accept-Language': 'es-ES,es;q=0.9',
    // Lo que pide un navegador de hoy (k6 descomprime br y gzip solo). Sin
    // esto la web manda todo sin comprimir y el cuello es la red, no el CT.
    'Accept-Encoding': 'gzip, deflate, br, zstd',
  }, extra || {});
  if (__ENV.IPS === '1') h['CF-Connecting-IP'] = ipFalsa();
  return h;
}

// Paginas reales sacadas del sitemap una vez por prueba (setup).
export function paginas() {
  const r = http.get(`${BASE}/sitemap.xml`, { headers: cabeceras(), tags: { nombre: 'sitemap' } });
  check(r, { 'sitemap 200': (x) => x.status === 200 });
  const urls = [];
  for (const m of String(r.body).matchAll(/<loc>([^<]+)<\/loc>/g)) urls.push(partes(m[1]).ruta);
  const de = (re) => urls.filter((p) => re.test(p));
  return {
    portadas: de(/^\/(es|en)\/$/),
    unidades: de(/^\/(es|en)\/(?!blog\/|repos\/)[^/]+\/$/),
    articulos: de(/^\/(es|en)\/blog\/[^/]+\/$/),
    blogs: de(/^\/(es|en)\/blog\/$/),
    todas: urls,
  };
}

// Lo que pide un navegador tras el HTML: CSS, JS e iconos de /static/.
export function recursosDe(html) {
  const s = new Set();
  for (const m of String(html).matchAll(/(?:href|src)="(\/static\/[^"]+)"/g)) s.add(m[1]);
  return [...s];
}

export function una(lista) {
  return lista[Math.floor(Math.random() * lista.length)];
}

export function pausa(min, max) {
  return min + Math.random() * (max - min);
}
