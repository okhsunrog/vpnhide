"""Run the update generator and real producer packaging with compilers stubbed."""

import contextlib
import importlib.util
import io
import os
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

REPO = Path(__file__).resolve().parent.parent


def load(relative: str):
    spec = importlib.util.spec_from_file_location(relative.replace("/", "_"), REPO / relative)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class UpdateDistributionTests(unittest.TestCase):
    def test_core_passes_one_stamp_to_cargo_module_and_provenance(self):
        module = load("core/build.py")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            script = root / "core/build.py"
            source = script.parent / "module"
            source.mkdir(parents=True)
            (source / "module.prop").write_text("id=vpnhide_core\nversion=v1.0.0\n")
            for triple, _ in module.ABIS.values():
                binary = root / "target" / triple / "release/vpnhide-core"
                binary.parent.mkdir(parents=True)
                binary.write_bytes(b"fixture")
            with (
                patch.object(module, "__file__", str(script)),
                patch.object(module, "detect_android_ndk", return_value=directory),
                patch.dict(
                    os.environ,
                    {
                        "VPNHIDE_BUILD_VERSION": "v2.0.2",
                        "CARGO_TARGET_DIR": str(root / "target"),
                        "UPDATE_JSON_URL": "",
                    },
                ),
                patch.object(module.subprocess, "run") as run,
                patch.object(module, "stamp") as stamp,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                for feed in ("", "https://example.invalid/update-core.json"):
                    os.environ["UPDATE_JSON_URL"] = feed
                    self.assertEqual(module.main(), 0)
                    self.assertEqual(run.call_args.kwargs["env"]["VPNHIDE_BUILD_VERSION"], "2.0.2")
                    stamp.assert_called_with(
                        root / "core/target/module-staging", root, "core", "2.0.2"
                    )
                    with zipfile.ZipFile(root / "core/target/vpnhide-core.zip") as archive:
                        props = archive.read("module.prop").decode().splitlines()
                        self.assertIn("version=v2.0.2", props)
                        self.assertEqual(
                            [line for line in props if line.startswith("updateJson=")],
                            [f"updateJson={feed}"] if feed else [],
                        )

    def test_dwarf_profiles_use_separate_derived_images_locally_and_in_ci(self):
        module = load("kmod/build.py")
        with (
            patch.dict(os.environ, {"VPNHIDE_DDK_6_12_IMAGE": ""}),
            patch.object(module.subprocess, "run") as run,
        ):
            context = REPO / ".github/docker/ddk-6.12"
            self.assertTrue((context / "Dockerfile").is_file())
            for kmi, network in (("android16-6.12", "none"), ("android16-6.12-kg7", "default")):
                local = module.container_image("docker", REPO, kmi)
                self.assertEqual(local, f"vpnhide-ddk:{kmi}")
                run.assert_called_once_with(
                    [
                        "docker",
                        "build",
                        f"--network={network}",
                        "--build-arg",
                        f"KMI={kmi}",
                        "--tag",
                        local,
                        str(context),
                    ],
                    check=True,
                )
                run.reset_mock()
            os.environ["VPNHIDE_DDK_6_12_IMAGE"] = "prepared-by-buildx"
            self.assertEqual(
                module.container_image("docker", REPO, "android16-6.12"), "prepared-by-buildx"
            )
            self.assertEqual(
                module.container_image("docker", REPO, "android15-6.6"),
                f"ghcr.io/ylarod/ddk-min:android15-6.6-{module.DDK_IMAGE_TAG}",
            )
            run.assert_not_called()

    def test_container_build_pins_the_requested_tree_even_with_a_prebuilt_image(self):
        module = load("kmod/build.py")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            env = {"VPNHIDE_DDK_6_12_IMAGE": "prepared", "VPNHIDE_TOOLING": __file__}
            with (
                patch.dict(os.environ, env),
                patch.object(module, "get_build_version", return_value="2.0.0"),
                patch.object(module.subprocess, "run") as run,
                contextlib.redirect_stdout(io.StringIO()),
            ):
                module.container_build_one("docker", False, root, "android16-6.12-kg7")
                argv = run.call_args.args[0]
                self.assertEqual(argv[argv.index("--kdir") + 1], "/opt/ddk/kdir/android16-6.12-kg7")

    def test_internal_backend_producers_remove_retired_update_feeds(self):
        for relative in ("kmod/build.py", "kmod/kpm/build.py", "zygisk/build.py"):
            with self.subTest(producer=relative), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                module = load(relative)
                script = root / relative
                source = script.parent
                (source / "module").mkdir(parents=True)
                (source / "module/module.prop").write_text(
                    "id=fixture\nversion=v1.0.0\nupdateJson=https://example.invalid/retired.json\n"
                )
                destination = root / "input.zip"
                cwd = Path.cwd()
                try:
                    with contextlib.ExitStack() as stack:
                        stack.enter_context(patch.object(module, "__file__", str(script)))
                        stack.enter_context(
                            patch.object(module, "get_build_version", return_value="2.0.0")
                        )
                        run = stack.enter_context(patch.object(module.subprocess, "run"))
                        stack.enter_context(patch.object(module, "stamp"))
                        stack.enter_context(
                            patch.dict(
                                os.environ,
                                {"UPDATE_JSON_URL": "https://example.invalid/retired.json"},
                            )
                        )
                        stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                        if relative == "kmod/build.py":
                            (source / "Module.symvers").touch()
                            (source / "vpnhide_kmod.o").touch()

                            def build(command, *, source=source, **_):
                                if command[0] == "make":
                                    self.assertFalse((source / "Module.symvers").exists())
                                    self.assertFalse((source / "vpnhide_kmod.o").exists())
                                    (source / "vpnhide_kmod.ko").write_bytes(b"compiler fixture")

                            run.side_effect = build
                            result = module.native_build_one(
                                source, "android14-6.1", "fixture-kdir", None, destination
                            )
                        elif relative == "kmod/kpm/build.py":
                            (source.parent / "vpnhide.kpm").write_bytes(b"compiler fixture")
                            stack.enter_context(
                                patch("sys.argv", [str(script), "--out", str(destination)])
                            )
                            result = module.main()
                        else:
                            stack.enter_context(
                                patch.object(module, "detect_android_ndk", return_value=str(root))
                            )
                            for abi in ("aarch64-linux-android", "armv7-linux-androideabi"):
                                native = source / "target" / abi / "release/libvpnhide_zygisk.so"
                                native.parent.mkdir(parents=True)
                                native.write_bytes(b"compiler fixture")
                            result = module.main()
                            destination = source / "target/vpnhide-zygisk.zip"
                        self.assertEqual(result, 0)
                        with zipfile.ZipFile(destination) as archive:
                            properties = archive.read("module.prop").decode().splitlines()
                        self.assertIn("version=v2.0.0", properties)
                        self.assertFalse(any(line.startswith("updateJson=") for line in properties))
                finally:
                    os.chdir(cwd)


if __name__ == "__main__":
    unittest.main()
