# loom-relay in a container: build it, then run it alone as an unprivileged user.
#   docker build -t loom-relay .
#   docker run -d --name loom-relay --restart unless-stopped -p 7348:7348/udp \
#     --log-opt max-size=10m --log-opt max-file=3 --env-file relay.env loom-relay
FROM rust:1-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:stable-slim
RUN useradd --system --uid 10001 --no-create-home relay
COPY --from=build /src/target/release/loom-relay /usr/local/bin/loom-relay
USER relay
ENV LOOM_RELAY_ADDR=0.0.0.0:7348
EXPOSE 7348/udp
ENTRYPOINT ["loom-relay"]
