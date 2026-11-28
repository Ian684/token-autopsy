"""Stitches the PNG frames from record.mjs into an animated GIF (needs Pillow).
Usage: python scripts/demo-gif/stitch.py FRAMES_DIR OUT.gif [width]"""
import glob, os, sys
from PIL import Image

frames_dir, out = sys.argv[1], sys.argv[2]
width = int(sys.argv[3]) if len(sys.argv) > 3 else 960
paths = sorted(glob.glob(os.path.join(frames_dir, "*.png")))
if not paths:
    sys.exit("no frames")
frames = []
for p in paths:
    im = Image.open(p).convert("RGB")
    im = im.resize((width, round(im.height * width / im.width)), Image.LANCZOS)
    frames.append(im.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE))
durations = [1800] * len(frames)
durations[-1] = 3200
frames[0].save(out, save_all=True, append_images=frames[1:], duration=durations, loop=0, optimize=True)
print(out, len(frames), "frames,", os.path.getsize(out) // 1024, "KiB")
