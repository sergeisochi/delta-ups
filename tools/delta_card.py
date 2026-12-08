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
