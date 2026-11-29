FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS web-build
WORKDIR /build
RUN apt-get update \
    && apt-get install -y --no-install-recommends nodejs npm \
    && rm -rf /var/lib/apt/lists/*
COPY tests/ui/package.json tests/ui/package-lock.json ./tests/ui/
RUN npm ci --prefix tests/ui --ignore-scripts --omit=optional
COPY crates/server/web ./crates/server/web
COPY scripts/export-web.mjs ./scripts/
RUN node scripts/export-web.mjs web-export

FROM nginx:1.30.8@sha256:755983e0e0e568e4c86297cc91485d7a6f9fb73e42d8a19cdba3eac9e8b8cfc9 AS nginx
COPY deploy/nginx.conf /etc/nginx/nginx.conf
COPY --from=web-build /build/web-export /usr/share/justobox/web
USER 10001:10001
ENTRYPOINT ["nginx", "-g", "daemon off;"]

FROM rust:bookworm@sha256:c38b1b917cb749e50aea7dd6e87f6e315d62a4bc84e38d63f5eb8b1908db1b9a AS rust-dependencies
WORKDIR /build
RUN rustup component add clippy
ENV CARGO_INCREMENTAL=0
COPY Cargo.toml Cargo.lock ./
COPY crates/server/Cargo.toml ./crates/server/
# Compile locked dependencies before source changes can invalidate this layer.
RUN mkdir -p crates/server/src \
    && printf 'fn main() {}\n' > crates/server/src/main.rs \
    && cargo build --locked --bin justobox-server \
    && cargo build --locked --release --bin justobox-server \
    && cargo clean -p justobox-server \
    && cargo clean --release -p justobox-server \
    && rm crates/server/src/main.rs

FROM rust-dependencies AS build
COPY clippy.toml ./
COPY crates ./crates
COPY migrations ./migrations
COPY ansible/roles/postgres/files/bootstrap.sql ./ansible/roles/postgres/files/
RUN cargo clippy --locked --all-targets -- -D warnings
RUN cargo test --locked && cargo build --locked --release
RUN cargo build --locked --bin justobox-server
COPY scripts/review_dependencies.py ./scripts/
RUN python3 scripts/review_dependencies.py

FROM web-build AS http-check
COPY --from=build /build/target/debug/justobox-server ./target/debug/
COPY --from=build /build/target/release/justobox-server ./target/release/
COPY tests/ui/http.mjs ./tests/ui/
RUN node tests/ui/http.mjs

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=http-check /build/target/release/justobox-server /usr/local/bin/justobox-server
COPY --from=build /build/target/third-party /usr/share/justobox/third-party
COPY --from=web-build /build/web-export /usr/share/justobox/web
ENV JUSTOBOX_WEB_DIR=/usr/share/justobox/web
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/justobox-server"]
