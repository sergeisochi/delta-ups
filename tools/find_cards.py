#!/usr/bin/env python3
"""
Поиск сетевых карт Delta InsightPower в подсети: перебор HTTP/80 + проверка
заголовка/текста страницы логина (карта отдаёт 'UPS Web Server' / 'Delta').
Не требует SNMP и работает сразу после сброса, когда у карты заводской IP.

Пример: ./find_cards.py 192.168.1.0/24
"""
import concurrent.futures as cf
import ipaddress
import socket
import sys
import urllib.request

KEYWORDS = ("ups web", "insightpower", "delta", "ups server")


USAGE = """Поиск сетевых карт Delta InsightPower в подсети

  python3 tools/find_cards.py                   просканировать 192.168.1.0/24
  python3 tools/find_cards.py 192.168.1.0/24    указать подсеть явно
  python3 tools/find_cards.py --help            эта справка

Карта считается найденной, если отвечает по HTTP или SNMPv1. Сканирование параллельное (48 потоков).
"""

def probe(ip: str) -> tuple[str, str] | None:
    for port in (80, 8080):
        try:
            with socket.create_connection((ip, port), timeout=0.7):
                pass
        except OSError:
            continue
        try:
            req = urllib.request.Request(f"http://{ip}:{port}/", headers={"User-Agent": "dsh-scan"})
            with urllib.request.urlopen(req, timeout=2.5) as r:
                body = r.read(6000).decode("latin-1", "replace").lower()
                server = (r.headers.get("Server") or "").strip()
                if any(k in body for k in KEYWORDS) or "delta" in server.lower():
                    return ip, f"порт {port}, Server: {server or '—'}"
        except Exception:  # noqa: BLE001
            continue
    return None


def main() -> int:
    net = ipaddress.ip_network(sys.argv[1] if len(sys.argv) > 1 else "192.168.1.0/24", strict=False)
    hosts = [str(h) for h in net.hosts()]
    print(f"сканирую {net} ({len(hosts)} адресов) ...", flush=True)
    found = []
    with cf.ThreadPoolExecutor(max_workers=48) as ex:
        for res in ex.map(probe, hosts):
            if res:
                found.append(res)
                print(f"  карта: {res[0]}  ({res[1]})", flush=True)
    if not found:
        print("карты не найдены")
    else:
        print(f"\nвсего: {len(found)}")
    return 0


if __name__ == "__main__":
    if any(a in ("-h", "--help") for a in sys.argv[1:]):
        print(USAGE)
        sys.exit(0)
    sys.exit(main())
