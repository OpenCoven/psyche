"""Keep every role-catalog stop case bound to its deterministic qualification gate."""

from contextlib import contextmanager
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import qualify_role as role
import qualify_stop as stop


class RoleStopGate(unittest.TestCase):
    def test_role_gate_uses_the_role_catalog_extension(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            config = root / "config.toml"
            config.write_text('schema_version = "psyche.config.v1"\n')

            class Home:
                def __init__(self):
                    self.cfg = config
                    self.root = root

            home = Home()
            gate = stop.QualificationGate(home, "before")
            gate.install(home, role.RoleLane())

            written = config.read_text()
            self.assertIn(
                f'[extensions."{role.EXTENSION}".qualificationGate]', written
            )
            self.assertNotIn(
                f'[extensions."{role.pair.EXTENSION}".qualificationGate]', written
            )

    def test_every_stop_case_installs_and_passes_its_gate(self):
        for case in ("before", "between", "race"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as temporary:
                events = []

                class Home:
                    def __init__(self, root, coven, psyche):
                        self.root, self.coven, self.psyche = root, coven, psyche

                    def setup(self):
                        events.append("setup")

                    @contextmanager
                    def running(self):
                        events.append("running")
                        yield "daemon"
                        events.append("stopped")

                class Gate:
                    def __init__(self, home, selected):
                        self.home, self.case = home, selected
                        events.append(f"gate:{selected}")

                    def install(self, home, lane):
                        self.assert_home(home)
                        self.lane = lane
                        events.append("install")

                    def assert_home(self, home):
                        if home is not self.home:
                            raise AssertionError("gate was installed in another home")

                def prepare(home, workers, lane):
                    events.append("prepare")
                    return {"counts": [0, 0], "workerAdmission": "challenge",
                            "supportedCatalogs": [role.CATALOG]}

                def run(home, daemon, selected, lane, gate):
                    self.assertEqual((daemon, selected, gate.case), ("daemon", case, case))
                    gate.assert_home(home)
                    self.assertIs(gate.lane, lane)
                    events.append("run")
                    return "dispatch", "reply", "attempt", [0, 0]

                binaries = {}
                for name in ("coven", "psyche", "digest", "verifier"):
                    path = Path(temporary) / name
                    path.write_bytes(name.encode())
                    binaries[name] = path
                argv = ["qualify_role.py", "--case", case]
                for name, path in binaries.items():
                    argv += [f"--{name}", str(path)]

                with (patch.object(sys, "argv", argv),
                      patch.object(role.fixture, "Home", Home),
                      patch.object(role, "prepare", side_effect=prepare),
                      patch.object(role.stop, "QualificationGate", Gate),
                      patch.object(role.stop, "run", side_effect=run),
                      patch.object(role.stop, "withheld",
                                   side_effect=lambda *args: events.append("withheld")),
                      patch.object(role.stop, "completed",
                                   side_effect=lambda *args: events.append("completed")),
                      patch.object(role.pair, "report")):
                    role.main()

                terminal = "completed" if case == "race" else "withheld"
                self.assertEqual(
                    events,
                    ["setup", f"gate:{case}", "running", "prepare", "install", "run",
                     terminal, "stopped"],
                )


if __name__ == "__main__":
    result = unittest.main(exit=False).result
    raise SystemExit(0 if result.wasSuccessful() and result.testsRun else 1)
