# The ClickHouse of SigNoz: the official image, and the one program that
# SigNoz adds to it. ClickHouse starts the program to work out p50, p95 and
# p99 of a histogram. The install of SigNoz downloads it at each first start
# and checks nothing; this build downloads it once and checks what it got.
#
# The compose files of the demo and of the observe bundle build it:
#   docker build -t tumult-signoz-clickhouse docker/signoz

FROM clickhouse/clickhouse-server:26.12.4.14@sha256:688aeb9c9b5dac5d032a058a9f523cf71ecc2029e02ec029644fd472c477d977 AS server

FROM server AS program-amd64
ADD --checksum=sha256:33997073eb6d82b7be4f27f9fc8ec9e28a395e0f20674d5d54bb2fa28a75488d https://github.com/SigNoz/signoz/releases/download/histogram-quantile%2Fv0.0.1/histogram-quantile_linux_amd64.tar.gz /tmp/program.tar.gz

FROM server AS program-arm64
ADD --checksum=sha256:e5605ebffa82a450ebbcdf6cf19dad546e1e40d52dbf3e03cfd2d2d5b7394211 https://github.com/SigNoz/signoz/releases/download/histogram-quantile%2Fv0.0.1/histogram-quantile_linux_arm64.tar.gz /tmp/program.tar.gz

# The build sets TARGETARCH: the processor the image is for.
FROM program-${TARGETARCH} AS program
RUN mkdir -p /opt/signoz/user_scripts \
    && tar -xzf /tmp/program.tar.gz -C /opt/signoz/user_scripts histogram-quantile \
    && mv /opt/signoz/user_scripts/histogram-quantile /opt/signoz/user_scripts/histogramQuantile \
    && chown -R root:root /opt/signoz && chmod 0755 /opt/signoz/user_scripts/histogramQuantile

FROM server
COPY --from=program /opt/signoz /opt/signoz
# The user clickhouse of the image. The entry point of the image starts as
# root to change owners; the server alone needs no such right.
USER 101:101
ENTRYPOINT ["clickhouse-server", "--config-file=/etc/clickhouse-server/signoz.yaml"]
