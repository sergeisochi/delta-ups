FROM python:3.12-alpine
LABEL io.hass.type="addon"
RUN pip install --no-cache-dir paho-mqtt==2.1.0
WORKDIR /app
COPY deltaups_mqtt.py run.sh /app/
COPY card /app/card
RUN chmod +x /app/run.sh
CMD ["/app/run.sh"]
