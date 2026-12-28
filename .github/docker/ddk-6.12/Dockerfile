# Same source and compiler as the original 6.12 DDK. Android sets stable
# DWARF versioning in kernel/build/_setup_env.sh before building the kernel.
# Enabling it only for the external module leaves the old CRCs in place.
FROM ghcr.io/ylarod/ddk-min:android16-6.12-20260313@sha256:4dd088dc94b391c926cf09215e0a5958f3dfe7d8eeed3616f9041224f85b1d1a AS base

FROM base AS kernel
ENV ARCH=arm64 LLVM=1 LLVM_IAS=1 KBUILD_GENDWARFKSYMS_STABLE=1
ENV KBUILD_BUILD_USER=builder KBUILD_BUILD_HOST=linux KBUILD_BUILD_TIMESTAMP="2026-03-13 00:00:00 UTC"
WORKDIR /opt/ddk/src/android16-6.12
# Check the generated table against Google GKI android16-6.12-2026-06_r1
# (build 15650775, KMI generation 6). The upstream table has 0xe143d454.
RUN set -eu; \
    mkdir /build; \
    cp /opt/ddk/kdir/android16-6.12/.config /build/.config; \
    make O=/build olddefconfig; \
    grep -qx CONFIG_GENDWARFKSYMS=y /build/.config; \
    jobs=$(nproc); if [ "$jobs" -gt 9 ]; then jobs=9; fi; \
    make O=/build -j"$jobs" vmlinux modules; \
    rm -f /build/certs/signing_key.pem; \
    grep -Eq '^0x797f2b3e[[:space:]]+module_layout[[:space:]]+vmlinux[[:space:]]' /build/Module.symvers

# Export one coherent external-module tree. Never copy the generated kernel
# signing key, the build workspace or the original DDK's symbol tables.
WORKDIR /build
RUN mkdir /export && \
    cp -a --parents .config Makefile source include scripts arch/arm64/include \
        tools/bpf/resolve_btfids/resolve_btfids System.map vmlinux \
        Module.symvers vmlinux.symvers modules.builtin modules.builtin.modinfo \
        modules.order /export/

FROM base
RUN rm -rf /opt/ddk/kdir/android16-6.12
COPY --from=kernel /export/ /opt/ddk/kdir/android16-6.12/
ENV KBUILD_GENDWARFKSYMS_STABLE=1
