FROM python:3.13-slim@sha256:8ecf205d1da0963036b80808e1d91b2a92c6eb305ecf9e663b5b4934e33d0f1f
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
RUN python -m pip uninstall -y pip
WORKDIR /app
COPY shop.py server.py /app/
USER 10001:10001
EXPOSE 5000
CMD ["python", "/app/server.py"]
