from __future__ import annotations

import importlib.util
import os
import stat
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("package_release.py")
SPEC = importlib.util.spec_from_file_location("package_release", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
package_release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(package_release)


def test_copy_installers_uses_public_release_names(tmp_path: Path) -> None:
    repo = tmp_path / "repo"
    packaging = repo / "packaging"
    packaging.mkdir(parents=True)
    (packaging / "install.ps1").write_text("powershell installer\n", encoding="utf-8")
    (packaging / "install.sh").write_text("shell installer\n", encoding="utf-8")

    output = tmp_path / "release"
    output.mkdir()
    package_release.copy_installers(repo, output)

    if os.name == "nt":
        assert (output / "install.ps1").read_text(encoding="utf-8") == "powershell installer\n"
        assert not (output / "install.sh").exists()
    else:
        assert (output / "install.sh").read_text(encoding="utf-8") == "shell installer\n"
        assert not (output / "install.ps1").exists()
        assert (output / "install.sh").stat().st_mode & stat.S_IXUSR


def test_copy_publish_output_includes_runtime_subdirectories(tmp_path: Path) -> None:
    publish = tmp_path / "publish"
    build_host = publish / "BuildHost-netcore"
    build_host.mkdir(parents=True)
    (build_host / "Microsoft.CodeAnalysis.Workspaces.MSBuild.BuildHost.dll").write_bytes(b"host")
    (build_host / "BuildHost.deps.json").write_text("{}\n", encoding="utf-8")
    (publish / "lexicon-csharp").write_bytes(b"exe")
    (publish / "lexicon-csharp.pdb").write_bytes(b"symbols")
    (publish / "ignored.pdb").write_bytes(b"symbols")

    output = tmp_path / "out"
    package_release.copy_publish_output(publish, output)

    assert (output / "lexicon-csharp").read_bytes() == b"exe"
    host = output / "BuildHost-netcore"
    assert host.is_dir()
    assert (host / "Microsoft.CodeAnalysis.Workspaces.MSBuild.BuildHost.dll").read_bytes() == b"host"
    assert (host / "BuildHost.deps.json").read_text(encoding="utf-8") == "{}\n"
    assert not (output / "lexicon-csharp.pdb").exists()
    assert not (output / "ignored.pdb").exists()
