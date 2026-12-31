"""Makes the pictures for the tests. Needs Pillow and numpy."""
import struct
import zlib

import numpy as np
from PIL import Image

size = (24, 16)
a = np.zeros((16, 24, 3), np.uint8)
a[:, :12] = (255, 0, 0)
a[:, 12:] = (0, 0, 255)
image = Image.fromarray(a)
image.save("sample.jpg", quality=95)
image.save("progressive.jpg", quality=95, progressive=True)
image.convert("L").save("gray.jpg", quality=95)
exif = Image.Exif()
exif[0x112] = 6
image.save("turned.jpg", quality=95, exif=exif)

a[3:9, 5:20] = (17, 170, 34)
image = Image.fromarray(a)
image.save("rgb.png")
image.convert("RGBA").save("rgba.png")
image.quantize(8).save("palette.png", bits=4)
Image.fromarray(np.tile(np.repeat([[0, 255]], 8, 1), (4, 2)).astype(np.uint8)).convert("1").save(
    "gray1.png"
)


def chunk(kind, body):
    data = kind + body
    return struct.pack(">I", len(body)) + data + struct.pack(">I", zlib.crc32(data))


def write(name, depth, interlace, raw):
    header = struct.pack(">IIBBBBB", *size, depth, 2, 0, 0, interlace)
    parts = [(b"IHDR", header), (b"IDAT", zlib.compress(raw)), (b"IEND", b"")]
    with open(name, "wb") as file:
        file.write(b"\x89PNG\r\n\x1a\n" + b"".join(chunk(*part) for part in parts))


write("rgb16.png", 16, 0, b"".join(b"\0" + row.repeat(2, 1).tobytes() for row in a.reshape(16, 72, 1)))
steps = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
raw = b"".join(b"\0" + row.tobytes() for x, y, dx, dy in steps for row in a[y::dy, x::dx])
write("interlaced.png", 8, 1, raw)
