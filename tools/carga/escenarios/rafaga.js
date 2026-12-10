// Auditoría (tools/carga/auditoria.sh): ráfaga de envíos desde UNA IP contra el formulario.
// Esperado: 3 aceptados (tope por IP y hora), el resto 429, ningún 5xx,
// y ninguna respuesta con rutas, trazas o nombres internos.
import http from "k6/http";
import { check } from "k6";
import { Counter } from "k6/metrics";
const codigos = { 200: new Counter("c200"), 429: new Counter("c429"), 422: new Counter("c422"), otro: new Counter("cotro") };
const fuga = new Counter("fugas");
export const options = {
  scenarios: { rafaga: { executor: "constant-arrival-rate", rate: 500, timeUnit: "1s", duration: "20s", preAllocatedVUs: 200, maxVUs: 1000 } },
  thresholds: { cotro: ["count==0"], fugas: ["count==0"], c200: ["count<=3"] },
};
const URL = __ENV.URL || "http://127.0.0.1:18080";
const FUGAS = /panicked|stack backtrace|\/home\/|\/opt\/|src\/[a-z_]+\.rs|sqlx|postgres|SELECT |at line \d+ column/i;
export default function () {
  const r = http.post(`${URL}/api/contact?lang=es`, JSON.stringify({
    name: "Auditoria k6", email: "auditoria@example.com", company: "",
    message: `Prueba de ráfaga ${__VU}-${__ITER} para el límite de envíos.`, website: "", turnstile_token: "",
  }), { headers: { "Content-Type": "application/json" } });
  (codigos[r.status] || codigos.otro).add(1);
  if (r.body && FUGAS.test(r.body)) fuga.add(1);
  check(r, { "200 o 429": (x) => x.status === 200 || x.status === 429 });
}
