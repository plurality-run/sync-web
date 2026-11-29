"""Cargo resolution tests for sync-check (no real Cargo invocation)."""

import os
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch


SYNC_CHECK = runpy.run_path(str(Path(__file__).with_name("sync-check")))


class CargoResolution(unittest.TestCase):
    def check_resolution(self, explicit):
        root = SYNC_CHECK["ROOT"]
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory(dir=root) as out:
            bin_dir = Path(tmp)
            for name, label in (("cargo", "PATH"), ("custom cargo", "explicit")):
                program = bin_dir / name
                program.write_text(f"#!/bin/sh\nprintf '%s\\n' 'used {label}'\n")
                program.chmod(0o700)
            env = {"PATH": str(bin_dir) + os.pathsep + os.defpath}
            if explicit:
                env["CARGO"] = str(bin_dir / "custom cargo")
            with patch.dict(os.environ, env, clear=True):
                result = SYNC_CHECK["run_check"](SYNC_CHECK["CHECKS"]["journal"], Path(out))
            self.assertEqual(result["exit_code"], 0)
            log = (root / result["log"]).read_text().splitlines()
            self.assertEqual([line for line in log if line.startswith("used ")],
                             ["used explicit" if explicit else "used PATH"] * 2)

    def test_path_cargo(self):
        self.check_resolution(explicit=False)

    def test_explicit_cargo(self):
        self.check_resolution(explicit=True)


if __name__ == "__main__":
    unittest.main()
