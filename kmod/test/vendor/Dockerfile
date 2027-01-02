# The guest must have iproute2 before it boots. A package mirror outage during
# one of the twelve boots would otherwise look like a kernel regression.
ARG ALPINE=alpine:3.21.2@sha256:56fa17d2a7e7f168a043a2712e63aed1f8543aeafdcee47c58dcffe38ed51099
FROM ${ALPINE} AS arm64
FROM --platform=$BUILDPLATFORM ${ALPINE} AS prepare
COPY --from=arm64 / /guest/
RUN echo https://dl-cdn.alpinelinux.org/alpine/v3.21/main >/guest/etc/apk/repositories && \
    apk --root /guest --arch aarch64 --no-scripts --no-cache add iproute2 && \
    tar -czf /alpine-iproute2.tar.gz -C /guest .
FROM scratch
COPY --from=prepare /alpine-iproute2.tar.gz /
