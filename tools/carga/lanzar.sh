#!/usr/bin/env bash
# Lanza un escenario de k6 en el Mac por escalones y, mientras, toma muestras
# de CPU y RAM de la landing y de Traefik en el host. tools/carga/README.md.
#
#   lanzar.sh <escenario> <destino> <nivel>... [-a ataque] [-d duracion] [-e etiqueta]
#
#   escenario  navegacion | formularios | saturacion | abuso
#   destino    real    la landing de verdad, directo al CT (solo lecturas)
#              copia   la copia de pruebas, directo al CT (escribe)
#              traefik la landing de verdad por el Traefik interno (solo lecturas)
#   nivel      usuarios a la vez (navegacion, formularios) o peticiones por
#              segundo (saturacion, abuso)
#
# Configuracion (fuera del repo): ~/.config/carga.env, ver README.md.
set -euo pipefail
cd "$(dirname "$0")"
# shellcheck disable=SC1090
source "${CARGA_ENV:-$HOME/.config/carga.env}"

[ $# -ge 3 ] || { sed -n 2,17p "$0"; exit 2; }
ESCENARIO=$1; DESTINO=$2; shift 2
ATAQUE=""; DURACION=60s; ETIQUETA=""; NIVELES=()
while [ $# -gt 0 ]; do
  case $1 in
    -a) ATAQUE=$2; shift 2;;
    -d) DURACION=$2; shift 2;;
    -e) ETIQUETA=$2; shift 2;;
    *) NIVELES+=("$1"); shift;;
  esac
done

case $DESTINO in
  real)    BASE=$DIRECTO_REAL; ESCRIBE=0; IPS=1; HOST_IP="";;
  copia)   BASE=$DIRECTO_COPIA; ESCRIBE=1; IPS=1; HOST_IP="";;
  traefik) BASE=$TRAEFIK_URL; ESCRIBE=0; IPS=0; HOST_IP=$TRAEFIK_IP;;
  *) echo "destino desconocido: $DESTINO" >&2; exit 2;;
esac
if [ "$DESTINO" != copia ] && { [ "$ESCENARIO" = formularios ] || [ "$ESCENARIO" = abuso ]; }; then
  echo "$ESCENARIO escribe en la base: solo contra la copia de pruebas" >&2; exit 2
fi

SERIE="$ESCENARIO${ATAQUE:+-$ATAQUE}-$DESTINO"
DIR="${CARGA_RESULTADOS:-$HOME/carga-resultados}/$(date +%Y%m%d)"
mkdir -p "$DIR"
ssh -o BatchMode=yes "$MAC" "rm -rf k6-pruebas/escenarios && mkdir -p k6-pruebas/escenarios"
scp -q -o BatchMode=yes escenarios/*.js "$MAC:k6-pruebas/escenarios/"

muestras() {  # ts,ct|router,cpu_%,mem_MB  cada ~2 s hasta que lo maten
  # shellcheck disable=SC2029
  ssh -o BatchMode=yes "$PVE" "while :; do for ct in $CT_LANDING $CT_TRAEFIK; do
      pvesh get /nodes/\$(hostname)/lxc/\$ct/status/current --output-format json 2>/dev/null |
      python3 -c 'import json,sys,time; d=json.load(sys.stdin); print(\"%d,%s,%.1f,%.0f\" % (time.time(), sys.argv[1], 100*d[\"cpu\"]*d[\"cpus\"], d[\"mem\"]/2**20))' \$ct
    done
    # El router: con la VPN, todo el trafico de k6 pasa por su WireGuard.
    python3 /usr/local/lib/carga-router.py $ROUTER_IP $ROUTER_HUELLA 2>/dev/null
    sleep 1; done" 2>/dev/null
}

scp -q -o BatchMode=yes muestra_router.py "$PVE:/usr/local/lib/carga-router.py"

for NIVEL in "${NIVELES[@]}"; do
  NOMBRE="$SERIE-$NIVEL"
  if [ "$DESTINO" = copia ]; then
    # Cada escalon empieza con la base de pruebas vacia (los limites de los
    # formularios cuentan lo de la ultima hora).
    # shellcheck disable=SC2029
    ssh -o BatchMode=yes "$LANDING_SSH" "runuser -u postgres -- psql -qd $COPIA_DB -c 'TRUNCATE contact_messages, flag_solves, visit_steps'" 2>/dev/null
  fi
  INICIO=$(date +%s)
  echo "== $NOMBRE ($(date +%H:%M:%S))  en vivo: http://localhost:${PANEL_PUERTO:-5665} en el portatil"
  muestras > "$DIR/$NOMBRE.metricas.csv" &
  PM=$!
  # shellcheck disable=SC2029
  ssh -o BatchMode=yes "$MAC" "cd ~/k6-pruebas && ulimit -n 20000 2>/dev/null || ulimit -n 10240; mkdir -p resultados &&
    K6_WEB_DASHBOARD=true K6_WEB_DASHBOARD_PORT=${PANEL_PUERTO:-5665} K6_WEB_DASHBOARD_PERIOD=2s K6_WEB_DASHBOARD_EXPORT=resultados/$NOMBRE.html \
    K6_NO_USAGE_REPORT=true \
    BASE='$BASE' HOST_IP='$HOST_IP' ESCRIBE=$ESCRIBE IPS=$IPS NIVEL=$NIVEL DURACION=$DURACION \
    ESCENARIO=$ESCENARIO ATAQUE='$ATAQUE' DESTINO=$DESTINO INICIO=$INICIO ETIQUETA='$ETIQUETA' \
    SALIDA=resultados/$NOMBRE.json \
    bin/k6 run --quiet --no-color escenarios/$ESCENARIO.js 2>&1 | grep -vE '^\s*$|level=warning.*thresholds'" || true
  kill $PM 2>/dev/null; wait $PM 2>/dev/null || true
  scp -q -o BatchMode=yes "$MAC:k6-pruebas/resultados/$NOMBRE.json" "$MAC:k6-pruebas/resultados/$NOMBRE.html" "$DIR/" 2>/dev/null || true
  # Si ya falla mas de la mitad, subir mas no ensena nada nuevo.
  FALLOS=$(python3 -c "import json,sys; d=json.load(open(sys.argv[1])); print(round(100*d['metrics']['http_req_failed']['values']['rate']))" "$DIR/$NOMBRE.json" 2>/dev/null || echo 100)
  if [ "$FALLOS" -gt 50 ]; then echo "   $FALLOS % de fallos: paro aqui"; break; fi
  sleep "${PAUSA:-20}"
done
echo "Resultados en $DIR (informe: python3 tools/carga/informe.py $DIR)"
