"""Regression controls for the manual Unix probe. Run with Python's unittest runner."""
from pathlib import Path
import runpy
import socket
import subprocess
import tempfile
import threading
import unittest
from unittest.mock import patch

PROBE = runpy.run_path(str(Path(__file__).with_name("probe_owner_socket.py")))


class OwnerSocketProbeTests(unittest.TestCase):
    def test_fragmented_success_leaves_the_entire_response_unread(self):
        reader, writer = socket.socketpair()
        with reader, writer:
            prefix = b"HTTP/1.1 2"
            rest = b"00 OK\r\nContent-Length: 3\r\n\r\nack"
            writer.sendall(prefix)
            sender = threading.Timer(0.05, writer.sendall, args=(rest,))
            sender.start()
            try:
                PROBE["verify_unread_success"](reader)
            finally:
                sender.join()
            writer.shutdown(socket.SHUT_WR)
            with reader.makefile("rb") as incoming:
                self.assertEqual(incoming.read(), prefix + rest)

    def test_conflicting_recovery_response_fails(self):
        reader, writer = socket.socketpair()
        with reader, writer:
            writer.sendall(b"HTTP/1.1 409 Conflict\r\n\r\n")
            with self.assertRaisesRegex(RuntimeError, "HTTP 200"):
                PROBE["verify_unread_success"](reader)

    def test_failed_startup_validation_stops_daemon_and_preserves_first_failure(self):
        for stop_fails in (False, True):
            with self.subTest(stop_fails=stop_fails), tempfile.TemporaryDirectory() as temp:
                actions = []

                def daemon(command, **kwargs):
                    actions.append(command[-1])
                    if command[-1] == "stop" and stop_fails:
                        raise subprocess.CalledProcessError(1, command)

                with patch.object(subprocess, "run", side_effect=daemon):
                    with self.assertRaises(FileNotFoundError) as failure:
                        PROBE["probe"](Path(temp), "fixture-routing")
                self.assertEqual(actions, ["start", "stop"])
                self.assertEqual(isinstance(failure.exception.__cause__, subprocess.CalledProcessError), stop_fails)


if __name__ == "__main__":
    unittest.main()
