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
