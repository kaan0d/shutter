FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM scratch
COPY --from=build /src/target/release/shutter-server /shutter-server
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/shutter-server"]
