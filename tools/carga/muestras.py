#!/usr/bin/env python3
"""Muestras de CPU y RAM para lanzar.sh, en el host Proxmox, hasta que lo
maten. Una linea por muestra: «ts,ct|router,cpu_%,mem_MB».

    carga-muestras.py <ip router> <huella sha256> <ct>...

CPU de cada CT = lo que ha gastado su cgroup (usage_usec) entre muestras, en
% de un nucleo; RAM = memoria anonima del cgroup (sin la cache de disco). El router, por su API REST con el
usuario de solo lectura de Zabbix (casa_router.py en infra-tf), cada 2 s.
"""
import base64
import hashlib
import http.client
import json
import ssl
import sys
import time

ROUTER, HUELLA, CTS = sys.argv[1], sys.argv[2].replace(":", "").upper(), sys.argv[3:]


def cg(ct, f):
    return open(f"/sys/fs/cgroup/lxc/{ct}/{f}").read()


def anon_mb(ct):
    for linea in cg(ct, "memory.stat").splitlines():
        if linea.startswith("anon "):
            return int(linea.split()[1]) / 2**20
    return 0


def usado(ct):
    return int(cg(ct, "cpu.stat").split()[1])


def router_cpu(pw):
    ctx = ssl.create_default_context()
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE
    c = http.client.HTTPSConnection(ROUTER, 443, timeout=2, context=ctx)
    c.connect()
    if hashlib.sha256(c.sock.getpeercert(binary_form=True)).hexdigest().upper() != HUELLA:
        raise RuntimeError("huella del router distinta")
    c.request("GET", "/rest/system/resource", headers={
        "Authorization": "Basic " + base64.b64encode(f"zabbix:{pw}".encode()).decode()})
    return int(json.loads(c.getresponse().read())["cpu-load"])


pw = open("/etc/zabbix/casa-router.pw").read().strip()
antes = {ct: usado(ct) for ct in CTS}
t0, n = time.monotonic(), 0
while True:
    time.sleep(1)
    t1 = time.monotonic()
    ts = int(time.time())
    for ct in CTS:
        u = usado(ct)
        cpu = (u - antes[ct]) / 1e6 / (t1 - t0) * 100
        antes[ct] = u
        print(f"{ts},{ct},{cpu:.1f},{anon_mb(ct):.0f}", flush=True)
    t0 = t1
    n += 1
    if n % 2 == 0:
        try:
            print(f"{ts},router,{router_cpu(pw)},0", flush=True)
        except (OSError, RuntimeError, ValueError, KeyError):
            pass
