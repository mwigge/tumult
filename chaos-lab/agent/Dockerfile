FROM python:3.13-slim@sha256:8ecf205d1da0963036b80808e1d91b2a92c6eb305ecf9e663b5b4934e33d0f1f AS binary
COPY scripts/install_tumult.py /tmp/install_tumult.py
RUN python /tmp/install_tumult.py && tumult --version

FROM python:3.13-slim@sha256:8ecf205d1da0963036b80808e1d91b2a92c6eb305ecf9e663b5b4934e33d0f1f
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 HOME=/tmp
WORKDIR /app
COPY agent/requirements.txt /app/requirements.txt
RUN pip install --no-cache-dir -r requirements.txt && python -m pip uninstall -y pip \
    && mkdir /data && chown 10001:10001 /data
COPY --from=binary /usr/local/bin/tumult /usr/local/bin/tumult
COPY --from=binary /usr/local/bin/tumult-net-proxyd /usr/local/bin/tumult-net-proxyd
COPY agent/ /app/agent/
# "kit" is the named build context that docker-compose.yml points at labs/kit.
COPY --from=kit labkit/ /app/labkit/
COPY web/ /app/web/
USER 10001:10001
EXPOSE 8000
CMD ["python", "-m", "uvicorn", "agent.app:app", "--host", "0.0.0.0", "--port", "8000", "--no-access-log", "--no-proxy-headers"]
