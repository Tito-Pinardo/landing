// Resumen de cada escalon: JSON completo para el informe (SALIDA) y unas
// lineas por pantalla.
export function handleSummary(d) {
  const m = d.metrics;
  const dur = m.http_req_duration ? m.http_req_duration.values : {};
  const f = (x) => (x === undefined ? '-' : x.toFixed(1));
  const linea = [
    `nivel=${__ENV.NIVEL} escenario=${__ENV.ESCENARIO} ${__ENV.ATAQUE || ''} destino=${__ENV.DESTINO}`,
    `  peticiones=${m.http_reqs ? m.http_reqs.values.count : 0} (${f(m.http_reqs && m.http_reqs.values.rate)}/s)` +
      `  fallos=${f(100 * (m.http_req_failed ? m.http_req_failed.values.rate : 0))}%`,
    `  ms: med=${f(dur.med)} p95=${f(dur['p(95)'])} p99=${f(dur['p(99)'])} max=${f(dur.max)}`,
  ].join('\n') + '\n';
  const out = { stdout: linea };
  if (__ENV.SALIDA) out[__ENV.SALIDA] = JSON.stringify(Object.assign(d, {
    prueba: { escenario: __ENV.ESCENARIO, ataque: __ENV.ATAQUE || '', destino: __ENV.DESTINO,
      nivel: Number(__ENV.NIVEL), inicio: __ENV.INICIO, etiqueta: __ENV.ETIQUETA || '' },
  }));
  return out;
}
