# Update-Agent RMM – Gerüst der geplanten Serverversion. NOCH NICHT BENUTZBAR.
# Bauen (aus dem Repo-Ordner):  docker build -t update-agent-rmm server-rmm
# Starten:                      docker run --rm -p 8080:8080 update-agent-rmm
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo test --release --locked && cargo build --release --locked

# Kleines Abbild ohne Shell und Paketverwaltung, läuft nicht als root.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/update-agent-rmm /usr/local/bin/update-agent-rmm
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --retries=3 CMD ["/usr/local/bin/update-agent-rmm", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/update-agent-rmm"]
