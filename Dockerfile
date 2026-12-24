# code-runes as a remote MCP server: the hosted tools (check, explain,
# glyphs, guide, spec, from_order) over HTTP, with no file access.
# See docs/DUET.md.
#
# It listens on 0.0.0.0, so it refuses to start without a token.
#
#   docker build -t code-runes .
#   docker run -p 8080:8080 -e CODE_RUNES_HTTP_TOKEN=... code-runes
FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p code-runes

FROM debian:trixie-slim
COPY --from=build /src/target/release/code-runes /usr/local/bin/code-runes
COPY packs /opt/code-runes/packs
# Every domain pack in the repository; set CODE_RUNES_PACKS to serve fewer.
ENV CODE_RUNES_PACKS=/opt/code-runes/packs/assistant.json:/opt/code-runes/packs/swarm.json:/opt/code-runes/packs/travel.json:/opt/code-runes/packs/cafe.json:/opt/code-runes/packs/books.json:/opt/code-runes/packs/helpdesk.json:/opt/code-runes/packs/ops.json:/opt/code-runes/packs/sales.json:/opt/code-runes/packs/warehouse.json \
    PORT=8080
USER 65534:65534
EXPOSE 8080
CMD ["sh", "-c", "exec code-runes mcp --http 0.0.0.0:${PORT}"]
