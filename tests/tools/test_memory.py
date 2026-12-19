"""Deterministic procfs fixtures for the Linux browser benchmark."""
import argparse
import runpy
import tempfile
import unittest
from pathlib import Path

benchmark = runpy.run_path(str(Path(__file__).with_name("memory.py")))
memory_kib = benchmark["memory_kib"]


class BrowserMemory(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.proc = Path(directory.name)
        for pid, parent in [(1, 0), (2, 1), (3, 2), (4, 1), (5, 3)]:
            root = self.proc / str(pid)
            root.mkdir()
            (root / "stat").write_bytes(f"{pid} (name with ) ".encode() + b"\xff" + f") S {parent} 7 123".encode())
            (root / "smaps_rollup").write_text(f"Rss: {pid * 2} kB\nPss: {pid} kB\nPss_Anon: 500 kB\n")

    def test_replaced_binary_cannot_change_the_restore_measurement(self):
        path = self.proc / "rub"
        path.write_bytes(b"build 1")
        browser = benchmark["Browser"](argparse.Namespace(binary=path, software=False), self.proc, None)
        browser.check_binary()
        replacement = self.proc / "new-rub"
        replacement.write_bytes(b"build 2")
        replacement.replace(path)
        with self.assertRaisesRegex(RuntimeError, "executable changed"):
            browser.check_binary()

    def test_parent_links_when_kernel_omits_children(self):
        self.assertEqual(memory_kib(2, self.proc), (10, 20, 3))

    def test_children_of_worker_threads_count_once(self):
        for pid, tid, children in [(2, 2, ""), (2, 25, "3 3 5"), (3, 3, "5"), (5, 5, "")]:
            task = self.proc / str(pid) / "task" / str(tid)
            task.mkdir(parents=True)
            (task / "children").write_text(children)
        self.assertEqual(memory_kib(2, self.proc), (10, 20, 3))


if __name__ == "__main__":
    unittest.main()
