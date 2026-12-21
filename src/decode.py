"""Read an exported PNG with either or both installed QR decoders."""

import json
from pathlib import Path
import sys


def read_png(path):
    """Load the actual bytes once. Pillow can supply pixels if OpenCV is absent."""
    import numpy as np

    try:
        import cv2
    except ImportError:
        from PIL import Image

        with Image.open(path) as image:
            return np.array(image.convert("L"))
    raw = np.frombuffer(path.read_bytes(), dtype=np.uint8)
    return cv2.imdecode(raw, cv2.IMREAD_GRAYSCALE)


def zxing(pixels):
    """A successful read must yield one complete barcode."""
    import zxingcpp

    codes = zxingcpp.read_barcodes(pixels)
    return codes[0].text if len(codes) == 1 else ""


def opencv(pixels):
    """Decode the entire text, including any fragment."""
    import cv2

    return cv2.QRCodeDetector().detectAndDecode(pixels)[0]


def attempt(decoder, pixels):
    """Keep a missing library distinct from an unsuccessful scan."""
    try:
        return decoder(pixels)
    except ImportError:
        return None
    except Exception:
        return ""


if __name__ == "__main__":
    image = read_png(Path(sys.argv[1]))
    print(json.dumps([attempt(reader, image) for reader in (zxing, opencv)]))
