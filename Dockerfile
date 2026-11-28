FROM rust:bookworm@sha256:c38b1b917cb749e50aea7dd6e87f6e315d62a4bc84e38d63f5eb8b1908db1b9a AS build
WORKDIR /build
RUN rustup component add clippy
# Node.js is a build-time tool for the web asset export; it stays out of the
# deployed image.
RUN apt-get update \
    && apt-get install -y --no-install-recommends nodejs npm \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY clippy.toml ./
COPY crates ./crates
COPY migrations ./migrations
COPY tests/ui/package.json tests/ui/package-lock.json tests/ui/http.mjs ./tests/ui/
COPY scripts/export-web.mjs ./scripts/
COPY ansible/roles/postgres/files/bootstrap.sql ./ansible/roles/postgres/files/
RUN npm ci --prefix tests/ui --ignore-scripts --omit=optional
RUN node scripts/export-web.mjs web-export
RUN cargo clippy --locked --all-targets -- -D warnings
RUN cargo test --locked && cargo build --locked --release
RUN cargo build --locked --bin justobox-server && node tests/ui/http.mjs
COPY scripts/review_dependencies.py ./scripts/
RUN python3 scripts/review_dependencies.py

# Reuse the reviewed OS rather than adding another base image to the inventory.
FROM postgres:18@sha256:78481659c47e862334611ccdaf7c369c986b3046da9857112f3b309114a65fb4
COPY --from=build /build/target/release/justobox-server /usr/local/bin/justobox-server
COPY --from=build /build/target/third-party /usr/share/justobox/third-party
COPY --from=build /build/web-export /usr/share/justobox/web
ENV JUSTOBOX_WEB_DIR=/usr/share/justobox/web
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/justobox-server"]
