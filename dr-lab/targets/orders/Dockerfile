# The orders app of the DR lab. It writes an order every 200 ms to the
# server of the pair that takes writes and answers /health and /check.
#
# Hardening, as in the chaos lab: it runs as 10001:10001 with a read-only
# root (Python writes no bytecode), all capabilities dropped and
# no-new-privileges. It needs no writable place but a small /tmp tmpfs.
# psycopg-binary brings its own libpq, so the image needs no system
# packages.
FROM python:3.13-slim@sha256:8ecf205d1da0963036b80808e1d91b2a92c6eb305ecf9e663b5b4934e33d0f1f
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
WORKDIR /app
COPY requirements.txt /app/requirements.txt
RUN pip install --no-cache-dir -r requirements.txt && python -m pip uninstall -y pip
COPY app.py /app/app.py
USER 10001:10001
EXPOSE 8080
CMD ["python", "/app/app.py"]
