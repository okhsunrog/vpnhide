"""Rebuild pinned ARM64 vendor kernels or run the existing KPM tests on them."""

import argparse
import os
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
BOARDS = ("camellian", "mt6785", "sm8350")
SOURCES = {
    "camellian": ("MiCode/Xiaomi_Kernel_OpenSource", "f4e416aea06c81f1e661d0524c0554f0538d11cb"),
    "mt6785": (
        "LineageOS/android_kernel_xiaomi_mt6785",
        "f97aad3ac38091d7e18adcdf822b0e5d3082a43a",
    ),
    "sm8350": (
        "OnePlusOSS/android_kernel_oneplus_sm8350",
        "21e927b4f4c13414a8bfc8d9b8ed20a1cdc2efa0",
    ),
    "sm8350-modules": (
        "OnePlusOSS/android_kernel_modules_and_devicetree_oneplus_sm8350",
        "4272b551d556300601d90087be7577dab65d0351",
    ),
}
TOOLCHAIN = "clang-r383902b1"
CLANG_REPO = "https://android.googlesource.com/platform/prebuilts/clang/host/linux-x86"
CLANG_REVISION = "7e2d7f3e8dba20760df041bf90ca5a15913631c8"


def export_kernel_tree(name: str, cache: Path, work: Path) -> Path:
    slug, revision = SOURCES[name]
    mirror = cache / "git" / name
    git = ["git", "--git-dir", mirror]
    if not mirror.exists():
        subprocess.run(["git", "init", "--bare", mirror], check=True)
    if subprocess.run([*git, "cat-file", "-e", revision], check=False).returncode:
        url = f"https://github.com/{slug}.git"
        subprocess.run([*git, "fetch", "--depth=1", "--no-tags", url, revision], check=True)
    # Always materialize from the pinned object. Reuse downloads, never edited source files.
    tree = work / name
    tree.mkdir()
    subprocess.run(
        [*git, "--work-tree", tree, "restore", "--worktree", f"--source={revision}", "--", "."],
        cwd=tree,
        check=True,
    )
    subprocess.run(
        ["patch", "-p1", "--batch", "--forward", "--fuzz=0", "-i", HERE / f"{name}.patch"],
        cwd=tree,
        check=True,
    )
    return tree


def oneplus_compiler(cache: Path) -> Path:
    # This Android toolchain repository includes many old compilers. Only fetch one.
    tree = cache / "git" / "llvm11"
    git = ["git", "-C", tree]
    if not tree.exists():
        subprocess.run(["git", "init", "-q", tree], check=True)
        subprocess.run([*git, "remote", "add", "origin", CLANG_REPO], check=True)
        subprocess.run([*git, "sparse-checkout", "set", "--cone", TOOLCHAIN], check=True)
    if subprocess.run([*git, "cat-file", "-e", CLANG_REVISION], check=False).returncode:
        subprocess.run(
            [
                *git,
                "fetch",
                "--filter=blob:none",
                "--depth=1",
                "--no-tags",
                "origin",
                CLANG_REVISION,
            ],
            check=True,
        )
    subprocess.run([*git, "checkout", "--detach", CLANG_REVISION], check=True)
    subprocess.run([*git, "diff", "--exit-code", "--stat", "HEAD", "--", TOOLCHAIN], check=True)
    return tree / TOOLCHAIN


def build(board: str, cache: Path, args: argparse.Namespace) -> None:
    with tempfile.TemporaryDirectory(prefix=f"build-{board}-", dir=cache) as tmp:
        work = Path(tmp)
        tree = export_kernel_tree(board, cache, work)
        out = work / "out"
        out.mkdir()
        mounts = {tree: "/src", HERE: "/recipes", HERE.parent / "qemu.config": "/qemu.config"}
        if board == "sm8350":
            modules = export_kernel_tree("sm8350-modules", cache, work)
            mounts[modules / "vendor"] = "/vendor"
            mounts[oneplus_compiler(cache)] = "/tc"
        command = [
            "docker",
            "run",
            "--rm",
            "--network=none",
            "--user",
            f"{os.getuid()}:{os.getgid()}",
        ]
        for src, dest in mounts.items():
            command.extend(["-v", f"{src}:{dest}:ro"])
        subprocess.run(
            [
                *command,
                "-v",
                f"{out}:/out",
                "-w",
                "/src",
                "--entrypoint",
                "/bin/bash",
                args.builder,
                "/recipes/compile.sh",
                board,
                str(args.jobs),
            ],
            check=True,
        )
        result = cache / board
        result.mkdir(exist_ok=True)
        (out / "kernel/.config").replace(result / ".config")
        (out / "kernel/arch/arm64/boot/Image").replace(result / "Image")
        print(result / "Image", flush=True)


def harness_env(cache: Path) -> dict[str, str]:
    # Rebuild from this checkout once, unless testing explicit artifacts.
    env = dict(os.environ, VPNHIDE_QEMU_CPU="cortex-a57")
    if not env.get("VPNHIDE_QEMU_ROOTFS") and not env.get("VPNHIDE_IPROUTE_BIN"):
        guest = cache / "guest"
        rootfs = guest / "alpine-iproute2.tar.gz"
        if not rootfs.is_file():
            subprocess.run(
                [
                    "docker",
                    "build",
                    "--platform",
                    "linux/arm64",
                    "--output",
                    f"type=local,dest={guest}",
                    HERE,
                ],
                check=True,
            )
        env["VPNHIDE_QEMU_ROOTFS"] = str(rootfs)
    if not env.get("VPNHIDE_KPM"):
        subprocess.run(["make", "-C", REPO / "kmod", "kpm"], check=True)
    if not env.get("VPNHIDE_QEMU_GUEST_BIN"):
        subprocess.run(
            [REPO / "tools/build-host-tooling", "aarch64-unknown-linux-musl"], check=True
        )
    if not env.get("VPNHIDE_NATIVE_FIXTURE_BIN"):
        subprocess.run([REPO / "scripts/build-native-fixture-oracle.sh"], check=True)
        env["VPNHIDE_NATIVE_FIXTURE_BIN"] = str(
            REPO / ".artifacts/qemu-native-probes/native-fixture-oracle"
        )
    for probe in ("GAI", "IFC", "BIND", "IOC"):
        env[f"VPNHIDE_{probe}_REQUIRED"] = "1"
    for other in ("NATIVE_UNIT_BIN", "CORE_PREFLIGHT", "PREFLIGHT_ONLY"):
        env.pop(f"VPNHIDE_QEMU_{other}", None)
    return env


def run_tests(boards: tuple[str, ...], cache: Path) -> None:
    for board in boards:
        if not (cache / board / "Image").is_file():
            raise SystemExit(f"Build {board} first (missing {cache / board / 'Image'})")
    env = harness_env(cache)
    evidence = Path(tempfile.mkdtemp(prefix="run-", dir=cache))
    print(f"QEMU reports: {evidence}", flush=True)
    command = [REPO / "tools/vpnhide-tooling", "qemu", "run", "--repo", REPO, "--backend", "kpm"]
    failed = []
    for board in boards:
        env["VPNHIDE_QEMU_IMAGE"] = str(cache / board / "Image")
        for mode in ("full", "twin"):
            env["VPNHIDE_QEMU_NATIVE_FIXTURE_MODE"] = "" if mode == "full" else mode
            case = f"{board}-{mode}"
            # The Rust executor owns the plan, assertions, comparison and verdict.
            result = subprocess.run(
                [*command, "--work-dir", evidence / case, board], env=env, cwd=REPO, check=False
            )
            if result.returncode:
                failed.append(case)
    if failed:
        raise SystemExit(f"Failed runs in {evidence}: {', '.join(failed)}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "test"))
    parser.add_argument("--board", choices=BOARDS, help="Default: all three, sequentially")
    parser.add_argument("--cache", type=Path, default=HERE.parent / ".cache/vendor")
    parser.add_argument("--builder", default="ghcr.io/okhsunrog/vpnhide/ci:latest")
    parser.add_argument("-j", "--jobs", type=int, default=6)
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    cache = args.cache.resolve()
    cache.mkdir(parents=True, exist_ok=True)
    boards = (args.board,) if args.board else BOARDS
    if args.action == "build":
        for board in boards:
            build(board, cache, args)
    else:
        run_tests(boards, cache)


if __name__ == "__main__":
    main()
