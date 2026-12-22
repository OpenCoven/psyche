"""Offline macOS qualification only. Run with python3 -I -B -S."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
PLACEMENT = "1953bd1ea25647817ba04e2544ba90f6e191ee7d"
HISTORY = "10fd7f73cfa3ec5c90a5db5fc987ad415ded0b3a"
REPAIR = "8193e88650a44a2487f759072a6d9bc3d2e02486"
TOOLS = ("placement_fixture", "qualify_installed", "qualify_placement",
         "qualify_pair", "qualify_review", "qualify_role", "qualify_interrupt",
         "qualify_stop", "qualify_outcome")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def extract(root, commit, folder, name):
    # Read only the exact repository blob, never a working copy or substituted ref.
    data = subprocess.check_output(
        ["git", "--no-replace-objects", "show", f"{commit}:profiles/{folder}/{name}"],
        cwd=HERE, timeout=10)
    path = root / name
    path.parent.mkdir(exist_ok=True, mode=0o700)
    path.write_bytes(data)


def prepare(root, binaries, pins):
    tools = root / "tools"
    for module in TOOLS:
        extract(tools, PLACEMENT, "authenticated-automation", module + ".py")
    for name in ("qualify_repair.py", "repair_target.py"):
        extract(tools, HISTORY, "authenticated-automation", name)
    for name in ("measure.py", "interval/base.py", "interval/wrong.py", "interval/fixed.py"):
        extract(tools, REPAIR, "repair", name)
    paths = {"python": Path(sys.executable).resolve(), "node": Path(shutil.which("node")).resolve()}
    for name in ("coven", "psyche", "implementer", "reviewer"):
        filename = name if name in ("coven", "psyche") else f"psyche-{name}-worker"
        paths[name] = root / filename
        shutil.copyfile(binaries / filename, paths[name])
        paths[name].chmod(0o500)
    if {name: digest(path) for name, path in paths.items()} != pins:
        raise ValueError("host_pin_mismatch")
    sys.path.insert(0, str(tools))
    return paths


def main():
    if not (sys.flags.isolated and sys.flags.no_site and sys.dont_write_bytecode):
        raise SystemExit("use python3 -I -B -S")
    if len(sys.argv) != 4:
        raise SystemExit("qualify.py BINARIES TRUSTED_HOST_PINS NEW_OUTPUT")
    binaries, manifest, output = map(lambda s: Path(s).absolute(), sys.argv[1:])
    pins = json.loads(manifest.read_bytes())
    output.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(dir="/tmp") as scratch:
        root = Path(scratch).resolve()
        paths = prepare(root, binaries, pins)
        import qualify_installed as fixture
        import qualify_repair as history
        from qualify_placement import Placed

        workers = {key: paths[key] for key in ("implementer", "reviewer")}
        previous = []
        for index, (choice, proposal, other) in enumerate((
                ("a", history.WRONG, history.FIXED), ("b", history.FIXED, history.WRONG),
                ("a", history.FIXED, history.WRONG))):
            home_root = root / str(index)
            home_root.mkdir(mode=0o700)
            lane = Placed(proposal)
            lane.selection = choice
            home = fixture.Home(home_root, paths["coven"], paths["psyche"])
            home.setup()
            with home.running():
                view = history.run(home, workers, lane, other, previous)
            previous.append(view)
            receipt = json.loads((home_root / "receipt.json").read_bytes())
            packet = receipt["packet"]
            fixture.require(packet["request"]["text"] == proposal
                            and view["proposalDigest"] == history.digest(proposal)
                            and view["attemptId"] == packet["invocation"]["attemptId"]
                            and view["executionId"] == receipt["result"]["executionId"]
                            and [view["implementerAssignment"], view["reviewerAssignment"]]
                            == [row["assignmentDigest"] for row in receipt["result"]["workers"]],
                            "producer_correlation")
            # Only the digest is passed to the verifier. The proposal itself never runs.
            request = dict(view=view, host=pins, receipt=history.pair.digest_json(receipt),
                           packet=history.pair.digest_json(packet))
            subprocess.run([paths["node"], HERE / "observe.mjs", paths["python"],
                            paths["psyche"], root / "tools", output / str(index)],
                           input=json.dumps(request).encode(), cwd=home_root,
                           env={"HOME": str(home.user), "PATH": "/usr/bin:/bin"},
                           check=True, timeout=60)


if __name__ == "__main__":
    main()
