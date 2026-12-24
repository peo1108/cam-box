import json
from pathlib import Path
import tempfile
import unittest

from release_policy import check_tag, compare, version
from render_manifests import main as render_manifests
from render_manifests import render, sidecar_sha256


class PackagingTests(unittest.TestCase):
    def test_stable_versions(self):
        self.assertGreater(version("v3.10.0"), version("3.9.0"))
        for invalid in ["v1.2.3-rc1", "1.2", "01.2.3", "v1.2.3+build"]:
            with self.assertRaises(ValueError):
                version(invalid)

    def test_tag_matches_workspace(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "Cargo.toml"
            path.write_text('[workspace.package]\nversion = "3.2.8"\n')
            check_tag("v3.2.8", path)
            for invalid in ["v3.2.9", "3.2.8"]:
                with self.assertRaises(ValueError):
                    check_tag(invalid, path)

    def test_all_destinations_reject_downgrades(self):
        with tempfile.TemporaryDirectory() as directory:
            for name, content in [
                ("cambox.json", '{"version":"3.10.0"}'),
                ("cambox.rb", '  version "3.10.0"\n'),
                ("Release", "Version: 3.10.0\n"),
            ]:
                path = Path(directory) / name
                path.write_text(content)
                compare("v3.10.0", path)
                compare("v3.11.0", path)
                with self.assertRaises(ValueError):
                    compare("v3.9.0", path)
            path = Path(directory) / "Release"
            path.write_text("invalid")
            with self.assertRaises(ValueError):
                compare("v3.11.0", path)

    def test_homebrew_requires_a_valid_mac_sidecar_but_scoop_does_not(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            args = ["--tag", "v1.1.0", "--output-dir", directory]
            for arch in ["x86_64", "arm64"]:
                path = root / arch
                path.write_text("a" * 64 + f"  CamBox-win_{arch}-v1.1.0.zip\n")
                args.extend([f"--win-{arch.replace('_', '-')}-sidecar", str(path)])
            render_manifests(args)
            self.assertTrue((root / "scoop/cambox.json").is_file())
            cask = root / "homebrew/Casks/cambox.rb"
            self.assertFalse(cask.exists())
            mac = root / "mac.sha256"
            args.extend(["--macos-universal-sidecar", str(mac)])
            mac.write_text("invalid")
            with self.assertRaises(ValueError):
                render_manifests(args)
            mac.write_text("b" * 64 + "  CamBox-macos_universal-v1.1.0.tar.gz\n")
            render_manifests(args)
            self.assertIn("b" * 64, cask.read_text(encoding="utf-8"))

    def test_sidecars_and_templates(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sidecar = root / "hash"
            valid = "a" * 64 + "  expected.zip\n"
            sidecar.write_text(valid)
            self.assertEqual(sidecar_sha256(sidecar, "expected.zip"), "a" * 64)
            for invalid in [valid * 2, valid.replace("expected", "wrong"), "bad"]:
                sidecar.write_text(invalid)
                with self.assertRaises(ValueError):
                    sidecar_sha256(sidecar, "expected.zip")
            replacements = {"VERSION": "3.2.8", "WIN_X86_64_SHA256": "a" * 64,
                            "WIN_ARM64_SHA256": "b" * 64, "MACOS_UNIVERSAL_SHA256": "c" * 64}
            for source in ["scoop/cambox.json.tmpl", "homebrew/Casks/cambox.rb.tmpl"]:
                output = root / Path(source).stem
                render(Path(__file__).parent / source, output, replacements)
                if output.suffix == ".json":
                    self.assertEqual(json.loads(output.read_text())["version"], "3.2.8")
            template = root / "unknown"
            template.write_text("@@UNKNOWN@@")
            with self.assertRaises(ValueError):
                render(template, root / "output", replacements)


if __name__ == "__main__":
    unittest.main()
