# Exporting and testing a QR code

Select Export PNG for a raster image or Export SVG for a scalable image. QRayon tests PNG exports automatically if you install the optional readers. The Verified label means that QRayon checked the QR encoding. The status bar shows the separate results from the readers.

## Use error correction for art

The L, M, Q and H buttons set how much error correction the QR contains. The Error correction for art slider sets how much of that capacity QRayon can spend on your drawing. Start at zero. If a few squares still miss, try one byte per block. For a shirt, keep as much correction as possible for folds, blur and print defects. The warning above 25% is a rule of thumb. Even a perfect match on screen can fail to scan on fabric.

A QR divides bytes into separate blocks. Each block corrects its own errors. Changing several squares in the same byte costs one correction. Spare capacity in a different block cannot cover that byte. See the [block sizes](https://www.thonky.com/qr-code-tutorial/error-correction-table) and [DENSO WAVE's explanation of byte correction](https://www.qrcode.com/en/about/error_correction.html).

The slider sets a limit. Hover over the usage text to see what each block actually spends. With Show misses enabled, gold outlines mark changes to the base QR. Red outlines still mark misses. QRayon protects QR markers, format information and unused bits. It honors Required paint first. Among equally good matches, it favors the result that leaves the most correction available in the worst block.

Adjusted marks a QR that differs from the original encoding. The preview, PNG and SVG include the same changes. A nonzero allowance uses project format 2. Older versions of QRayon can still open projects saved with a zero allowance.

## Test an export

The editor can read the exported PNG with ZXing and OpenCV. To install the optional readers with [uv](https://docs.astral.sh/uv/), run these commands once in the project directory.

```sh
uv venv .venv --python 3.12
uv pip install -r requirements-decode.txt
```

The `./run` launcher uses `.venv/bin/python` if it exists. To select an interpreter for the installed app, set `QRAYON_PYTHON` to its path. Each reader must return the entire URL. If you plan to print the code, test it on the final material with a phone.
