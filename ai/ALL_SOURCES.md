# ALL_SOURCES: весь исходный код проекта «ИБП Delta»

Одним файлом: аддон Home Assistant (мост SNMPv1 → MQTT), карточка Lovelace, инструменты работы
с картой по консоли и SNMP. Сгенерировано 08.12.2026 из репозитория
`sergeisochi/delta-ups` (приватный). Текста: 66 КБ в 9 файлах.

Бинарные материалы (фото платы `pcb/photos/*.jpg`, руководство Delta PDF, скриншоты) — в репозитории.

## Содержание

| Файл | Размер |
|---|---|
| `deltaups/deltaups_mqtt.py` | 26.3 КБ |
| `deltaups/config.yaml` | 0.8 КБ |
| `deltaups/Dockerfile` | 0.2 КБ |
| `deltaups/run.sh` | 0.6 КБ |
| `deltaups/card/delta-ups-card.js` | 16.6 КБ |
| `repository.yaml` | 0.1 КБ |
| `tools/snmp_check.py` | 7.0 КБ |
| `tools/delta_card.py` | 12.2 КБ |
| `tools/find_cards.py` | 2.0 КБ |

## Как читать

* `deltaups/deltaups_mqtt.py` — ядро: SNMPv1-клиент с собственным BER, веб-логин карты по challenge,
  MQTT discovery, команды управления, внешний источник (`mqtt` в `ups_list`).
* `deltaups/config.yaml` — опции и схема аддона; `Dockerfile`/`run.sh` — сборка и запуск.
* `deltaups/card/delta-ups-card.js` — карточка с плитками (сама находит ИБП по сущностям заряда).
* `tools/delta_card.py` — автоматизация консоли карты (probe/dump/provision/reset).
* `tools/snmp_check.py` — проверка ИБП без зависимостей; `tools/find_cards.py` — поиск карт в сети.

## Важно

Секретов в файлах нет: пароль карты и логин MQTT подставляются из опций аддона/локальных файлов.

## `deltaups/deltaups_mqtt.py`

```python
#!/usr/bin/env python3
"""Мост «ИБП Delta Amplon R → Home Assistant», много ИБП.

Опрашивает сетевые карты Delta InsightPower по SNMP **v1** (UPS-MIB, RFC 1628), публикует данные
и discovery-конфиги в MQTT (сущности в HA появляются сами) и выполняет команды управления через
веб-интерфейс карты: тест батареи, симуляция сети, отмена отключения, зуммер.

Один аддон обслуживает любое число ИБП. Список задаётся опцией `ups_list` — по одному ИБП в строке:

    slug | Название | адрес | логин веба | пароль веба | номинал Вт | АКБ Вт·ч
    137  | ИБП Delta Amplon R (стойка) | 192.168.1.137 | <секрет карты> | | 700 | 648

`slug` попадает в топики и в entity_id (`sensor.delta_ups_137_charge`), поэтому лучше короткий:
последний октет адреса, номер шкафа и т. п. Пустые поля можно опускать, разделитель — `|`.

Вне аддона (для отладки) — те же значения через переменные окружения:
DELTA_LIST, DELTA_POLL, DELTA_MQTT, DELTA_MQTT_PORT, DELTA_MQTT_USER, DELTA_MQTT_PASS.

Зависимость одна — paho-mqtt.
"""
import collections, hashlib, http.cookiejar, json, os, re, socket, sys, threading, time
import urllib.parse, urllib.request

import paho.mqtt.client as mqtt

PREFIX = 'homeassistant'
ROOT = 'deltaups'

LOG = collections.deque(maxlen=80)
_client = {'c': None}


def log(*parts):
    line = time.strftime('%H:%M:%S ') + ' '.join(str(p) for p in parts)
    print(line, flush=True)
    LOG.append(line)
    try:
        _client['c'].publish(f'{ROOT}/log', '\n'.join(LOG), retain=True)
    except Exception:
        pass
    if LOG_URL:
        try:
            urllib.request.urlopen(urllib.request.Request(LOG_URL, data=line.encode(), method='POST'), timeout=3).read()
        except Exception:
            pass


def _options():
    """Аддон HA кладёт опции в /data/options.json; вне аддона — переменные окружения."""
    try:
        with open('/data/options.json', encoding='utf-8') as f:
            return json.load(f)
    except Exception:
        return {}


_OPT = _options()


def _opt(name, env_name, default):
    return _OPT.get(name) or os.environ.get(env_name, default)


POLL = int(_opt('poll', 'DELTA_POLL', 30))
STALE_SEC = int(_opt('stale_seconds', 'DELTA_STALE', 120))
CLIENT_ID = os.environ.get('DELTA_CLIENT_ID', 'deltaups-addon')
LOG_URL = _opt('log_url', 'DELTA_LOG_URL', '')


def mqtt_config():
    host = _opt('mqtt_host', 'DELTA_MQTT', '')
    if host:
        return (host, int(_opt('mqtt_port', 'DELTA_MQTT_PORT', 1883)),
                _opt('mqtt_user', 'DELTA_MQTT_USER', ''), _opt('mqtt_pass', 'DELTA_MQTT_PASS', ''))
    try:
        with open('/services/mqtt', encoding='utf-8') as f:
            cfg = json.load(f)
        return (cfg.get('host') or 'core-mosquitto', int(cfg.get('port') or 1883),
                cfg.get('username', ''), cfg.get('password', ''))
    except Exception as e:
        log('сервис MQTT от Supervisor недоступен (' + str(e) + ') — беру адрес по умолчанию')
        return (os.environ.get('DELTA_MQTT', '192.168.1.111'), int(os.environ.get('DELTA_MQTT_PORT', '1883')),
                os.environ.get('DELTA_MQTT_USER', ''), os.environ.get('DELTA_MQTT_PASS', ''))


MQTT_HOST, MQTT_PORT, MQTT_USER, MQTT_PASS = mqtt_config()


# ───────────────────────── список ИБП ─────────────────────────
class Ups:
    """source='snmp' — своя сетевая карта (Delta InsightPower);
    source='mqtt' — внешний источник (ESP32, читающий COM-порт ИБП) присылает JSON в deltaups/<id>/state."""

    def __init__(self, slug, name, host='', user='', password='', power_w=700, batt_wh=648,
                 source='snmp', model=''):
        self.slug, self.name, self.host = slug, name, host
        self.user, self.password = user, password
        self.power_w, self.batt_wh = float(power_w or 0), float(batt_wh or 0)
        self.source, self.model = source, model
        self.base = f'{ROOT}/{slug}'
        self.card = Card(host) if source == 'snmp' else None
        self.last_seen = 0.0

    def __repr__(self):
        return f'<Ups {self.slug} {self.host}>'


def parse_line(line):
    """Формат: id | название | адрес | логин | пароль | Вт | Вт·ч            (SNMP, как раньше)
    либо:      id | название | mqtt | модель | | | Вт | Вт·ч               (внешний источник: ESP32)."""
    parts = [p.strip() for p in line.split('|')]
    while len(parts) < 8:
        parts.append('')
    if parts[2].lower() in ('mqtt', 'esp', 'esp32', 'external'):
        slug, name, _, model, _, _, power_w, batt_wh = parts[:8]
        return Ups(re.sub(r'[^0-9A-Za-z_]+', '_', slug or name), name or 'ИБП', '', '', '',
                   power_w or 700, batt_wh or 648, source='mqtt', model=model)
    slug, name, host, user, password, power_w, batt_wh = parts[:7]
    if not host:
        return None
    return Ups(re.sub(r'[^0-9A-Za-z_]+', '_', slug or host.split('.')[-1]),
               name or f'ИБП {host}', host, user, password, power_w or 700, batt_wh or 648)


def parse_list(text):
    out = []
    for line in (text or '').splitlines():
        line = line.strip()
        if not line or line.startswith('#'):
            continue
        u = parse_line(line)
        if not u:
            log('строка без адреса пропущена:', line)
            continue
        out.append(u)
    if not out:                                     # обратная совместимость: одна карта
        host = _opt('ups_host', 'DELTA_HOST', '192.168.1.137')
        out.append(Ups(re.sub(r'\W', '_', host.split('.')[-1]), f'ИБП {host}', host,
                       _opt('web_user', 'DELTA_WEB_USER', ''), _opt('web_pass', 'DELTA_WEB_PASS', ''),
                       _opt('power_w', 'DELTA_POWER_W', 700), _opt('batt_wh', 'DELTA_BATT_WH', 648)))
    return out


# ───────────────────────── SNMP v1 (GET) ─────────────────────────
UPS_MIB = '1.3.6.1.2.1.33.1.'
OIDS = {
    'mfr': UPS_MIB + '1.1.0', 'model': UPS_MIB + '1.2.0', 'fw': UPS_MIB + '1.3.0',
    'batt_status': UPS_MIB + '2.1.0', 'on_batt_sec': UPS_MIB + '2.2.0', 'mins_left': UPS_MIB + '2.3.0',
    'charge': UPS_MIB + '2.4.0', 'batt_v': UPS_MIB + '2.5.0', 'temp': UPS_MIB + '2.7.0',
    'in_v': UPS_MIB + '3.3.1.3.1', 'in_f': UPS_MIB + '3.3.1.4.1',
    'src': UPS_MIB + '4.1.0', 'out_f': UPS_MIB + '4.2.0',
    'out_v': UPS_MIB + '4.4.1.2.1', 'out_w': UPS_MIB + '4.4.1.4.1', 'load': UPS_MIB + '4.4.1.5.1',
}
SRC_TEXT = {1: 'другое', 2: 'нет выхода', 3: 'сеть', 4: 'байпас', 5: 'батарея', 6: 'повышение', 7: 'понижение'}
BATT_TEXT = {1: 'неизвестно', 2: 'норма', 3: 'низкий заряд', 4: 'разряжена'}


def _tlv(tag, payload):
    n = len(payload)
    if n < 0x80:
        return bytes([tag, n]) + payload
    ln = n.to_bytes((n.bit_length() + 7) // 8, 'big')
    return bytes([tag, 0x80 | len(ln)]) + ln + payload


def _int(n):
    if n == 0:
        return _tlv(0x02, b'\x00')
    return _tlv(0x02, n.to_bytes((n.bit_length() + 8) // 8, 'big', signed=True))


def _oid_encode(oid):
    parts = [int(x) for x in oid.strip('.').split('.')]
    out = bytes([40 * parts[0] + parts[1]])
    for p in parts[2:]:
        if p == 0:
            out += b'\x00'
            continue
        chunk = []
        while p:
            chunk.insert(0, p & 0x7f)
            p >>= 7
        for i, c in enumerate(chunk):
            out += bytes([c | (0x80 if i < len(chunk) - 1 else 0)])
    return _tlv(0x06, out)


def _parse(data, i=0):
    tag = data[i]
    ln = data[i + 1]
    i += 2
    if ln & 0x80:
        n = ln & 0x7f
        ln = int.from_bytes(data[i:i + n], 'big')
        i += n
    return tag, data[i:i + ln], i + ln


def _decode_value(tag, raw):
    if tag == 0x02:
        return int.from_bytes(raw, 'big', signed=True)
    if tag == 0x04:
        return raw
    if tag == 0x05:
        return None
    if tag == 0x06:
        first = raw[0]
        out = [first // 40, first % 40]
        val = 0
        for b in raw[1:]:
            val = (val << 7) | (b & 0x7f)
            if not b & 0x80:
                out.append(val)
                val = 0
        return '.'.join(str(x) for x in out)
    if tag in (0x41, 0x42, 0x43):
        return int.from_bytes(raw, 'big')
    if tag == 0x40:
        return '.'.join(str(b) for b in raw)
    return raw


def snmp_get(oids, host, community='public', timeout=3, retries=2):
    req_id = int(time.time() * 1000) & 0x7fffffff
    varbinds = b''.join(_tlv(0x30, _oid_encode(o) + _tlv(0x05, b'')) for o in oids)
    pdu = _tlv(0xA0, _int(req_id) + _int(0) + _int(0) + _tlv(0x30, varbinds))
    packet = _tlv(0x30, _int(0) + _tlv(0x04, community.encode()) + pdu)   # version 0 = SNMPv1
    last = None
    for _ in range(retries):
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(timeout)
        try:
            s.sendto(packet, (host, 161))
            data = s.recv(65535)
        except OSError as e:
            last = e
            continue
        finally:
            s.close()
        _, msg, _ = _parse(data, 0)
        _, _, i = _parse(msg, 0)
        _, _, i = _parse(msg, i)
        _, pdu_raw, _ = _parse(msg, i)
        _, _, j = _parse(pdu_raw, 0)
        _, err_raw, j = _parse(pdu_raw, j)
        _, _, j = _parse(pdu_raw, j)
        _, vb_list, _ = _parse(pdu_raw, j)
        if _decode_value(0x02, err_raw):
            raise RuntimeError(f'SNMP error-status={_decode_value(0x02, err_raw)}')
        out, k = {}, 0
        while k < len(vb_list):
            _, vb, k = _parse(vb_list, k)
            _, oid_raw, m = _parse(vb, 0)
            tag, val_raw, _ = _parse(vb, m)
            out[_decode_value(0x06, oid_raw)] = _decode_value(tag, val_raw)
        return out
    raise RuntimeError(f'нет ответа по SNMP v1 от {host}: {last}')


# ───────────────────── карта ИБП: веб и управление ─────────────────────
class Card:
    """Логин (md5-challenge) и действия через /tgi/*.tgi."""

    def __init__(self, host):
        self.base = f'http://{host}'
        self.jar = http.cookiejar.CookieJar()
        self.op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))
        self.user = None

    def login(self, user, password=''):
        self.user, self.pw = user, password
        html = self.op.open(self.base + '/', timeout=15).read().decode('latin-1')
        ch = re.search(r'NAME="Challenge" VALUE=\s*"([^"]+)"', html, re.I).group(1)
        resp = hashlib.md5((user + password + ch).encode()).hexdigest()
        data = urllib.parse.urlencode({'Username': user, 'Password': password, 'Challenge': ch,
                                       'Response': resp, 'Submitbtn': '      OK      '}).encode()
        body = self.op.open(urllib.request.Request(self.base + '/tgi/login.tgi', data=data), timeout=15).read()
        if b'frame.htm' not in body:
            raise RuntimeError('не удалось войти в веб-интерфейс карты ИБП')

    def _get(self, path):
        return self.op.open(self.base + path, timeout=15).read().decode('latin-1')

    def _post(self, path, fields):
        data = urllib.parse.urlencode(fields).encode()
        body = self.op.open(urllib.request.Request(self.base + path, data=data), timeout=25)\
            .read().decode('latin-1', 'replace')
        # Карта держит ОДНУ веб-сессию: любой другой вход (браузер, ручная настройка) сбрасывает нашу,
        # и тогда POST отдаёт страницу логина с кодом 200. Без проверки команда «выполняется» молча.
        if 'UPS Web Server Login' in body or 'NAME="Challenge"' in body:
            self.user = None
            raise RuntimeError('сессия веб-карты сброшена (в веб карты вошёл кто-то ещё)')
        return {'ok': True}

    def _form_defaults(self, page):
        html = self._get(page)
        fields = {}
        for m in re.finditer(r'<input[^>]*NAME=\s*"?([A-Za-z_\d]+)"?[^>]*VALUE=\s*"([^"]*)"', html, re.I):
            fields[m.group(1)] = m.group(2)
        for m in re.finditer(r'<input[^>]*VALUE=\s*"([^"]*)"[^>]*NAME=\s*"?([A-Za-z_\d]+)"?', html, re.I):
            fields.setdefault(m.group(2), m.group(1))
        for m in re.finditer(r'<select[^>]*NAME=\s*"?([A-Za-z_\d]+)"?[^>]*>(.*?)</select>', html, re.I | re.S):
            sel = re.search(r'<option[^>]*selected[^>]*VALUE="?(\d+)"?', m.group(2), re.I)
            fields[m.group(1)] = sel.group(1) if sel else '1'
        return fields

    def battery_test(self, kind):
        return self._post('/tgi/mgnt_control.tgi', {'Test_Type': {'abort': '0', '10s': '3', 'until_low': '4'}[kind],
                                                   'TestNow': 'Submit'})

    def power_fail_test(self):
        return self._post('/tgi/mgnt_control.tgi', {'TestPF': 'Power Fail Test'})

    def power_restore_test(self):
        return self._post('/tgi/mgnt_control.tgi', {'TestPR': 'Power Restore Test'})

    def cancel_shutdown(self):
        return self._post('/tgi/mgnt_control.tgi', {'CShutdown': 'Cancel Shutdown'})

    def buzzer(self, mode):
        f = self._form_defaults('/mgnt_config.htm')
        f['Buzzer_Type'] = '1' if mode == 'alarm' else '2'
        f['EnBuz'] = f.get('EnBuz', '1')
        f['BUZ'] = 'Submit'
        return self._post('/tgi/mgnt_config.tgi', f)


CMD = {
    'test_10s': lambda c: c.battery_test('10s'),
    'test_until_low': lambda c: c.battery_test('until_low'),
    'test_abort': lambda c: c.battery_test('abort'),
    'power_fail_test': lambda c: c.power_fail_test(),
    'power_restore_test': lambda c: c.power_restore_test(),
    'cancel_shutdown': lambda c: c.cancel_shutdown(),
    'buzzer_silence': lambda c: c.buzzer('silence'),
    'buzzer_alarm': lambda c: c.buzzer('alarm'),
}


def read_ups(u):
    raw = snmp_get(list(OIDS.values()), u.host)
    v = {k: raw.get(o) for k, o in OIDS.items()}

    def i(x):
        return x if isinstance(x, int) else None

    def txt(x):
        return x.decode(errors='replace').strip() if isinstance(x, bytes) else (str(x) if x else '')

    load_w = i(v['out_w'])
    load_pct = i(v['load'])
    if load_pct is None and load_w and u.power_w:
        load_pct = round(load_w * 100 / u.power_w)
    charge = i(v['charge'])
    mins = i(v['mins_left'])
    if not mins and charge is not None and load_w and u.batt_wh:
        mins = round(u.batt_wh * charge / 100 * 0.8 * 0.85 / load_w * 60) if load_w else None
    return {
        'slug': u.slug, 'name': u.name, 'status': SRC_TEXT.get(i(v['src']), 'неизвестно'),
        'on_battery': i(v['src']) == 5, 'battery': BATT_TEXT.get(i(v['batt_status']), 'неизвестно'),
        'low_battery': i(v['batt_status']) in (3, 4),
        'charge': charge, 'load_w': load_w, 'load_pct': load_pct, 'runtime_min': mins,
        'input_v': (i(v['in_v']) or 0) or None, 'output_v': (i(v['out_v']) or 0) or None,
        'battery_v': round((i(v['batt_v']) or 0) / 10, 1) or None,
        'temp': i(v['temp']) or None, 'on_batt_sec': i(v['on_batt_sec']),
        'model': txt(v['model']), 'fw': txt(v['fw']),
    }


# ─────────────────────────── discovery ───────────────────────────
def ent(kind, u, field, name, **extra):
    e = {'name': name, 'unique_id': f'deltaups_{u.slug}_{field}',
         'object_id': f'delta_ups_{u.slug}_{field}',
         'default_entity_id': f"{'binary_sensor' if kind == 'binary_sensor' else 'sensor'}.delta_ups_{u.slug}_{field}",
         'device': {'identifiers': [f'delta_ups_{u.slug}'], 'name': u.name, 'manufacturer': 'Delta' if u.source == 'snmp' else '',
                    'model': u.model or ('Amplon R (сетевая карта InsightPower)' if u.source == 'snmp' else 'внешний источник (COM → MQTT)'),
                    'configuration_url': f'http://{u.host}/' if u.host else None},
         'availability_topic': f'{u.base}/status', 'payload_available': 'online', 'payload_not_available': 'offline'}
    if not e['device'].get('configuration_url'):
        e['device'].pop('configuration_url', None)
    e.update(extra)
    return f"{PREFIX}/{kind}/deltaups_{u.slug}/{field}/config", e


def discovery(u):
    st = f'{u.base}/state'
    return [
        ent('sensor', u, 'status', 'Состояние', state_topic=st, value_template='{{ value_json.status }}',
            json_attributes_topic=f'{u.base}/info', icon='mdi:information-outline'),
        ent('sensor', u, 'charge', 'Заряд АКБ', state_topic=st, value_template='{{ value_json.charge }}',
            unit_of_measurement='%', device_class='battery', state_class='measurement'),
        ent('sensor', u, 'load_w', 'Нагрузка', state_topic=st, value_template='{{ value_json.load_w }}',
            unit_of_measurement='W', device_class='power', state_class='measurement'),
        ent('sensor', u, 'load_pct', 'Загрузка ИБП', state_topic=st, value_template='{{ value_json.load_pct }}',
            unit_of_measurement='%', state_class='measurement', icon='mdi:gauge'),
        ent('sensor', u, 'runtime_min', 'Хватит при отключении', state_topic=st,
            value_template='{{ value_json.runtime_min }}', unit_of_measurement='min',
            device_class='duration', state_class='measurement'),
        ent('sensor', u, 'input_v', 'Вход, напряжение', state_topic=st, value_template='{{ value_json.input_v }}',
            unit_of_measurement='V', device_class='voltage', state_class='measurement'),
        ent('sensor', u, 'output_v', 'Выход, напряжение', state_topic=st, value_template='{{ value_json.output_v }}',
            unit_of_measurement='V', device_class='voltage', state_class='measurement'),
        ent('sensor', u, 'battery_v', 'Батарея, напряжение', state_topic=st,
            value_template='{{ value_json.battery_v }}', unit_of_measurement='V', device_class='voltage',
            state_class='measurement'),
        ent('sensor', u, 'battery', 'Состояние батареи', state_topic=st,
            value_template='{{ value_json.battery }}', icon='mdi:battery-heart-variant'),
        ent('binary_sensor', u, 'on_battery', 'Работает от батареи', state_topic=st,
            value_template='{{ value_json.on_battery }}', payload_on='True', payload_off='False',
            device_class='power', icon='mdi:power-plug-off'),
        ent('binary_sensor', u, 'low_battery', 'Низкий заряд', state_topic=st,
            value_template='{{ value_json.low_battery }}', payload_on='True', payload_off='False',
            device_class='battery', icon='mdi:battery-alert'),
    ]


# ─────────────────────────── основная логика ───────────────────────────
def main():
    once = '--once' in sys.argv
    ups_list = parse_list(_opt('ups_list', 'DELTA_LIST', ''))
    if not ups_list:
        log('список ИБП пуст — нечего опрашивать')
        return
    log(f'ИБП в списке: {len(ups_list)} — ' + ', '.join(
        f'{u.slug}({"snmp:" + u.host if u.source == "snmp" else "mqtt"})' for u in ups_list))

    for u in ups_list:
        if u.source == 'snmp' and u.user:
            try:
                u.card.login(u.user, u.password)
                log(f'{u.slug}: вход в веб карты выполнен (управление доступно)')
            except Exception as e:
                log(f'{u.slug}: вход в веб не удался — {e} (управление недоступно)')

    def on_connect(client, userdata, flags, rc, props=None):
        log(f'MQTT подключён к {MQTT_HOST}:{MQTT_PORT} (rc={rc})')
        client.subscribe(f'{ROOT}/+/cmd')
        client.subscribe(f'{ROOT}/+/state')          # данные от внешних источников (ESP32)
        client.subscribe('homeassistant/status')

    def publish_discovery(client):
        for u in ups_list:
            for topic, cfg in discovery(u):
                client.publish(topic, json.dumps(cfg, ensure_ascii=False), retain=True)
            client.publish(f'{u.base}/info', json.dumps(
                {'name': u.name, 'model': u.model or ('Amplon R' if u.source == 'snmp' else 'внешний (ESP32)'),
                 'source': u.source, 'power_w': u.power_w, 'batt_wh': u.batt_wh,
                 'host': u.host, 'slug': u.slug}, ensure_ascii=False), retain=True)

    def on_message(client, userdata, msg):
        payload = msg.payload.decode(errors='replace').strip()
        if msg.topic == 'homeassistant/status':
            if payload == 'online':
                publish_discovery(client)
            return
        m = re.match(rf'^{ROOT}/([^/]+)/state$', msg.topic)
        if m:                                       # ESP32 прислал данные для ИБП без карты
            u = next((x for x in ups_list if x.slug == m.group(1)), None)
            if u and u.source == 'mqtt':
                u.last_seen = time.time()
                client.publish(f'{u.base}/status', 'online', retain=True)
                client.publish(f'{u.base}/heartbeat', str(int(time.time())), retain=True)
            return
        m = re.match(rf'^{ROOT}/([^/]+)/cmd$', msg.topic)
        if not m:
            return
        slug = m.group(1)
        u = next((x for x in ups_list if x.slug == slug), None)
        if not u:
            log(f'команда для неизвестного ИБП {slug}: {payload}')
            return
        fn = CMD.get(payload)
        if not fn:
            log(f'{slug}: команда не распознана: {payload}')
            return
        if u.source == 'mqtt':
            # внешний ИБП (ESP32): команду получает само устройство, мы только дублируем в его топик
            client.publish(f'{u.base}/command', payload, retain=False)
            log(f'{slug}: команда переслана внешнему устройству — {payload}')
            return
        try:
            if u.user and not u.card.user:
                u.card.login(u.user, u.password)
            try:
                fn(u.card)
            except Exception:
                # чаще всего — сброшенная сессия: перелогиниваемся и повторяем один раз
                if not u.user:
                    raise
                u.card.login(u.user, u.password)
                fn(u.card)
            log(f'{slug}: команда выполнена — {payload}')
            client.publish(f'{u.base}/cmd_result', f'{payload}: ok', retain=False)
        except Exception as e:
            log(f'{slug}: команда не удалась ({payload}) — {e}')
            client.publish(f'{u.base}/cmd_result', f'{payload}: {e}', retain=False)

    log(f"брокер MQTT: {MQTT_HOST}:{MQTT_PORT}, логин: {'есть' if MQTT_USER else 'нет'}")
    client = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2, client_id=CLIENT_ID)
    if MQTT_USER:
        client.username_pw_set(MQTT_USER, MQTT_PASS)
    client.on_connect = on_connect
    client.on_message = on_message
    client.will_set(f'{ROOT}/status', 'offline', retain=True)
    _client['c'] = client
    client.connect(MQTT_HOST, MQTT_PORT, 60)
    client.loop_start()
    client.publish(f'{ROOT}/status', 'online', retain=True)
    client.publish(f'{ROOT}/upses', json.dumps(
        [{'slug': u.slug, 'name': u.name, 'host': u.host} for u in ups_list], ensure_ascii=False), retain=True)
    time.sleep(2)
    publish_discovery(client)

    if once:
        for u in (x for x in ups_list if x.source == 'snmp'):
            st = read_ups(u)
            client.publish(f'{u.base}/state', json.dumps(st, ensure_ascii=False), retain=True)
            log(f'{u.slug}: ' + json.dumps(st, ensure_ascii=False)[:160])
        time.sleep(2)
        return

    stale_after = STALE_SEC
    while True:
        for u in ups_list:
            if u.source == 'mqtt':
                # внешний ИБП: данные приходят сами; следим, что они не пропали
                if u.last_seen and time.time() - u.last_seen > stale_after:
                    log(f'{u.slug}: нет данных от внешнего устройства более {int(stale_after)} с')
                    client.publish(f'{u.base}/status', 'offline', retain=True)
                    u.last_seen = 0
                continue
            try:
                st = read_ups(u)
                client.publish(f'{u.base}/state', json.dumps(st, ensure_ascii=False), retain=True)
                client.publish(f'{u.base}/status', 'online', retain=True)
                client.publish(f'{u.base}/heartbeat', str(int(time.time())), retain=True)
                log(f"{u.slug}: {st['status']} {st['charge']}% {st['load_w']} Вт {st['runtime_min']} мин")
            except Exception as e:
                log(f'{u.slug}: опрос не удался — {e}')
                client.publish(f'{u.base}/status', 'offline', retain=True)
                client.publish(f'{u.base}/state', json.dumps(
                    {'slug': u.slug, 'name': u.name, 'status': 'нет связи', 'error': str(e)},
                    ensure_ascii=False), retain=True)
        time.sleep(POLL)


if __name__ == '__main__':
    try:
        main()
    except Exception:
        import traceback
        log('КРИТИЧЕСКАЯ ОШИБКА:', traceback.format_exc())
        raise
```

## `deltaups/config.yaml`

```yaml
name: ИБП Delta (сетевая карта)
version: "1.2.1"
slug: deltaups
description: ИБП Delta Amplon R на сетевой карте InsightPower — данные и управление в Home Assistant (SNMPv1 → MQTT, много ИБП)
url: http://192.168.1.114/sergei/ha-deltaups
arch:
  - amd64
  - aarch64
startup: application
boot: auto
init: false
services:
  - mqtt:want
map:
  - config:rw
options:
  ups_list: ""
  stale_seconds: 120
  poll: 30
  web_user: ""
  web_pass: ""
  log_url: ""
  mqtt_host: ""
  mqtt_port: 1883
  mqtt_user: ""
  mqtt_pass: ""
schema:
  ups_list: str
  ups_host: str?
  power_w: float?
  batt_wh: float?
  poll: int(10,3600)
  stale_seconds: int(30,3600)
  web_user: str
  web_pass: password
  log_url: str
  mqtt_host: str
  mqtt_port: int
  mqtt_user: str
  mqtt_pass: password
```

## `deltaups/Dockerfile`

```dockerfile
FROM python:3.12-alpine
LABEL io.hass.type="addon"
RUN pip install --no-cache-dir paho-mqtt==2.1.0
WORKDIR /app
COPY deltaups_mqtt.py run.sh /app/
COPY card /app/card
RUN chmod +x /app/run.sh
CMD ["/app/run.sh"]
```

## `deltaups/run.sh`

```sh
#!/usr/bin/env sh
# Опции аддона читает deltaups_mqtt.py из /data/options.json.
# Здесь же обновляем Lovelace-карту в /config/www, чтобы она всегда была свежей.
set -e
echo "ИБП Delta → MQTT: запуск"
if [ -d /config/www ] && [ -f /app/card/delta-ups-card.js ]; then
  cp -f /app/card/delta-ups-card.js /config/www/delta-ups-card.js && echo "карта: /config/www/delta-ups-card.js обновлена"
else
  echo "карта: /config/www недоступен (нет map config:rw) — пропускаю копирование"
fi
exec python3 -u /app/deltaups_mqtt.py
```

## `deltaups/card/delta-ups-card.js`

```javascript
/* Delta UPS Card — футуристичная плитка для одного или многих ИБП Delta.
 *
 * Ресурс: /local/delta-ups-card.js
 * Конфиг:
 *   type: custom:delta-ups-card
 *   devices: [137, 251]        # необязательно: slug'и; пусто — найти все автоматически
 *   columns: 3                 # необязательно: 1..6
 *   accent: '#39ffb0'          # необязательно: основной неоновый цвет
 */
const DEFAULT_ACCENT = '#39ffb0';

class DeltaUpsCard extends HTMLElement {
  setConfig(config) {
    this._config = config || {};
    this._devices = (this._config.devices || []).map(String);
    if (!this._root) this._build();
    this._render();
  }

  set hass(hass) {
    this._hass = hass;
    this._render();
  }

  getCardSize() {
    return 6;
  }

  /** Раздел «Секции» в HA: карта занимает всю ширину, минимум 6 колонок из 12. */
  getGridOptions() {
    return { columns: 12, min_columns: 6, rows: 'auto' };
  }

  /** Классическая сетка (старое API). */
  getLayoutOptions() {
    return { grid_columns: 12, grid_min_columns: 6, grid_max_columns: 12, grid_rows: 'auto' };
  }

  _build() {
    this._root = this.attachShadow({ mode: 'open' });
    this._root.innerHTML = `
      <style>
        :host { display: block; width: 100%; min-width: 340px; }
        .wrap {
          --accent: ${this._config?.accent || DEFAULT_ACCENT};
          --bg0: #05070d;
          --bg1: #0a1020;
          --line: rgba(120, 220, 255, .18);
          --txt: #dff3ff;
          --dim: #7d93a8;
          font-family: ui-monospace, "SF Mono", "JetBrains Mono", Menlo, Consolas, monospace;
          display: grid;
          gap: 14px;
          grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
          align-items: start;
          padding: 2px;
        }
        .tile {
          position: relative; border-radius: 18px; padding: 14px 16px 12px; max-width: 470px;
          background:
            radial-gradient(120% 90% at 10% 0%, rgba(57,255,176,.10), transparent 55%),
            radial-gradient(120% 120% at 100% 100%, rgba(0,140,255,.13), transparent 60%),
            linear-gradient(160deg, var(--bg1), var(--bg0) 70%);
          border: 1px solid var(--line);
          box-shadow: 0 10px 30px rgba(0,0,0,.45), inset 0 1px 0 rgba(255,255,255,.05);
          overflow: hidden; color: var(--txt);
          transition: transform .25s ease, box-shadow .25s ease, border-color .25s ease;
        }
        .tile:hover { transform: translateY(-2px); border-color: rgba(57,255,176,.45);
          box-shadow: 0 16px 40px rgba(0,0,0,.55), 0 0 24px rgba(57,255,176,.10); }
        .tile.st-battery { border-color: rgba(255,179,71,.55); box-shadow: 0 10px 30px rgba(0,0,0,.5), 0 0 26px rgba(255,179,71,.18); }
        .tile.st-offline, .tile.st-fault { border-color: rgba(255,77,109,.55); box-shadow: 0 10px 30px rgba(0,0,0,.5), 0 0 26px rgba(255,77,109,.18); }
        .tile::after { content: ""; position: absolute; inset: -40% 0 auto 0; height: 34%;
          background: linear-gradient(180deg, transparent, rgba(57,255,176,.05), transparent);
          animation: scan 8s linear infinite; pointer-events: none; }
        @keyframes scan { 0% { transform: translateY(0); } 100% { transform: translateY(420%); } }
        .tile .corner { position: absolute; width: 11px; height: 11px; border: 1px solid rgba(57,255,176,.55); opacity: .65; }
        .tile .c1 { top: 7px; left: 7px; border-right: 0; border-bottom: 0; border-radius: 3px 0 0 0; }
        .tile .c2 { top: 7px; right: 7px; border-left: 0; border-bottom: 0; border-radius: 0 3px 0 0; }
        .tile .c3 { bottom: 7px; left: 7px; border-right: 0; border-top: 0; border-radius: 0 0 0 3px; }
        .tile .c4 { bottom: 7px; right: 7px; border-left: 0; border-top: 0; border-radius: 0 0 3px 0; }

        .head { display: flex; align-items: flex-start; gap: 8px; position: relative; z-index: 2; }
        .ttl { min-width: 0; flex: 1 1 auto; }
        .led { display: inline-block; width: 7px; height: 7px; border-radius: 50%; margin-right: 6px;
          background: #39ffb0; box-shadow: 0 0 8px #39ffb0; vertical-align: middle; }
        .led.battery { background: #ffb347; box-shadow: 0 0 8px #ffb347; animation: blink 1.2s steps(2,start) infinite; }
        .led.fault, .led.offline { background: #ff4d6d; box-shadow: 0 0 8px #ff4d6d; animation: blink 1.2s steps(2,start) infinite; }
        .big-ring.pulse svg { animation: ringPulse 2.4s ease-in-out infinite; }
        @keyframes ringPulse { 0%,100% { filter: brightness(1); } 50% { filter: brightness(1.35) drop-shadow(0 0 10px #ff4d6d); } }
        .name { font-size: 13.5px; font-weight: 600; letter-spacing: .3px; cursor: pointer;
          white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
        .name:hover { color: var(--accent); }
        .sub { font-size: 10px; color: var(--dim); margin-top: 3px; letter-spacing: .2px;
          white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
        .pill { flex: 0 0 auto; font-size: 9.5px; letter-spacing: .9px; text-transform: uppercase;
          padding: 4px 8px; border-radius: 999px; white-space: nowrap;
          border: 1px solid rgba(57,255,176,.5); color: #b6ffe6; background: rgba(57,255,176,.10);
          box-shadow: 0 0 14px rgba(57,255,176,.20) inset; }
        .pill.battery { border-color: rgba(255,179,71,.6); color: #ffd9a8; background: rgba(255,179,71,.12); }
        .pill.offline, .pill.fault { border-color: rgba(255,77,109,.6); color: #ffc2cd; background: rgba(255,77,109,.12); }
        .pill.battery::before, .pill.fault::before, .pill.offline::before {
          content: "●"; margin-right: 4px; animation: blink 1.2s steps(2, start) infinite; }
        .pill.online::before { content: "●"; margin-right: 4px; opacity: .85; }
        @keyframes blink { 50% { opacity: .15; } }

        .main { display: grid; grid-template-columns: auto 1fr; gap: 12px; align-items: center;
          margin-top: 12px; position: relative; z-index: 2; }
        .ring { position: relative; }
        .ring svg { display: block; transform: rotate(-90deg); }
        .ring .val { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; }
        .big-ring .big { font-size: 26px; font-weight: 700; letter-spacing: -1px; line-height: 1; }
        .big-ring .lbl { font-size: 8px; letter-spacing: 1.1px; color: var(--dim); text-transform: uppercase; margin-top: 4px; }
        .small-ring .small-num { font-size: 13px; font-weight: 600; }
        .small-ring .lbl { font-size: 7.5px; letter-spacing: .8px; color: var(--dim); text-transform: uppercase; }

        .side { min-width: 0; display: flex; flex-direction: column; gap: 9px; }
        .mini { display: flex; align-items: center; gap: 10px; }
        .watts { display: flex; align-items: baseline; gap: 4px; }
        .watts b { font-size: 20px; font-weight: 700; color: #eaf7ff; letter-spacing: -.5px; }
        .watts span { font-size: 9.5px; color: var(--dim); letter-spacing: .6px; text-transform: uppercase; }
        .facts { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 5px; }
        .fact { background: rgba(255,255,255,.03); border: 1px solid rgba(120,220,255,.10);
          border-radius: 9px; padding: 4px 7px; min-width: 0; }
        .fact span { display: block; font-size: 8px; letter-spacing: .9px; color: var(--dim); text-transform: uppercase; }
        .fact b { font-size: 12.5px; font-weight: 600; color: #eaf7ff; white-space: nowrap;
          overflow: hidden; text-overflow: ellipsis; display: block; }
        .fact b i { font-style: normal; font-size: 9px; color: var(--dim); margin-left: 2px; }
        .fact b.word { font-size: 11.5px; color: var(--accent); }

        .bar { height: 3px; border-radius: 3px; background: rgba(120,220,255,.10); overflow: hidden;
          margin-top: 11px; position: relative; z-index: 2; }
        .bar i { display: block; height: 100%; width: 0; background: linear-gradient(90deg, #6ec6ff, var(--accent));
          box-shadow: 0 0 10px var(--accent); transition: width .6s ease; }

        .foot { display: flex; align-items: center; gap: 8px; margin-top: 9px; position: relative; z-index: 2; }
        .rt { font-size: 10px; color: var(--dim); letter-spacing: .3px; }
        .rt b { color: var(--accent); font-size: 12px; font-weight: 600; }
        .acts { margin-left: auto; display: flex; gap: 5px; }
        .act { width: 28px; height: 24px; display: inline-flex; align-items: center; justify-content: center;
          border-radius: 7px; border: 1px solid rgba(120,220,255,.16); background: rgba(120,220,255,.05);
          color: #bfe9ff; cursor: pointer; font-size: 11px; transition: all .18s ease; }
        .act:hover { border-color: var(--accent); color: #061018; background: var(--accent);
          box-shadow: 0 0 16px rgba(57,255,176,.5); }
        .act.warn:hover { border-color: #ffb347; background: #ffb347; box-shadow: 0 0 16px rgba(255,179,71,.5); }
        .empty { color: var(--dim); font-size: 12px; padding: 14px; border: 1px dashed var(--line); border-radius: 14px; }
        .bar { height: 3px; border-radius: 3px; background: rgba(120,220,255,.10); overflow: hidden; margin-top: 9px; position: relative; z-index: 2; }
        .bar i { display: block; height: 100%; width: 0; background: linear-gradient(90deg, var(--accent), #6ec6ff); box-shadow: 0 0 10px var(--accent); transition: width .6s ease; }
      </style>
      <div class="wrap"></div>`;
    this._wrap = this._root.querySelector('.wrap');
  }

  _state(slug, field) {
    return this._hass && this._hass.states[`sensor.delta_ups_${slug}_${field}`];
  }

  _findSlugs() {
    if (this._devices.length) return this._devices;
    const slugs = new Set();
    for (const id of Object.keys((this._hass && this._hass.states) || {})) {
      const m = id.match(/^sensor\.delta_ups_([a-z0-9_]+)_charge$/);
      if (m) slugs.add(m[1]);
    }
    return [...slugs].sort();
  }

  _num(v) {
    const n = parseFloat(v);
    return Number.isFinite(n) ? n : null;
  }

  _ring(pct, size, stroke, color, glow) {
    const r = (size - stroke) / 2;
    const c = 2 * Math.PI * r;
    const val = Math.max(0, Math.min(100, pct == null ? 0 : pct));
    const dash = (val / 100) * c;
    return `<svg width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">
      <circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="none" stroke="rgba(120,220,255,.10)" stroke-width="${stroke}"/>
      <circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="none" stroke="${color}" stroke-width="${stroke}"
        stroke-linecap="round" stroke-dasharray="${dash} ${c}" style="filter: drop-shadow(0 0 ${glow}px ${color}); transition: stroke-dasharray .6s ease;"/>
    </svg>`;
  }

  _tile(slug) {
    const hass = this._hass;
    const charge = this._num(this._state(slug, 'charge')?.state);
    const loadPct = this._num(this._state(slug, 'load_pct')?.state);
    const loadW = this._num(this._state(slug, 'load_w')?.state);
    const runtime = this._num(this._state(slug, 'runtime_min')?.state);
    const statusS = this._state(slug, 'status');
    const status = statusS ? statusS.state : 'неизвестно';
    const info = (statusS && statusS.attributes) || {};
    const onBatt = hass?.states[`binary_sensor.delta_ups_${slug}_on_battery`]?.state === 'on';
    const low = hass?.states[`binary_sensor.delta_ups_${slug}_low_battery`]?.state === 'on';
    const inV = this._num(this._state(slug, 'input_v')?.state);
    const outV = this._num(this._state(slug, 'output_v')?.state);
    const battV = this._num(this._state(slug, 'battery_v')?.state);
    const chargeS = this._state(slug, 'charge');
    const dead = !statusS || statusS.state === 'unavailable' || (chargeS && chargeS.state === 'unavailable');
    const cls = dead ? 'st-offline' : (onBatt || status === 'батарея') ? 'st-battery' : low ? 'st-fault' : '';
    const pill = dead ? 'offline' : (onBatt || status === 'батарея') ? 'battery' : low ? 'fault' : 'online';
    const pillText = dead ? 'нет связи' : (onBatt || status === 'батарея') ? 'на батарее' : low ? 'низкий заряд' : 'сеть';
    const name = info.name || `ИБП ${slug}`;
    const host = info.host || '';
    const chargeColor = charge == null ? '#7d93a8' : charge >= 60 ? '#39ffb0' : charge >= 30 ? '#ffb347' : '#ff4d6d';
    const loadColor = loadPct == null ? '#7d93a8' : loadPct >= 85 ? '#ff4d6d' : loadPct >= 60 ? '#ffb347' : '#6ec6ff';
    const rtText = runtime == null ? '—' : runtime >= 60 ? `${Math.floor(runtime / 60)} ч ${runtime % 60} мин` : `${runtime} мин`;
    return `<div class="tile ${cls}" data-slug="${slug}">
      <i class="corner c1"></i><i class="corner c2"></i><i class="corner c3"></i><i class="corner c4"></i>
      <div class="head">
        <div class="ttl">
          <div class="name" data-more="${slug}" title="${name}"><i class="led ${pill}"></i>${name}</div>
          <div class="sub">${host}${info.model ? ' · ' + info.model : ''}</div>
        </div>
        <div class="pill ${pill}">${pillText}</div>
      </div>
      <div class="main">
        <div class="ring big-ring ${charge != null && charge < 30 ? 'pulse' : ''}">${this._ring(charge, 104, 8, chargeColor, 8)}
          <div class="val"><div class="big">${charge == null ? '—' : Math.round(charge) + '%'}</div><div class="lbl">заряд АКБ</div></div></div>
        <div class="side">
          <div class="mini">
            <div class="ring small-ring">${this._ring(loadPct, 56, 4, loadColor, 4)}
              <div class="val"><div class="small-num">${loadPct == null ? '—' : Math.round(loadPct) + '%'}</div><div class="lbl">нагр.</div></div></div>
            <div class="watts"><b>${loadW == null ? '—' : Math.round(loadW)}</b><span>Вт</span></div>
          </div>
          <div class="facts">
            <div class="fact"><span>вход</span><b>${inV == null ? '—' : Math.round(inV)}<i>В</i></b></div>
            <div class="fact"><span>выход</span><b>${outV == null ? '—' : Math.round(outV)}<i>В</i></b></div>
            <div class="fact"><span>АКБ</span><b>${battV == null ? '—' : battV.toFixed(1)}<i>В</i></b></div>
            <div class="fact"><span>режим</span><b class="word">${dead ? '—' : status}</b></div>
          </div>
        </div>
      </div>
      <div class="bar"><i style="width:${loadPct == null ? 0 : Math.min(100, loadPct)}%"></i></div>
      <div class="foot">
        <div class="rt">автономия <b>${rtText}</b></div>
        <div class="acts">
          <span class="act" title="Тест батареи 10 с" data-cmd="test_10s">⚡</span>
          <span class="act warn" title="Прервать тест" data-cmd="test_abort">■</span>
          <span class="act" title="Тишина зуммера" data-cmd="buzzer_silence">🔇</span>
          <span class="act warn" title="Отменить отключение" data-cmd="cancel_shutdown">✕</span>
        </div>
      </div>
    </div>`;
  }

  _render() {
    if (!this._wrap || !this._hass) return;
    const slugs = this._findSlugs();
    if (!slugs.length) {
      this._wrap.innerHTML = `<div class="empty">ИБП не найдены: нет сущностей <code>sensor.delta_ups_&lt;id&gt;_charge</code>.
        Проверьте аддон «ИБП Delta (сетевая карта)» и опцию <code>ups_list</code>.</div>`;
      return;
    }
    if (this._config?.columns) {
      this._wrap.style.gridTemplateColumns = `repeat(${Math.max(1, Math.min(6, this._config.columns))}, minmax(0, 1fr))`;
    }
    this._wrap.innerHTML = slugs.map((s) => this._tile(s)).join('');
    this._wrap.querySelectorAll('[data-cmd]').forEach((el) => {
      el.addEventListener('click', (ev) => {
        ev.stopPropagation();
        const slug = el.closest('.tile')?.dataset.slug;
        const cmd = el.dataset.cmd;
        if (!slug) return;
        this._hass.callService('mqtt', 'publish', { topic: `deltaups/${slug}/cmd`, payload: cmd });
      });
    });
    this._wrap.querySelectorAll('[data-more]').forEach((el) => {
      el.addEventListener('click', () => {
        const slug = el.dataset.more;
        this.dispatchEvent(new CustomEvent('hass-more-info', {
          bubbles: true, composed: true, detail: { entityId: `sensor.delta_ups_${slug}_status` },
        }));
      });
    });
  }
}

customElements.define('delta-ups-card', DeltaUpsCard);

window.customCards = window.customCards || [];
window.customCards.push({
  type: 'delta-ups-card',
  name: 'ИБП Delta',
  description: 'Футуристичная плитка ИБП Delta (SNMP→MQTT), сама находит все ИБП',
});
```

## `repository.yaml`

```yaml
name: DSH add-ons (офис 192.168.1.0/24)
url: http://192.168.1.114/sergei/ha-deltaups
maintainer: dsh <dsh@dsh.local>
```

## `tools/snmp_check.py`

```python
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
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    host = args[0] if args else "192.168.1.137"
    sys.exit(check(host, as_json="--json" in sys.argv))
```

## `tools/delta_card.py`

```python
#!/usr/bin/env python3
"""
Консольный инструмент для сетевых карт Delta InsightPower SNMP (UPS Web Card).
Консоль: COM (правый RJ45 без светодиодов), 2400 8N1, кабель RJ45→DB9,
~0,06 с на символ (быстрее — карта обрезает строку, медленнее 1 с — рвёт).

Что выяснено на живой карте 06.12.2026 (UPS Web 1.17e):
  * вход «rstadmin» → (Password Mismatched!) → «admin» открывает меню; после сброса
    логин admin/password на этой прошивке НЕ работает — снова заходим через rstadmin;
  * подтверждение сброса принимает ТОЛЬКО большую «Y» (маленькая «y» глотается);
  * после [a]+Y карта печатает «To back to normal mode, please set the dip SW1 SW2 OFF».
    и возвращается к «Password:»; настройки применяются по [0] Save And Exit;
  * [2] System Configuration: 1 IP, 2 mask, 3 gw, 4 DNS, 5 BOOTP/DHCP, 6 HTTP, 7 Telnet,
    8 HTTP port, 9 Telnet port, a SNMP port, b trap port, c Host Name(NetBIOS),
    d Contactor, e Location, f Status Stable, 0 Back;
  * [3] SNMP Access Table: по умолчанию [1] «Other SNMP NMSs / public / Read Only» —
    SNMPv1 работает сразу, настраивать не нужно.

Команды:
  probe                     найти скорость/карту (Enter + слушать)
  dump                      войти и распечатать меню + [1] User Manager
  provision --hostname NAME сброс + DHCP Enable + имя + Save And Exit  (основная)
  reset                     только сброс к заводским

Логи: tools/logs/card-<дата>.log (сырой обмен с метками времени).
"""
import argparse
import datetime
import os
import pathlib
import re
import sys
import time

LOG_DIR = pathlib.Path(os.environ.get("DELTA_CARD_LOGS", pathlib.Path(__file__).with_name("logs")))


class Card:
    PROMPT_PASSWORD = "password:"
    PROMPT_LOGIN = "login as:"
    PROMPT_MENU = "main menu"
    PROMPT_CHOICE = "your choice =>"
    PROMPT_SURE = "[y]es/[n]o"

    def __init__(self, port="/dev/ttyUSB0", baud=2400, gap=0.06, quiet=False):
        import serial
        self.ser = serial.Serial(port, baud, bytesize=8, parity="N", stopbits=1, timeout=0.15)
        self.gap = gap
        self.quiet = quiet
        self.buf = ""
        LOG_DIR.mkdir(parents=True, exist_ok=True)
        self.log_path = LOG_DIR / f"card-{datetime.datetime.now():%Y%m%d-%H%M%S}.log"
        self.log = open(self.log_path, "w", encoding="utf-8")
        self._log(f"=== {port} {baud} 8N1, gap={gap:.2f}s ===")

    # --- журнал ---
    def _log(self, text):
        self.log.write(f"[{datetime.datetime.now():%H:%M:%S.%f}] {text}\n")
        self.log.flush()

    def say(self, text=""):
        if not self.quiet:
            print(text, flush=True)

    def close(self):
        try:
            self.ser.close()
        finally:
            self.log.close()

    # --- обмен ---
    def pump(self, seconds):
        got = ""
        end = time.time() + seconds
        while time.time() < end:
            data = self.ser.read(self.ser.in_waiting or 1)
            if data:
                chunk = data.decode("latin-1", errors="replace")
                got += chunk
                self._log(chunk)
                if not self.quiet:
                    print(chunk, end="", flush=True)
        self.buf += got
        return got

    def send(self, text):
        self._log(f"\n>>> {text!r}\n")
        self.say(f"\n>>> {text!r}")
        for ch in text:
            self.ser.write(ch.encode("latin-1"))
            self.ser.flush()
            time.sleep(self.gap)
        self.ser.write(b"\r")
        self.ser.flush()
        time.sleep(0.3)

    def wait(self, needles, timeout=12.0, poll=0.25):
        """Ждёт любую из подстрок; возвращает True/False."""
        needles = [n.lower() for n in needles]
        end = time.time() + timeout
        while time.time() < end:
            self.pump(poll)
            low = self.buf.lower()
            if any(n in low for n in needles):
                return True
        return False

    def _fresh(self):
        """Очищает буфер, чтобы ждать именно новую подсказку."""
        self.buf = ""

    # --- шаги ---
    def wait_prompt(self, needles, timeout=20.0, settle=0.6):
        """Ждёт именно подсказку ввода: сначала чистит буфер, чтобы не сработало на старом тексте."""
        self._fresh()
        ok = self.wait(needles, timeout=timeout)
        if ok:
            self.pump(settle)
        return ok

    def escape_to_login(self):
        """Выбирается из меню/подменю до приглашения входа.

        В подменю System Configuration пункта [z] нет (только [0] Back), а нажатие «z» карта
        принимает за ввод значения — так можно застрять в «Port Number =>». Поэтому нажимаем
        [0] несколько раз, а затем [z] только если уже в главном меню.
        """
        self._fresh()
        self.pump(1.0)
        for _ in range(5):
            low = self.buf.lower()
            if self.PROMPT_PASSWORD in low or self.PROMPT_LOGIN in low:
                return True
            if "main menu" in low:
                self.send("z")
            else:
                self.send("0")
            self.pump(2.5)
        low = self.buf.lower()
        return self.PROMPT_PASSWORD in low or self.PROMPT_LOGIN in low

    def login_via_rstadmin(self):
        """rstadmin (сброс «заказывается») + admin → меню. Работает и до, и после сброса."""
        if not (self.PROMPT_PASSWORD in self.buf.lower() or self.PROMPT_LOGIN in self.buf.lower()):
            self.escape_to_login()
        self._fresh()
        self.send("")
        self.wait([self.PROMPT_PASSWORD, self.PROMPT_LOGIN, self.PROMPT_MENU], timeout=6)
        self._fresh()
        self.send("rstadmin")
        self.wait([self.PROMPT_PASSWORD, "mismatch", self.PROMPT_MENU], timeout=10)
        time.sleep(1.0)
        self._fresh()
        self.send("admin")
        # меню печатается несколько секунд — ждём именно приглашение выбора
        ok = self.wait_prompt([self.PROMPT_CHOICE], timeout=25)
        self.say("\n--- меню: " + ("открыто" if ok else "НЕ ПОЯВИЛОСЬ") + " ---")
        return ok

    def reset_to_defaults(self):
        if not self.login_via_rstadmin():
            return False
        self.send("a")
        if not self.wait_prompt([self.PROMPT_SURE], timeout=12):
            self.say("\n[!] подтверждение сброса не появилось — 'a' не дошла")
            return False
        self._fresh()
        self.send("Y")  # именно заглавная!
        ok = self.wait(["back to normal mode"], timeout=25)
        self.say("\n--- сброс: " + ("подтверждён картой" if ok else "без ответа (проверьте лог)") + " ---")
        self.pump(2.0)
        return ok

    def open_system_config(self):
        self.send("2")
        ok = self.wait_prompt([self.PROMPT_CHOICE], timeout=15)
        self.pump(1.0)
        return ok

    def sysconf_state(self):
        text = self.buf
        def grab(num):
            m = re.search(rf"\[{num}\]\.([^:]+):\s*(.+)$", text, re.MULTILINE)
            return (m.group(1).strip(), m.group(2).strip()) if m else (None, None)
        return grab

    def ensure_dhcp(self):
        name, value = self.sysconf_state()("5")
        self.say(f"\n--- DHCP сейчас: {value!r} ---")
        if value and "enable" in value.lower():
            self.say("--- DHCP уже включён, пропускаю ---")
            return True
        self.send("5")
        self.wait_prompt([self.PROMPT_CHOICE], timeout=12)
        self.pump(1.0)
        _, value = self.sysconf_state()("5")
        self.say(f"--- DHCP после переключения: {value!r} ---")
        return bool(value and "enable" in value.lower())

    def set_hostname(self, name):
        self.send("c")
        if not self.wait_prompt(["host name =>"], timeout=10):
            self.say("--- поле Host Name не открылось ---")
            return False
        self._fresh()
        self.send(name)
        self.wait_prompt([self.PROMPT_CHOICE], timeout=15)
        self.pump(1.0)
        _, value = self.sysconf_state()("c")
        self.say(f"--- имя карты: {value!r} ---")
        return bool(value and value.strip().upper() == name.upper())

    def back_and_save(self):
        self.send("0")
        self.wait_prompt([self.PROMPT_CHOICE], timeout=15)
        self.send("0")
        ok = self.wait(["back to normal mode", self.PROMPT_PASSWORD], timeout=25)
        self.pump(2.0)
        self.say("\n--- сохранено: " + ("да" if ok else "не подтверждено") + " ---")
        return ok


def cmd_probe(args):
    for baud in (2400, 9600, 19200, 115200):
        try:
            import serial
            ser = serial.Serial(args.port, baud, bytesize=8, parity="N", stopbits=1, timeout=0.15)
        except Exception as exc:  # noqa: BLE001
            print(f"{args.port}: не открыть — {exc}")
            return 1
        try:
            time.sleep(0.3)
            ser.write(b"\r\r")
            ser.flush()
            time.sleep(1.3)
            data = ser.read(ser.in_waiting or 1)
            print(f"{baud:>6} бод: {len(data):>3} байт — {data.decode('latin-1', 'replace').strip()[:150]!r}")
        finally:
            ser.close()
    return 0


def cmd_dump(args):
    c = Card(args.port, args.baud, args.gap, quiet=args.quiet)
    try:
        if not c.login_via_rstadmin():
            return 2
        c._fresh(); c.send("1"); c.wait(["user manager", c.PROMPT_CHOICE], timeout=10); c.pump(2.0)
        c._fresh(); c.send("0"); c.pump(2.0)
        print(f"\nлог: {c.log_path}")
        return 0
    finally:
        c.close()


def cmd_reset(args):
    c = Card(args.port, args.baud, args.gap, quiet=args.quiet)
    try:
        ok = c.reset_to_defaults()
        print(f"\nлог: {c.log_path}")
        return 0 if ok else 3
    finally:
        c.close()


def cmd_provision(args):
    c = Card(args.port, args.baud, args.gap, quiet=args.quiet)
    try:
        c.say(f"\n=== карта {args.hostname} ===")
        if not c.reset_to_defaults():
            print("\n[!] сброс не подтверждён — смотрите лог")
            return 3
        if not c.login_via_rstadmin():
            print("\n[!] после сброса не удалось снова войти в меню")
            return 4
        if not c.open_system_config():
            print("\n[!] не открылось System Configuration")
            return 5
        dhcp_ok = c.ensure_dhcp()
        name_ok = c.set_hostname(args.hostname)
        saved = c.back_and_save()
        print(f"\nИТОГ: сброс=OK, DHCP={dhcp_ok}, имя={name_ok}, сохранено={saved}")
        print(f"лог: {c.log_path}")
        return 0 if (dhcp_ok and name_ok and saved) else 6
    finally:
        c.close()


def main(argv=None):
    p = argparse.ArgumentParser(description="Delta InsightPower SNMP card console tool")
    p.add_argument("command", choices=["probe", "dump", "provision", "reset"])
    p.add_argument("--port", default="/dev/ttyUSB0")
    p.add_argument("--baud", type=int, default=2400)
    p.add_argument("--gap", type=float, default=0.06)
    p.add_argument("--hostname", default="UPS-CARD-01")
    p.add_argument("--quiet", action="store_true", help="не печатать сырой обмен (всё равно пишется в лог)")
    args = p.parse_args(argv)
    return {"probe": cmd_probe, "dump": cmd_dump, "provision": cmd_provision, "reset": cmd_reset}[args.command](args)


if __name__ == "__main__":
    sys.exit(main())
```

## `tools/find_cards.py`

```python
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
    sys.exit(main())
```
