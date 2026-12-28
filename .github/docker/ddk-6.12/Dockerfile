# Both 4 KiB profiles use Android's r536225 compiler. Build symbol versions
# with the kernel. Enabling stable DWARF only for the module is too late.
ARG KMI=android16-6.12
FROM ghcr.io/ylarod/ddk-min:android16-6.12-20260313@sha256:4dd088dc94b391c926cf09215e0a5958f3dfe7d8eeed3616f9041224f85b1d1a AS base

# Generation 6 is already in the base. The newer tree is pinned to Google's
# android16-6.12-2026-12_r9. No VPN Hide sources or credentials enter this stage.
FROM base AS android16-6.12
FROM base AS android16-6.12-kg7
WORKDIR /opt/ddk/src/android16-6.12-kg7
RUN set -eu; \
    rev=d6ecb37274de13b75b7504ca0a986932704bafef; \
    git init -q; \
    git fetch --no-tags --depth=1 https://android.googlesource.com/kernel/common "$rev"; \
    git checkout -q --detach FETCH_HEAD; \
    test "$(git rev-parse HEAD)" = "$rev"; \
    rm -rf .git

FROM ${KMI} AS source
FROM source AS kernel
ARG KMI
ENV ARCH=arm64 LLVM=1 LLVM_IAS=1 KBUILD_GENDWARFKSYMS_STABLE=1
ENV KBUILD_BUILD_USER=builder KBUILD_BUILD_HOST=linux KBUILD_BUILD_TIMESTAMP="2026-03-13 00:00:00 UTC"
WORKDIR /opt/ddk/src/${KMI}
# The C-only DDK needs basic modversions and the same CFI integer
# normalization that Android normally selects through CONFIG_RUST.
RUN --network=none set -eu; \
    mkdir /build; \
    case "$KMI" in \
        android16-6.12) cp /opt/ddk/kdir/$KMI/.config /build/.config; generation=6; crc=0x797f2b3e ;; \
        android16-6.12-kg7) make O=/build gki_defconfig; generation=7; crc=0x81dc4d9e ;; \
        *) exit 1 ;; \
    esac; \
    grep -qx "KMI_GENERATION=$generation" build.config.constants; \
    scripts/config --file /build/.config -d RUST -d EXTENDED_MODVERSIONS -e CFI_ICALL_NORMALIZE_INTEGERS; \
    make O=/build olddefconfig; \
    for key in ARM64_4K_PAGES GENDWARFKSYMS BASIC_MODVERSIONS CFI_CLANG CFI_ICALL_NORMALIZE_INTEGERS; do \
        grep -qx "CONFIG_${key}=y" /build/.config; \
    done; \
    grep -qx '# CONFIG_CFI_PERMISSIVE is not set' /build/.config; \
    jobs=$(nproc); if [ "$jobs" -gt 9 ]; then jobs=9; fi; \
    make O=/build -j"$jobs" vmlinux modules; \
    rm -f /build/certs/signing_key.pem; \
    grep -Eq "^${crc}[[:space:]]+module_layout[[:space:]]+vmlinux[[:space:]]" /build/Module.symvers

# Export one coherent external-module tree. Never copy the generated kernel
# signing key, the build workspace or the original DDK's symbol tables.
WORKDIR /build
RUN mkdir /export && \
    cp -a --parents .config Makefile source include scripts arch/arm64/include \
        tools/bpf/resolve_btfids/resolve_btfids System.map vmlinux \
        Module.symvers vmlinux.symvers modules.builtin modules.builtin.modinfo \
        modules.order /export/

FROM source
ARG KMI
RUN rm -rf /opt/ddk/kdir/android16-6.12
COPY --from=kernel /export/ /opt/ddk/kdir/${KMI}/
ENV KDIR=/opt/ddk/kdir/${KMI} KERNEL_SRC=/opt/ddk/kdir/${KMI} KBUILD_GENDWARFKSYMS_STABLE=1
