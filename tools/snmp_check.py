#!/usr/bin/env python3
"""SNMPv1 GET без зависимостей: проверка ИБП Delta через карту InsightPower.

OID — из UPS-MIB (RFC 1628), те же, что использует аддон ha-deltaups:
табличные ветки `33.1.3.3.1.*` (вход) и `33.1.4.4.1.*` (выход) с индексом 1.

Использование:
    python3 snmp_check.py 192.168.1.137            # таблица параметров
    python3 snmp_check.py 192.168.1.137 --json     # тот же набор в JSON
"""
import json
import socket
import sys

UPS = "1.3.6.1.2.1.33.1."

# OID -> (ключ, подпись, множитель)
OIDS = [
    ("1.3.6.1.2.1.1.1.0", "sysdescr", "sysDescr", 1),
    (UPS + "1.1.0", "mfr", "upsIdentManufacturer", 1),
    (UPS + "1.2.0", "model", "upsIdentModel", 1),
    (UPS + "1.3.0", "fw", "upsIdentUPSSoftwareVersion", 1),
    (UPS + "1.5.0", "name", "upsIdentName", 1),
    (UPS + "2.1.0", "batt_status", "upsBatteryStatus", 1),
    (UPS + "2.2.0", "on_batt_sec", "upsSecondsOnBattery", 1),
    (UPS + "2.3.0", "mins_left", "upsEstimatedMinutesRemaining", 1),
    (UPS + "2.4.0", "charge", "upsBatteryChargeRemaining %", 1),
    (UPS + "2.5.0", "batt_v", "upsBatteryVoltage (0.1 В)", 0.1),
    (UPS + "2.7.0", "temp", "upsBatteryTemperature °C", 1),
    (UPS + "3.3.1.3.1", "in_v", "upsInputVoltage В", 1),
    (UPS + "3.3.1.4.1", "in_f", "upsInputFrequency (0.1 Гц)", 0.1),
    (UPS + "4.1.0", "src", "upsOutputSource", 1),
    (UPS + "4.2.0", "out_f", "upsOutputFrequency (0.1 Гц)", 0.1),
    (UPS + "4.4.1.2.1", "out_v", "upsOutputVoltage В", 1),
    (UPS + "4.4.1.4.1", "out_w", "upsOutputPower Вт", 1),
    (UPS + "4.4.1.5.1", "load_pct", "upsOutputPercentLoad %", 1),
]

SRC_TEXT = {1: "другое", 2: "нет выхода", 3: "сеть", 4: "байпас", 5: "батарея", 6: "повышение", 7: "понижение"}
BATT_TEXT = {1: "неизвестно", 2: "норма", 3: "низкий заряд", 4: "разряжена"}


USAGE = """ИБП Delta через SNMPv1 (UPS-MIB, карта InsightPower)

  python3 tools/snmp_check.py <ip>          прочитать ИБП и напечатать отчёт
  python3 tools/snmp_check.py <ip> --json   то же в JSON (для скриптов и HA-шаблонов)
  python3 tools/snmp_check.py --help        эта справка

По умолчанию опрашивается 192.168.1.137. Карта понимает только SNMPv1 (community public, read-only),
таймаут — 2 с на попытку. Коды выхода: 0 — данные получены, 1 — ошибка/таймаут, 2 — неверные аргументы.
"""

def _len(n: int) -> bytes:
    if n < 0x80:
        return bytes([n])
    body = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(body)]) + body


def tlv(tag: int, val: bytes) -> bytes:
    return bytes([tag]) + _len(len(val)) + val


def enc_int(v: int) -> bytes:
    if v == 0:
        return tlv(0x02, b"\x00")
    return tlv(0x02, v.to_bytes((v.bit_length() + 8) // 8, "big", signed=True))


def enc_oid(oid: str) -> bytes:
    parts = [int(x) for x in oid.strip(".").split(".")]
    body = bytes([parts[0] * 40 + parts[1]])
    for p in parts[2:]:
        if p < 0x80:
            body += bytes([p])
        else:
            chunks = []
            while p:
                chunks.insert(0, p & 0x7F)
                p >>= 7
            body += bytes([c | 0x80 for c in chunks[:-1]] + [chunks[-1]])
    return tlv(0x06, body)


def dec_oid(raw: bytes) -> str:
    first = raw[0]
    parts = [first // 40, first % 40]
    val = 0
    for b in raw[1:]:
        val = (val << 7) | (b & 0x7F)
        if not b & 0x80:
            parts.append(val)
            val = 0
    return ".".join(str(p) for p in parts)


def read_tlv(data: bytes, pos: int):
    tag = data[pos]
    ln = data[pos + 1]
    pos += 2
    if ln & 0x80:
        n = ln & 0x7F
        ln = int.from_bytes(data[pos:pos + n], "big")
        pos += n
    return tag, data[pos:pos + ln], pos + ln


def decode(tag: int, raw: bytes):
    if tag == 0x02:
        return int.from_bytes(raw, "big", signed=True)
    if tag == 0x04:
        text = raw.decode("latin-1", "replace").strip()
        return text or None
    if tag == 0x43:
        return int.from_bytes(raw, "big", signed=False)
    if tag in (0x80, 0x81, 0x82):
        return None
    return raw


def get_many(host, oids, community="public", timeout=3.0, retries=2):
    """Один GET с несколькими OID; возвращает {oid: значение}."""
    varbinds = b"".join(tlv(0x30, enc_oid(o) + tlv(0x05, b"")) for o in oids)
    msg = tlv(0x30, enc_int(0) + tlv(0x04, community.encode())
              + tlv(0xA0, enc_int(1) + enc_int(0) + enc_int(0) + tlv(0x30, varbinds)))
    last = None
    for _ in range(retries + 1):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(timeout)
        try:
            s.sendto(msg, (host, 161))
            data, _ = s.recvfrom(8192)
        except OSError as exc:
            last = exc
            continue
        finally:
            s.close()
        out = {}
        _, body, _ = read_tlv(data, 0)
        pos = 0
        for _ in range(2):                      # version, community
            _, _, pos = read_tlv(body, pos)
        _, pdu, pos = read_tlv(body, pos)       # GetResponse
        p = 0
        for _ in range(3):                      # reqid, errstat, erridx
            _, _, p = read_tlv(pdu, p)
        _, vbl, p = read_tlv(pdu, p)
        q = 0
        while q < len(vbl):
            _, vb, q = read_tlv(vbl, q)
            tag, oid_raw, r = read_tlv(vb, 0)
            vtag, val_raw, _ = read_tlv(vb, r)
            out[dec_oid(oid_raw)] = decode(vtag, val_raw)
        return out
    raise last


def check(host, as_json=False):
    raw = get_many(host, [oid for oid, _, _, _ in OIDS])
    data = {}
    for oid, key, _label, mult in OIDS:
        v = raw.get(oid)
        if isinstance(v, bytes):
            v = v.decode("latin-1", "replace").strip() or None
        if v is None or v == "":
            v = None
        data[key] = round(v * mult, 2) if isinstance(v, int) and mult != 1 else v
    data["status"] = SRC_TEXT.get(raw.get(UPS + "4.1.0"), "неизвестно")
    data["battery"] = BATT_TEXT.get(raw.get(UPS + "2.1.0"), "неизвестно")
    data["on_battery"] = raw.get(UPS + "4.1.0") == 5
    if as_json:
        print(json.dumps({"host": host, **data}, ensure_ascii=False, indent=2))
        return 0
    print(f"=== ИБП через карту {host} (SNMPv1, community public) ===")
    print(f"  модель              {data['model']}   прошивка {data['fw']}   mfr: {data['mfr']}")
    print(f"  состояние           {data['status']}" + ("  (РАБОТА ОТ БАТАРЕИ)" if data["on_battery"] else ""))
    temp = data['temp'] if data['temp'] is not None else "—"
    print(f"  батарея             {data['battery']}, заряд {data['charge']} %, {data['batt_v']} В, {temp} °C")
    mins = data['mins_left'] if data['mins_left'] is not None else "—"
    print(f"  осталось            {mins} мин   на батарее: {data['on_batt_sec'] or 0} с")
    in_f = data['in_f'] if data['in_f'] is not None else "—"
    print(f"  вход                {data['in_v']} В, {in_f} Гц")
    out_f = data['out_f'] if data['out_f'] is not None else "—"
    print(f"  выход               {data['out_v']} В, {out_f} Гц")
    print(f"  нагрузка            {data['out_w']} Вт, {data['load_pct']} %")
    return 0


if __name__ == "__main__":
    if any(a in ("-h", "--help") for a in sys.argv[1:]):
        print(USAGE)
        sys.exit(0)
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    unknown = [a for a in sys.argv[1:] if a.startswith("--") and a != "--json"]
    if unknown:
        print(f"неизвестный флаг: {unknown[0]}\n", file=sys.stderr)
        print(USAGE, file=sys.stderr)
        sys.exit(2)
    host = args[0] if args else "192.168.1.137"
    sys.exit(check(host, as_json="--json" in sys.argv))
