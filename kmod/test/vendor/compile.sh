#!/usr/bin/env bash
# Build inside the CI image. Only /out is writable on the host.
set -euo pipefail

export ARCH=arm64 CROSS_COMPILE=aarch64-linux-gnu- CLANG_TRIPLE=aarch64-linux-gnu-
export KBUILD_BUILD_USER=build KBUILD_BUILD_HOST=local KBUILD_BUILD_VERSION=1
export KBUILD_BUILD_TIMESTAMP='Thu Jan 1 00:00:00 UTC 2026'
export TMPDIR=/out/tmp HOME=/out
mkdir -p "$TMPDIR" /out/kernel
export PATH="/opt/aosp-clang/bin:$PATH"

board=$1
jobs=$2
config=gki_defconfig
flags=(-Wno-error)
opts=(CC=clang LD=ld.lld HOSTCC=gcc HOSTCXX=g++ LLVM_IAS=1 LLVM=1)
required=(KALLSYMS_ALL ARM64_SW_TTBR0_PAN TUN NET_NS IP_MULTIPLE_TABLES IPV6_MULTIPLE_TABLES)
case "$board" in
	camellian)
		export LOCALVERSION=-perf
		config=ranchu64_defconfig
		opts+=(AR=llvm-ar NM=llvm-nm OBJCOPY=llvm-objcopy OBJDUMP=llvm-objdump STRIP=llvm-strip)
		flags+=(-Wno-unused-but-set-variable -Wno-unused-but-set-parameter
			-Wno-error=enum-conversion -Wno-error=uninitialized -Wno-error=pointer-sign
			-Wno-error=incompatible-function-pointer-types)
		required+=(BRIDGE_NETFILTER CFI_CLANG NF_CONNTRACK)
		;;
	mt6785)
		required+=(IPV6_ROUTER_PREF IPV6_ROUTE_INFO)
		;;
	sm8350)
		export LOCALVERSION=-qgki
		export PATH="/tc/bin:$PATH"
		opts+=(TECHPACK=n)
		flags+=(-DOPLUS_FEATURE_SCHED_ASSIST)
		required+=(OPLUS_FEATURE_SCHED_ASSIST SCHED_WALT CFI_CLANG)
		;;
	*) exit 2 ;;
esac
build_kernel() {
	make -s O=/out/kernel ARCH=arm64 "${opts[@]}" CROSS_COMPILE="$CROSS_COMPILE" \
		CLANG_TRIPLE="$CLANG_TRIPLE" KCFLAGS="${flags[*]}" "$@"
}
merge_config() {
	(cd /out/kernel && /src/scripts/kconfig/merge_config.sh -m .config "$1")
	build_kernel olddefconfig
}
cd /src
clang --version
build_kernel "$config"
merge_config /qemu.config
merge_config "/recipes/$board.config"
for feature in "${required[@]}"; do
	if ! grep -Fxq "CONFIG_$feature=y" /out/kernel/.config; then
		echo "$board build is missing CONFIG_$feature" >&2
		exit 1
	fi
done
build_kernel -j"$jobs" Image
