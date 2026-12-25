"""What a parity script of bindings/parity writes down, a line a value
(docs/design/bindings-write.md, "Parity scripts"). projected.py, which
`cargo xtask bindings-project` writes, has the scripts."""

import os
import pathlib

import projected


class Shown:
    def __init__(self):
        self.lines = []

    def line(self, text):
        self.lines.append(text + "\n")

    @staticmethod
    def file(path):
        """A file of the checkout."""
        return pathlib.Path(os.environ["TINKER_PDF_ROOT"], path).read_bytes()


def run_all(to):
    """Runs every script, each into a file of its name in the directory `to`."""
    for name, script in projected.SCRIPTS.items():
        shown = Shown()
        script(shown)
        pathlib.Path(to, name + ".txt").write_bytes("".join(shown.lines).encode())
        print(f"SHOWN {name}")
