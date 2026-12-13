"""A replacement at the enrolled path cannot inherit the checkout's grant."""

import argparse
import json
from pathlib import Path
import tempfile

import qualify_installed as fixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("coven", "psyche"):
        parser.add_argument("--" + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="psyche-project-", dir="/tmp") as directory:
        home = fixture.Home(Path(directory).resolve(), args.coven, args.psyche)
        home.setup()
        with home.running():
            home.provision()
            before = home.count()
            fixture.require(before == 0, "nonempty host baseline")
            home.project.rename(home.root / "enrolled")
            home.project.mkdir(mode=0o700)
            fixture.write_private(home.project / "psyche-input.txt", fixture.TEXT)
            status, reply = home.action_response(home.dispatch)
            after = home.count()
            fixture.require(after == 0, "replacement reached the host")
            error = reply.get("error") or reply.get("reason") or {}
            fixture.require(
                status == 403 and "ProjectMismatch" in error.get("message", ""),
                f"expected ProjectMismatch, received HTTP {status} {error.get('code')}",
            )
            print(json.dumps(dict(status=status, refusal="ProjectMismatch", workerDispatchCounts=[before, after])))


if __name__ == "__main__":
    main()
