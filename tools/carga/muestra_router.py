#!/usr/bin/env python3
"""Una muestra de CPU del router para lanzar.sh: «ts,router,cpu,0». Se copia al
host Proxmox (/usr/local/lib/carga-router.py) y usa el usuario de solo lectura
de Zabbix (casa_router.py en infra-tf, misma contraseña y huella).

    carga-router.py <ip del router> <huella SHA-256 del certificado, sin :>"""
import base64
import hashlib
import http.client
import json
import ssl
import sys
import time

ROUTER, HUELLA = sys.argv[1], sys.argv[2].replace(":", "").upper()
pw = open("/etc/zabbix/casa-router.pw").read().strip()
ctx = ssl.create_default_context()
ctx.check_hostname = False
ctx.verify_mode = ssl.CERT_NONE
c = http.client.HTTPSConnection(ROUTER, 443, timeout=3, context=ctx)
c.connect()
if hashlib.sha256(c.sock.getpeercert(binary_form=True)).hexdigest().upper() != HUELLA:
    raise SystemExit("huella del router distinta")
c.request("GET", "/rest/system/resource", headers={
    "Authorization": "Basic " + base64.b64encode(f"zabbix:{pw}".encode()).decode()})
d = json.loads(c.getresponse().read())
print(f"{int(time.time())},router,{int(d['cpu-load'])},0")
