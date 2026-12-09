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
GEN=${GEN:-$MAC}
if [ "${GEN_SO:-mac}" = windows ]; then
  ssh -o BatchMode=yes "$GEN" "if exist k6-pruebas\\escenarios rmdir /s /q k6-pruebas\\escenarios & mkdir k6-pruebas\\escenarios & mkdir k6-pruebas\\resultados" >/dev/null 2>&1 || true
else
  ssh -o BatchMode=yes "$GEN" "rm -rf k6-pruebas/escenarios && mkdir -p k6-pruebas/escenarios"
fi
scp -q -o BatchMode=yes escenarios/*.js "$GEN:k6-pruebas/escenarios/"

muestras() {  # ts,ct|router,cpu_%,mem_MB  cada segundo hasta que lo maten (muestras.py)
  # shellcheck disable=SC2029
  ssh -o BatchMode=yes "$PVE" "exec python3 -u /usr/local/lib/carga-muestras.py $ROUTER_IP $ROUTER_HUELLA $CT_LANDING $CT_TRAEFIK" 2>/dev/null
}

scp -q -o BatchMode=yes muestras.py "$PVE:/usr/local/lib/carga-muestras.py"

for NIVEL in "${NIVELES[@]}"; do
  NOMBRE="$SERIE${ETIQUETA:+-$ETIQUETA}-$NIVEL"
  if [ "$DESTINO" = copia ]; then
    # Cada escalon empieza con la base de pruebas vacia (los limites de los
    # formularios cuentan lo de la ultima hora).
    # shellcheck disable=SC2029
    ssh -o BatchMode=yes "$LANDING_SSH" "runuser -u postgres -- psql -qd $COPIA_DB -c 'TRUNCATE contact_messages, flag_solves, visit_steps'" 2>/dev/null
  fi
  INICIO=$(date +%s)
  echo "== $NOMBRE ($(date +%H:%M:%S))  en vivo: http://localhost:${PANEL_PUERTO:-5665} en el generador"
  muestras > "$DIR/$NOMBRE.metricas.csv" &
  PM=$!
  # Variables del escenario con -e y el panel como salida: igual en macOS y
  # en Windows y Linux (el propio host, sin cable de por medio). Sin comillas simples (cmd.exe no las entiende).
  K6ARGS="run --quiet --no-color \
    -e BASE=$BASE -e HOST_IP=$HOST_IP -e ESCRIBE=$ESCRIBE -e IPS=$IPS -e NIVEL=$NIVEL \
    -e DURACION=$DURACION -e ESCENARIO=$ESCENARIO -e ATAQUE=$ATAQUE -e DESTINO=$DESTINO \
    -e INICIO=$INICIO -e ETIQUETA=$ETIQUETA -e MAXVUS=${MAXVUS:-4000} \
    -e SALIDA=resultados/$NOMBRE.json"
  PANEL="web-dashboard=port=${PANEL_PUERTO:-5665}&period=2s&export=resultados/$NOMBRE.html"
  if [ "${GEN_SO:-mac}" = windows ]; then
    # cmd.exe: comillas dobles para el panel (lleva &).
    # shellcheck disable=SC2029
    ssh -o BatchMode=yes "$GEN" "cd k6-pruebas && set K6_NO_USAGE_REPORT=true&& bin\\k6.exe $K6ARGS --out \"$PANEL\" escenarios/$ESCENARIO.js" 2>&1 |
      tr -d '\r' | grep -vE '^\s*$|level=warning.*thresholds' || true
  else
    # shellcheck disable=SC2029
    ssh -o BatchMode=yes "$GEN" "cd ~/k6-pruebas && { ulimit -n 65536 2>/dev/null || ulimit -n 20000 2>/dev/null || ulimit -n 10240; } && mkdir -p resultados &&
      K6_NO_USAGE_REPORT=true bin/k6 $K6ARGS --out '$PANEL' escenarios/$ESCENARIO.js" 2>&1 | grep -vE '^\s*$|level=warning.*thresholds' || true
  fi
  kill $PM 2>/dev/null; wait $PM 2>/dev/null || true
  # shellcheck disable=SC2029
  ssh -o BatchMode=yes "$PVE" "pkill -f '[c]arga-muestras.py'" 2>/dev/null || true
  scp -q -o BatchMode=yes "$GEN:k6-pruebas/resultados/$NOMBRE.json" "$GEN:k6-pruebas/resultados/$NOMBRE.html" "$DIR/" 2>/dev/null || true
  # Si ya falla mas de la mitad, subir mas no ensena nada nuevo.
  FALLOS=$(python3 -c "import json,sys; d=json.load(open(sys.argv[1])); print(round(100*d['metrics']['http_req_failed']['values']['rate']))" "$DIR/$NOMBRE.json" 2>/dev/null || echo 100)
  if [ "$FALLOS" -gt 50 ]; then echo "   $FALLOS % de fallos: paro aqui"; break; fi
  sleep "${PAUSA:-20}"
done
echo "Resultados en $DIR (informe: python3 tools/carga/informe.py $DIR)"
