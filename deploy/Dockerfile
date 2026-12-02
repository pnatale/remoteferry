# RemoteFerry rendezvous server
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release -p rf-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd --system --home /data rf && mkdir -p /data && chown rf /data
COPY --from=build /src/target/release/rf-server /usr/local/bin/rf-server
USER rf
WORKDIR /data
ENV RF_LISTEN=0.0.0.0:21118 RF_DB=/data/remoteferry.db RF_TRUST_PROXY=1
EXPOSE 21118
CMD ["rf-server"]
