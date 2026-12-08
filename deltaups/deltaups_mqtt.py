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
