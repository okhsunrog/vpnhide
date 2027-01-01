# CI image for vpnhide.
#
# Bakes in everything needed for all three modules:
#   - Rust + NDK + cargo-ndk (zygisk)
#   - JDK 21 (lsposed, test-app)
#   - Google AOSP clang + cross-compile tools (kmod)
#
# Rebuilt by ci-image.yml when this Dockerfile changes (and monthly).

FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && \
    apt-get install -y --no-install-recommends \
        ca-certificates curl unzip zip xz-utils \
        build-essential pkg-config \
        cmake ninja-build \
        openjdk-21-jdk-headless \
        bc kmod cpio flex bison libssl-dev libelf-dev \
        binutils-aarch64-linux-gnu \
        clang-format \
        shellcheck \
        git && \
    rm -rf /var/lib/apt/lists/*

# ── ktlint (for lsposed / test-app Kotlin) ──────────────────────────
ENV KTLINT_VERSION=2.0.0
RUN curl -fsSL -o /usr/local/bin/ktlint \
        "https://github.com/pinterest/ktlint/releases/download/${KTLINT_VERSION}/ktlint" && \
    chmod +x /usr/local/bin/ktlint

# ── Android SDK (for lsposed) ────────────────────────────────────────
ENV ANDROID_HOME=/opt/android-sdk
ENV PATH="${ANDROID_HOME}/cmdline-tools/latest/bin:${ANDROID_HOME}/platform-tools:${PATH}"

RUN mkdir -p "${ANDROID_HOME}/cmdline-tools" && \
    curl -fsSL -o /tmp/cmdline-tools.zip \
        "https://dl.google.com/android/repository/commandlinetools-linux-17093898_latest.zip" && \
    unzip -q /tmp/cmdline-tools.zip -d /tmp/cmdline-tools && \
    mv /tmp/cmdline-tools/cmdline-tools "${ANDROID_HOME}/cmdline-tools/latest" && \
    rm -rf /tmp/cmdline-tools.zip /tmp/cmdline-tools && \
    yes | sdkmanager --licenses > /dev/null 2>&1 && \
    sdkmanager "platform-tools" "platforms;android-37.2" "build-tools;37.0.0" && \
    chmod -R a+rx "${ANDROID_HOME}"

# ── Rust toolchain (for zygisk) ──────────────────────────────────────
# Pin both rustc and cargo-ndk versions so monthly image rebuilds don't
# silently drift. Bump together with local toolchain when needed; CI
# stays reproducible against an exact version.
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH \
    RUST_VERSION=1.101.0 \
    CARGO_NDK_VERSION=4.1.2

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
        sh -s -- -y --default-toolchain "${RUST_VERSION}" --profile minimal --no-modify-path && \
    rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android && \
    rustup component add rustfmt clippy && \
    cargo install cargo-ndk --version "${CARGO_NDK_VERSION}" --locked && \
    chmod -R a+w /usr/local/rustup /usr/local/cargo

# ── Android NDK (for zygisk) ─────────────────────────────────────────
# The static bionic probes must also run on the 4.4 and 4.9 QEMU kernels.
# With r30 they abort in arc4random before main on MADV_WIPEONFORK.
ENV ANDROID_NDK_VERSION=r29
ENV ANDROID_NDK_HOME=/opt/android-ndk
# cargo-ndk (invoked by the buildAppNative Gradle task) reads ANDROID_NDK_HOME;
# set ANDROID_NDK_ROOT too for any tool that looks it up instead.
ENV ANDROID_NDK_ROOT=/opt/android-ndk

RUN curl -fsSL -o /tmp/ndk.zip \
        "https://dl.google.com/android/repository/android-ndk-${ANDROID_NDK_VERSION}-linux.zip" && \
    unzip -q /tmp/ndk.zip -d /opt && \
    mv "/opt/android-ndk-${ANDROID_NDK_VERSION}" "${ANDROID_NDK_HOME}" && \
    rm /tmp/ndk.zip && \
    chmod -R a+rx "${ANDROID_NDK_HOME}"

# ── Google AOSP clang (for kmod) ─────────────────────────────────────
# Same toolchain that built the Pixel GKI kernel — avoids ABI mismatches
# that cause bootloops with distro clang.
ENV AOSP_CLANG_VERSION=clang-r487747c
ENV AOSP_CLANG_DIR=/opt/aosp-clang

RUN git clone --depth=1 --filter=blob:none --sparse \
        -b android-gs-shusky-6.1-android16 \
        https://android.googlesource.com/platform/prebuilts/clang/host/linux-x86 \
        /tmp/clang-repo && \
    cd /tmp/clang-repo && \
    git sparse-checkout set ${AOSP_CLANG_VERSION} && \
    mv ${AOSP_CLANG_VERSION} ${AOSP_CLANG_DIR} && \
    rm -rf /tmp/clang-repo && \
    chmod -R a+rx ${AOSP_CLANG_DIR}
