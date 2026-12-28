"""Host-only tests for the opt-in bridge. No connected device is used."""

import subprocess
import unittest
from contextlib import ExitStack
from unittest.mock import patch

from server import DEFAULT_PACKAGE, BridgeClient, BridgeConfig


def reply(text, status=0):
    return subprocess.CompletedProcess([], status, stdout=text, stderr="")


class BridgeWakeTest(unittest.TestCase):
    def setUp(self):
        self.client = BridgeClient(BridgeConfig("adb", None, DEFAULT_PACKAGE, 27193, 27193))
        self.client.token = "test"
        patches = ExitStack()
        self.addCleanup(patches.close)
        self.adb = patches.enter_context(patch.object(self.client, "_adb_result"))
        self.http = patches.enter_context(patch("server.urllib.request.urlopen"))
        self.http.return_value.__enter__.return_value.read.return_value = b'{"ok":true}'

    def test_current_and_older_systems_only_query_the_freezer(self):
        for result in (reply("false\n"), reply("Unknown command", 1)):
            with self.subTest(status=result.returncode):
                self.adb.reset_mock()
                self.adb.return_value = result
                self.assertTrue(self.client.call("getState", {})["ok"])
                self.adb.assert_called_once_with(
                    "shell", "cmd", "activity", "isfrozen", DEFAULT_PACKAGE
                )

    def test_frozen_app_is_resumed_without_sticky_flags_or_ui(self):
        self.adb.side_effect = [reply("true\n"), reply(""), reply("false\n")]
        self.assertTrue(self.client.call("getState", {})["ok"])
        self.assertEqual(
            [c.args for c in self.adb.call_args_list],
            [
                ("shell", "cmd", "activity", op, DEFAULT_PACKAGE)
                for op in ("isfrozen", "unfreeze", "isfrozen")
            ],
        )
        self.http.assert_called_once()

    def test_uncertain_thaw_does_not_queue_a_write(self):
        for answer in (reply("true"), reply("false", 1), reply("")):
            self.adb.side_effect = [reply("true"), reply(""), answer]
            with self.assertRaisesRegex(RuntimeError, "No HTTP request"):
                self.client.call("setAppProtection", {})
        self.http.assert_not_called()

    def test_timeout_after_dispatch_never_replays_the_call(self):
        self.adb.return_value = reply("false")
        self.http.side_effect = TimeoutError
        with self.assertRaisesRegex(RuntimeError, "Check the current state"):
            self.client.call("setAppProtection", {})
        self.http.assert_called_once()
