#!/usr/bin/env bash
# Auditoría activa de la web: fuerza bruta, inyecciones, XSS, rutas y
# escáneres, contra una instancia de PRUEBAS (nunca producción: manda
# formularios de verdad). Se ejecuta EN el CT 138 «carga» (herramientas y
# listas por infra-tf, rol `carga`).
#
#   ./auditoria.sh http://127.0.0.1:18080 [dir-resultados]
#
# Para probar una instancia local del CT 123 desde aquí: en el CT 123,
#   ssh -N -R 127.0.0.1:18080:127.0.0.1:18080 root@<CT 138>
set -euo pipefail
AQUI="$(cd "$(dirname "$0")" && pwd)"
U="${1:?URL de la instancia de pruebas}"
R="${2:-/root/auditoria/$(date +%Y%m%d-%H%M)}"
L=/usr/share/seclists
mkdir -p "$R"
cd "$R"
paso() { printf '\n== %s\n' "$*"; }

paso "Fuerza bruta de la llave de /api/visitas (esperado: 0 aciertos)"
cat "$L/Passwords/Common-Credentials/10k-most-common.txt" "$L/Discovery/Web-Content/common.txt" > llaves.txt
ffuf -s -u "$U/api/visitas" -H "Authorization: Bearer FUZZ" -w llaves.txt -mc all -fc 401 -t 50 -o llave.json -of json >/dev/null || true
python3 -c 'import json,sys;print("aciertos:",len(json.load(open("llave.json"))["results"]))'

paso "Fuerza bruta de las banderas (400 = JSON roto por la palabra, no acierto)"
ffuf -s -u "$U/api/flags" -X POST -H "Content-Type: application/json" -d '{"flag":"FUZZ"}' -w llaves.txt -mc all -fc 422,400 -t 50 -o flags.json -of json >/dev/null || true
python3 -c 'import json;print("aciertos:",len(json.load(open("flags.json"))["results"]))'

paso "Ráfaga al formulario con k6 (esperado: como mucho 3 aceptados -0 si la IP ya gastó su tope esta hora-, resto 429, 0 fugas)"
URL="$U" k6 run -q --no-color "$AQUI/escenarios/rafaga.js" 2>&1 | grep -E "c200\.|c429\.|cotro\.|fugas\." || true

paso "Inyección SQL (sqlmap en cada entrada)"
o=(--batch --level 3 --risk 2 --time-sec 2 --threads 4 --output-dir="$R/sqlmap" --disable-coloring -v 0)
s() { local n=$1; shift; sqlmap "${o[@]}" "$@" > "sqlmap-$n.log" 2>&1 || true
      printf '%-9s %s\n' "$n" "$(grep -hoE 'is vulnerable|appears to be injectable|do not appear to be injectable' "sqlmap-$n.log" | sort -u | tr '\n' ' ')"; }
s contacto -u "$U/api/contact?lang=es*" -H "Content-Type: application/json" \
  --data '{"name":"Ana*","email":"ana@example.com*","company":"x*","message":"Mensaje de prueba largo*","topic":"job*"}'
s form -u "$U/es/contact" --data "name=Ana&email=ana%40example.com&company=x&message=Mensaje+de+prueba+largo&topic=job&website="
s flags -u "$U/api/flags" -H "Content-Type: application/json" --data '{"flag":"abc*"}'
s visita -u "$U/api/visita" -H "Content-Type: application/json" --data '{"step":"llega*","mode":"3d*"}' --ignore-code=204,422 --code=204
s visitas -u "$U/api/visitas?dias=7*" -H "Authorization: Bearer abc" --ignore-code=401
s rutas -u "$U/es/blog/a*/" --ignore-code=404
s og -u "$U/og/es/unit/amp*.png"

paso "Recorrido de rutas (LFI) y rutas escondidas"
for p in "static/FUZZ" "og/es/unit/FUZZ" "es/blog/FUZZ/"; do
  ffuf -s -u "$U/$p" -w "$L/Fuzzing/LFI/LFI-Jhaddix.txt" -mc all -fc 404,400 -t 20 -o lfi.json -of json >/dev/null || true
  echo "LFI $p: $(python3 -c 'import json;print(len(json.load(open("lfi.json"))["results"]))')"
done
ffuf -s -u "$U/FUZZ" -w "$L/Discovery/Web-Content/raft-medium-directories.txt" -mc all -fc 404 -t 20 -o rutas.json -of json >/dev/null || true
python3 -c 'import json;print("rutas:",sorted({(r["status"],r["input"]["FUZZ"]) for r in json.load(open("rutas.json"))["results"]}))'

paso "nuclei (baja o más)"
nuclei -u "$U" -severity low,medium,high,critical -silent -nc -rl 100 -o nuclei.txt >/dev/null 2>&1 || true
echo "hallazgos: $(wc -l < nuclei.txt)"; cat nuclei.txt

paso "OWASP ZAP: araña + escaneo activo (unos 15 min)"
zap -cmd -port 8099 -quickurl "$U/es/" -quickout "$R/zap.xml" > zap.log 2>&1 || true
python3 - "$R/zap.xml" <<'PY'
import sys, xml.etree.ElementTree as ET
r = {"0": "Info", "1": "Baja", "2": "Media", "3": "Alta"}
for a in ET.parse(sys.argv[1]).iter("alertitem"):
    print(r.get(a.findtext("riskcode")), "|", a.findtext("alert"), "| x", a.findtext("count"))
PY

echo; echo "Resultados en $R"
