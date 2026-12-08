# Аддон Home Assistant «ИБП Delta (Rust)»: статический бинарь в alpine.
# Supervisor собирает образ сам при установке (build-контекст — эта папка).
# Зависимости лежат в vendor.tgz — сборка не ходит в crates.io (в контейнере Supervisor
# TLS до static.crates.io режется, поэтому офлайн-сборка здесь обязательна).
# Локальная сборка: docker build -t deltaups-rs .

FROM rust:1-alpine AS build
# apk в контейнере сборки Supervisor без сети — musl-dev ставим «мягко»:
# если слой закэширован, он уже есть; для наших зависимостей (чистый Rust) он не обязателен.
RUN apk add --no-cache musl-dev || echo "musl-dev недоступен, продолжаем со стандартным образом"
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY vendor.tgz ./
RUN tar -xzf vendor.tgz && rm vendor.tgz
COPY .cargo ./.cargo
COPY crates ./crates
RUN cargo build --release --offline --bin deltaups-bridge

FROM alpine:3.20
LABEL io.hass.type="addon" \
      io.hass.name="ИБП Delta (Rust)" \
      io.hass.description="SNMPv1 и веб-управление картой Delta InsightPower → MQTT discovery" \
      io.hass.version="2.0.0"
# Финальному образу пакеты не нужны: TLS не используется (карта — HTTP, MQTT — локальный брокер),
# а apk в контейнере сборки без сети. Поэтому только бинарь, карта и скрипт запуска.
COPY --from=build /src/target/release/deltaups-bridge /usr/local/bin/deltaups-bridge
COPY card/delta-ups-card.js /app/card/delta-ups-card.js
COPY run.sh /run.sh
RUN chmod +x /run.sh
CMD ["/run.sh"]
