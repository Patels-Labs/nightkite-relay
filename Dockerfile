# nightkite-relay in a container: build it, then run it alone as an unprivileged user.
#   docker build -t nightkite-relay .
#   docker run -d --name nightkite-relay --restart unless-stopped -p 7348:7348/udp \
#     --log-opt max-size=10m --log-opt max-file=3 --env-file relay.env nightkite-relay
FROM rust:1-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:stable-slim
RUN useradd --system --uid 10001 --no-create-home relay
COPY --from=build /src/target/release/nightkite-relay /usr/local/bin/nightkite-relay
USER relay
EXPOSE 7348/udp
ENTRYPOINT ["nightkite-relay"]
