#!/usr/bin/env python3
"""Verify RUB and the installed GStreamer runtime, including AV1, HEVC and VVC."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

FIXTURES = Path(__file__).resolve().parents[2] / "tests" / "media" / "fixtures"
VIDEO = ("av1.mp4", "av1.webm", "hvc1.mp4", "hev1.mp4", "vvc1.mp4", "vvi1.mp4", "avc1.mp4", "vp9.webm")
AUDIO = ("aac.m4a", "opus.ogg", "vorbis.ogg", "tone.mp3", "tone.flac", "avc1.mp4", "vp9.webm")


def run(command, cwd):
    result = subprocess.run(command, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            text=True, encoding="utf-8", errors="replace", timeout=30)
    if result.returncode:
        message = result.stderr.strip() or result.stdout.strip() or "check PATH and runtime DLLs"
        raise RuntimeError(f"{command[0]} exited with {result.returncode}: {message}")
    return result.stdout


def read_report(binary, cwd):
    args = [str(binary), "--media-info", "--no-hw-accel"]
    output = run(args, cwd)
    # Windows GUI subsystem applications may have no standard output handle.
    if not output.strip():
        path = cwd / "media.json"
        run([*args, "--output", str(path)], cwd)
        if not path.is_file():
            raise RuntimeError("RUB produced neither stdout nor a --media-info JSON file")
        output = path.read_text(encoding="utf-8")
    return json.loads(output)


def check_version(tool, element, cwd, expected):
    text = run([tool, element], cwd)
    version = re.search(r"(?im)^\s*(?:gst-inspect-1\.0(?:\.exe)?\s+)?version\s+(\d+\.\d+\.\d+)", text)
    if not version:
        raise RuntimeError(f"Cannot read version for {element}")
    value = version[1]
    if tuple(map(int, value.split("."))) < (1, 26, 0) or value != expected:
        raise RuntimeError(f"{element} is {value}. Expected {expected} and at least 1.26.0")
    print(f"{element} {value}")


def decode(tool, cwd, filename, video):
    # Keep file names ASCII and relative for gst-launch on Windows as well.
    shutil.copyfile(FIXTURES / filename, cwd / filename)
    convert = (["video/x-raw", "!", "videoconvert", "!", "video/x-raw,format=BGRA"] if video
               else ["audio/x-raw", "!", "audioconvert", "!", "audio/x-raw,format=S16LE"])
    run([tool, "-q", "filesrc", f"location={filename}", "!", "decodebin3", "!", *convert,
         "!", "filesink", "location=frames.raw"], cwd)
    data = (cwd / "frames.raw").read_bytes()
    if video:
        frame = 160 * 96 * 4
        if len(data) != frame * 12 or data[:frame] == data[-frame:]:
            raise RuntimeError(f"Invalid video frames from {filename}")
    elif not any(data):
        raise RuntimeError(f"No PCM tone from {filename}")
    print(f"{filename} {'BGRA' if video else 'PCM'} OK")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="Path to rub.exe or rub")
    parser.add_argument("--expect-version", help="Exact GStreamer release, for example 1.26.11")
    parser.add_argument("--expect-vvdec", action="store_true", help="Require the VVdeC software decoder")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    if os.name == "nt" and (root := os.environ.get("GSTREAMER_1_0_ROOT_MSVC_X86_64")):
        os.environ["PATH"] = str(Path(root) / "bin") + os.pathsep + os.environ["PATH"]
    os.environ.update(LC_ALL="C", LANG="C", LANGUAGE="en")
    inspect = shutil.which("gst-inspect-1.0")
    launch = shutil.which("gst-launch-1.0")
    if not inspect or not launch:
        parser.error("GStreamer tools missing. Install the full runtime and add its bin directory to PATH")
    with tempfile.TemporaryDirectory(prefix="rub-codecs-") as folder:
        cwd = Path(folder)
        info = read_report(binary, cwd)
        expected = args.expect_version or info["version"]
        if info["version"] != expected or info["hardwareAcceleration"] is not False:
            raise RuntimeError(f"Unexpected RUB runtime {info['version']} or hardware enabled")
        if info["missingElements"]:
            raise RuntimeError(f"Missing elements: {info['missingElements']}")
        for plugin in ("--version", "qtdemux", "matroskademux", "tsdemux", "av1parse",
                       "h265parse", "h266parse", "avdec_h266"):
            check_version(inspect, plugin, cwd, expected)
        features = info.get("optionalFeatures", {})
        if features.get("mediaSource") or features.get("webCodecs"):
            check_version(inspect, "appsrc", cwd, expected)
        if features.get("mediaSource"):
            check_version(inspect, "volume", cwd, expected)
        if features.get("webCodecs"):
            for plugin in ("appsink", "videoconvert", "audioconvert", "opusdec", "opusparse",
                           "vp9parse", "h264parse", "aacparse", "mpegaudioparse"):
                check_version(inspect, plugin, cwd, expected)
            # A full Windows installation can expose either VP8 software decoder.
            for plugin in ("vp8dec", "avdec_vp8"):
                if subprocess.run([inspect, "--exists", plugin], cwd=cwd, timeout=10).returncode == 0:
                    check_version(inspect, plugin, cwd, expected)
                    break
            else:
                raise RuntimeError("Neither vp8dec nor avdec_vp8 was found")
        codecs = {codec["name"]: codec for codec in info["codecs"]}
        for name in ("AV1", "HEVC / H.265", "VVC / H.266", "AVC / H.264", "VP9",
                     "AAC", "Opus", "Vorbis", "MP3", "FLAC"):
            entry = codecs[name]
            if not entry["decoders"] or not all(t["canPlayType"] for t in entry["types"]):
                raise RuntimeError(f"RUB did not report support for {name}")
        if not any(item["name"] == "dav1ddec" and not item["hardware"]
                   for item in codecs["AV1"]["decoders"]):
            raise RuntimeError("The packaged AV1 software decoder dav1d is missing")
        if args.expect_vvdec and not any(item["name"] == "vvdec" and not item["hardware"]
                                         for item in codecs["VVC / H.266"]["decoders"]):
            raise RuntimeError("The packaged VVC software decoder VVdeC is missing")
        for filename in VIDEO:
            decode(launch, cwd, filename, True)
        for filename in AUDIO:
            decode(launch, cwd, filename, False)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
        sys.exit(f"Media check failed: {error}")
