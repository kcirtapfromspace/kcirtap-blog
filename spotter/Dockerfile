FROM rust:1.99-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo test --release --locked && cargo build --release --locked

FROM scratch
COPY --from=build /src/target/release/spotter /spotter
USER 65532:65532
ENTRYPOINT ["/spotter"]
