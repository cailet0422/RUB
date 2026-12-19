#!/usr/bin/env python3
"""Build the pinned, static VVdeC library for RUB's optional fast-vvc feature."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request

VERSION = "3.3.0"
COMMIT = "fa9cc9ddea5fa714641cc24b5904b69512f7e218"
SHA256 = "cf00174652dc5c6b9064b2238cbefab2b60894edd5e97947165898c91a3f266f"
URL = f"https://codeload.github.com/fraunhoferhhi/vvdec/tar.gz/{COMMIT}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prefix", type=Path, help="An empty installation directory")
    parser.add_argument("--archive", type=Path, help="Use a previously downloaded source archive")
    parser.add_argument("--jobs", type=int, default=3)
    args = parser.parse_args()
    prefix = args.prefix.resolve()
    if args.jobs < 1:
        parser.error("Use a positive job count")
    if prefix.exists() and (not prefix.is_dir() or any(prefix.iterdir())):
        parser.error("Refusing to mix the library with an existing build")

    with tempfile.TemporaryDirectory(prefix="rub-vvc-") as scratch:
        root = Path(scratch)
        archive = args.archive
        if archive is None:
            archive = root / "vvdec.tar.gz"
            with urllib.request.urlopen(URL, timeout=90) as response, archive.open("xb") as output:
                shutil.copyfileobj(response, output)
        with archive.open("rb") as fp:
            if hashlib.file_digest(fp, "sha256").hexdigest() != SHA256:
                raise RuntimeError("Unexpected VVdeC source archive")
            fp.seek(0)
            with tarfile.open(fileobj=fp, mode="r:gz") as bundle:
                bundle.extractall(root, filter="data")

        source, build = root / f"vvdec-{COMMIT}", root / "build"
        # Ninja can pick clang.exe in GNU mode from the bindgen toolchain
        # on Windows. Use the same MSVC compiler as RUB for all SIMD targets.
        generator = (["-G", "Visual Studio 17 2022", "-A", "x64"]
                     if os.name == "nt" else ["-G", "Ninja"])
        subprocess.run([
            "cmake", "-S", source, "-B", build, *generator,
            "-DCMAKE_BUILD_TYPE=Release", f"-DCMAKE_INSTALL_PREFIX={prefix.as_posix()}",
            "-DCMAKE_INSTALL_LIBDIR=lib", "-DBUILD_SHARED_LIBS=OFF",
            "-DCMAKE_POSITION_INDEPENDENT_CODE=ON", "-DVVDEC_LIBRARY_ONLY=ON",
            "-DVVDEC_ENABLE_BITSTREAM_DOWNLOAD=OFF", "-DVVDEC_ENABLE_LINK_TIME_OPT=OFF",
            "-DVVDEC_TOPLEVEL_OUTPUT_DIRS=OFF", "-DVVDEC_ENABLE_WERROR=OFF",
        ], check=True)
        subprocess.run(["cmake", "--build", build, "--config", "Release", "--target", "install",
                        "--parallel", str(args.jobs)], check=True)

    library = prefix / "lib" / ("vvdec.lib" if os.name == "nt" else "libvvdec.a")
    package = prefix / "lib/pkgconfig/libvvdec.pc"
    if not library.is_file() or not library.stat().st_size:
        raise RuntimeError(f"Missing static library {library}")
    if f"Version: {VERSION}" not in package.read_text(encoding="utf-8").splitlines():
        raise RuntimeError("Unexpected VVdeC version")
    print(f"VVdeC {VERSION} installed in {prefix}")


if __name__ == "__main__":
    main()
