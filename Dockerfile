FROM mwaeckerlin/very-base AS tools
RUN $PKG_INSTALL rust cargo rust-wasm gcc g++ musl-dev pkgconf
WORKDIR /app
RUN $ALLOW_BUILD /app
USER coder
RUN test "$(id -u coder)" = 101 && test "$(id -g coder)" = 1001
ENV CARGO_BUILD_JOBS=2

FROM tools AS lockfile
COPY --chown=coder:coder Cargo.toml ./
COPY --chown=coder:coder vendor vendor
COPY --chown=coder:coder crates crates
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 cargo generate-lockfile

FROM scratch AS lock
COPY --from=lockfile /app/Cargo.lock /Cargo.lock

# Docker can hand a cached copy of the sources with older times to a RUN, while the target
# cache already holds a newer build of other sources; every build step therefore touches the
# sources first, so cargo never takes a stale artefact for a current one.
FROM tools AS build
COPY --chown=coder:coder Cargo.lock ./
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 WBG="$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' Cargo.lock)" && test -n "$WBG" && cargo install wasm-bindgen-cli --version "$WBG" --locked --root /home/coder/tools
COPY --chown=coder:coder Cargo.toml ./
COPY --chown=coder:coder vendor vendor
COPY --chown=coder:coder crates crates
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 --mount=type=cache,target=/app/target,uid=101,gid=1001 find crates -type f -exec touch {} + && cargo build --locked --release -p frontend --target wasm32-unknown-unknown && /home/coder/tools/bin/wasm-bindgen --target web --no-typescript --out-dir crates/server/web/pkg target/wasm32-unknown-unknown/release/frontend.wasm
RUN cp crates/frontend/static/* crates/server/web/
# the stylesheet of ui-kit comes from the same checkout of meiertobler-ui that Cargo.lock names
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 KIT="$(cargo metadata --locked --format-version 1 | sed -n 's|.*"manifest_path":"\([^"]*/ui-kit/Cargo.toml\)".*|\1|p')" && test -n "$KIT" && cp "$(dirname "$KIT")/ui-kit.css" crates/server/web/ui-kit.css
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 --mount=type=cache,target=/app/target,uid=101,gid=1001 find crates -type f -exec touch {} + && TARGET="$(rustc -vV | sed -n 's/host: //p')" && RUSTFLAGS="-C target-feature=+crt-static" cargo build --locked --release --target "$TARGET" -p vistapool-ui -p vistapool-fake && cp "target/$TARGET/release/vistapool-ui" "target/$TARGET/release/vistapool-fake" /app/

FROM tools AS test
COPY --chown=coder:coder Cargo.toml Cargo.lock ./
COPY --chown=coder:coder vendor vendor
COPY --chown=coder:coder crates crates
COPY --chown=coder:coder tests/fixtures/status-page.html fixtures/status-page.html
ENV FIXTURES_DIR=/app/fixtures
RUN mkdir -p crates/server/web && cp crates/frontend/static/* crates/server/web/
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 KIT="$(cargo metadata --locked --format-version 1 | sed -n 's|.*"manifest_path":"\([^"]*/ui-kit/Cargo.toml\)".*|\1|p')" && test -n "$KIT" && cp "$(dirname "$KIT")/ui-kit.css" crates/server/web/ui-kit.css
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 --mount=type=cache,target=/app/target,uid=101,gid=1001 find crates -type f -exec touch {} + && cargo check --locked -p frontend --target wasm32-unknown-unknown
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 --mount=type=cache,target=/app/target,uid=101,gid=1001 find crates -type f -exec touch {} + && cargo test --locked --no-fail-fast -p readings -p i18n -p frontend -p vistapool-fake; first=$?; cargo test --locked --no-fail-fast -p vistapool-ui --lib --bins --test listener; second=$?; cargo test --locked -p vistapool-ui --test store --no-run; third=$?; test "$first" = 0 && test "$second" = 0 && test "$third" = 0

FROM build AS store-build
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 --mount=type=cache,target=/app/target,uid=101,gid=1001 find crates -type f -exec touch {} + && TARGET="$(rustc -vV | sed -n 's/host: //p')" && RUSTFLAGS="-C target-feature=+crt-static" cargo test --locked --no-run --target "$TARGET" -p vistapool-ui --test store --message-format=json > /app/store-build.json && cp "$(sed -n 's/.*"executable":"\([^"]*\/store-[^"]*\)".*/\1/p' /app/store-build.json | tail -n 1)" /app/store-tests

FROM tools AS audit
COPY --chown=coder:coder Cargo.lock ./
RUN --mount=type=cache,target=/home/coder/.cargo/registry,uid=101,gid=1001 --mount=type=cache,target=/home/coder/.cargo/git,uid=101,gid=1001 cargo install cargo-audit --locked --root /home/coder/tools
ARG AUDIT_RUN=unset
RUN echo "audit run $AUDIT_RUN" && /home/coder/tools/bin/cargo-audit audit --deny warnings --file Cargo.lock

FROM mwaeckerlin/scratch AS store-tests
ENV CONTAINERNAME="vistapool-ui-store-tests"
COPY --from=store-build /app/store-tests /usr/bin/store-tests
ENTRYPOINT ["/usr/bin/store-tests", "--test-threads=1"]

FROM mwaeckerlin/scratch AS fake
ENV CONTAINERNAME="vistapool-fake"
COPY tests/fixtures/status-page.html /fixtures/status-page.html
COPY --from=build /app/vistapool-fake /usr/bin/vistapool-fake
EXPOSE 8080 8081
ENTRYPOINT ["/usr/bin/vistapool-fake"]

FROM mwaeckerlin/scratch
ENV CONTAINERNAME="vistapool-ui" RUST_LOG="info"
# 8080 serves the interface, 8619 the metrics where METRICS_PORT sets it
EXPOSE 8080 8619
COPY --from=build /app/vistapool-ui /usr/bin/vistapool-ui
ENTRYPOINT ["/usr/bin/vistapool-ui"]
