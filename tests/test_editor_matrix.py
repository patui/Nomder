"""Negative controls for the window regression gate, independent of any GPU."""
from pathlib import Path
import runpy
import tempfile
import unittest

from PIL import Image, ImageDraw

matrix = runpy.run_path(str(Path(__file__).with_name("verify-editor-matrix.py")))


class WindowEvidence(unittest.TestCase):
    def test_presented_window_only(self):
        ack = dict(frame=7, presented=True, offscreen=False)
        self.assertEqual(matrix["presented"](ack, 6), 7)
        for invalid in (dict(presented=False), dict(offscreen=True), dict(frame=6)):
            with self.subTest(change=invalid), self.assertRaises(AssertionError):
                matrix["presented"]({**ack, **invalid}, 6)

    def test_intermediate_blank_and_static_recordings(self):
        frames = []
        for offset in (34, 40, 46, None):
            frame = Image.new("RGB", (120, 90), "white")
            if offset is not None:
                ImageDraw.Draw(frame).rectangle((25, offset, 75, offset + 6), fill="black")
            frames.append(frame)
        with tempfile.TemporaryDirectory() as folder:
            def verify(indices):
                path = Path(folder) / "frame.gif"
                first, *rest = (frames[i] for i in indices)
                first.save(path, save_all=True, append_images=rest, duration=40)
                matrix["check_frames"](path, lambda *args, **kw: None)

            verify([0, 1, 2])
            for indices in ([0, 3, 1, 2], [0, 0, 0], [0, 1, 0, 1]):
                with self.subTest(indices=indices), self.assertRaises(AssertionError):
                    verify(indices)


if __name__ == "__main__":
    unittest.main()
