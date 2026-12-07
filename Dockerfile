# syntax=docker/dockerfile:1

# ---------- 构建阶段 ----------
# 用完整镜像而不是 slim：sqlx 的 libsqlite3-sys 需要 C 工具链，
# 而 `rust:*-slim` 不保证带 build-essential。
FROM rust:1-bookworm AS builder
WORKDIR /src

# 注意：本仓库目前**不提交 Cargo.lock**（见 .gitignore 里的说明），
# 所以镜像里的依赖版本由构建时的索引决定。生成并提交 lock 文件后，
# 这里可以改成 `cargo build --release --locked`。
COPY Cargo.toml rust-toolchain.toml ./
COPY backend ./backend
RUN cargo build --release --bin home_storage

# ---------- 运行阶段 ----------
FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# rustls 用系统根证书；同时以非 root 运行。
RUN useradd --system --uid 10001 --user-group --create-home home_storage \
    && mkdir -p /var/lib/home-storage \
    && chown -R home_storage:home_storage /var/lib/home-storage

COPY --from=builder /src/target/release/home_storage /usr/local/bin/home_storage

WORKDIR /app
USER home_storage
ENV HS_DATA_DIR=/var/lib/home-storage
VOLUME ["/var/lib/home-storage"]
EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/home_storage"]
