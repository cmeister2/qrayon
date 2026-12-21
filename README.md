# QRayon

QRayon makes QR codes from a URL prefix and a drawing. Paint the squares that matter and leave the rest free. QRayon searches for a suffix that makes an ordinary QR code match the drawing. It opens a native desktop window and works offline after the first build.

## Start the editor

Use Rust 1.88 or later with Cargo. The crate uses Rust edition 2024. To install a published version from crates.io, run these commands.

```sh
cargo install qrayon --locked
qrayon
```

To run from a source checkout on Linux, use the launcher in the project directory.

```sh
./run
```

The launcher builds the release binary and starts it. On WSL, if the default Wayland socket goes missing from the user runtime directory, the launcher looks for it in `/mnt/wslg/runtime-dir`. It respects explicit display choices.

On WSL with Wayland, the window controls sit in the toolbar. Drag the project name to move the window. Double-click it to maximize or restore the window. Drag an edge or corner to resize it.

To start with an editable project, run `./run examples/letter-q.qrayon`. This example encodes a URL with uppercase letters and digits in the suffix. The QR matches all 121 squares of a white Q on a black background.

1. Start with a blank grid or open an example such as [the heart](examples/heart.qrayon).
2. Enter a prefix such as `https://example.org/go/`. Use a destination that accepts extra text in the path, query or fragment. QRayon preserves your prefix exactly. Percent-encode spaces and non-ASCII characters.
3. Choose a grid and an error correction level. The default grid is 41 × 41. At a given size, L leaves the most room for the suffix. M, Q and H reserve progressively more space for error correction.
4. Paint the squares you want to keep or choose Import picture. Leave other squares free so the search can use either color.
5. Inspect the preview. **Next** and **Prev** select other results. **Improve** spends up to three seconds on more variations. **Stop** keeps the results that passed verification.
6. Use **Copy URL** to get the full address. Save a `.qrayon` project to keep the painting and selected QR together. Export PNG or SVG for use outside the editor.

## Draw and move

Choose a tool, a paint mode and a priority. Each drag takes one undo step. Use Ctrl+Z to undo and Ctrl+Y to redo.

| Tool | Key | How to use it |
| --- | --- | --- |
| Brush | P | Drag to draw freehand. |
| Line | L | Drag from one endpoint to the other. |
| Circle | C | Drag from the center to the edge. Select Fill for a solid circle. |
| Rect | R | Drag between opposite corners. Clear Fill rectangle for an outline. |
| Fill | F | Hover to preview the area. Click to fill it in one step. |
| Move | M | Drag anywhere on the grid to move all painted squares together. The arrow keys move them one square at a time. |

Set Size with the slider or the `[` and `]` keys. It controls the brush diameter, line width and outline thickness from 1 to 9 squares.

- Color uses the foreground for the left mouse button and the background for the right. Press X to swap them or D to restore black and white. Press B or W to paint with black or white in the foreground.
- Priority (T) changes the priority of existing paint. Select Required, High or Preferred and drag over the drawing. Both buttons preserve colors and skip untouched squares. The dots match the priority buttons.
- Erase (E) frees squares to take either color. Both buttons erase. White paint requests a white square.

Fill follows matching squares that share an edge. Black, white and untouched areas are separate. The blue QR guide and changes in priority do not divide an area. In Priority or Erase mode, click a painted area. Ctrl+Z undoes the whole fill.

Move preserves every color and priority. It stops at the grid edge. Try nearby positions compares up to eight one-square moves. Choose Move drawing to accept a suggestion or Keep current to dismiss it.

Scroll to zoom. To pan the view without moving the drawing, drag with the middle button or hold Space and drag with the left button.

## Import a picture

Choose Import picture (Ctrl+I) or drop a file on the window. QRayon reads PNG, JPEG, BMP, GIF, WebP and SVG files up to 32 MiB. It reads the first frame of an animation. SVG import reads shapes and paths and skips embedded or linked images. Convert SVG text to paths before import.

1. Drag a corner to resize the picture or set Width and Height in grid squares. Clear Keep proportions to stretch the picture in one direction. Fit grid restores the original proportions and centers the picture at the largest size that fits. SVGs start at this size.
2. Drag the outlined picture to position it or set Column and Row. Reduce the size if the picture fills the grid.
3. Adjust Threshold to turn light and dark areas into white and black squares. Use Invert to swap them. Transparent areas keep the existing drawing. For a dark logo on a white background, select Ignore white to leave the background untouched.
4. Choose the priority for the imported squares. Click Apply picture to add them to the drawing. Ctrl+Z undoes the whole import.

## Read the two grids

**Your drawing** starts with zero painted squares. Blue shows the QR patterns and other colors that the suffix cannot change in the current layout. Gray leaves the color open. You can paint over blue because a different mask, rotation or suffix format can change which squares are fixed.

**Complete QR** shows the code you can export. Even before you paint, QRayon can pick a suffix and encode the full URL. Click **Full URL** to see your prefix in dark text and the generated suffix in teal. QRayon does not contact the site or create a redirect.

If no result matches all Required paint, **Layout guide** shows fixed colors and your Required squares. Red outlines mark conflicts for that example. Use **Prev** and **Next** to inspect one example for each mask and rotation the search tried. You can save the drawing while export is disabled.

## How the search treats your drawing

Every accepted result matches all **Required** squares. QRayon tries to match as many **High** squares as it can, then as many **Preferred** squares as it can. Use **Show misses** to see where the preview differs. **Fixed squares** shows where the current layout and suffix format leave no control over the color.

With **Auto**, the search tries digits, uppercase text, mixed-case text and an uppercase segment followed by digits. Mixed case allows letters, digits and `-._~`. Use **Limit suffix** to cap the length. Set the limit to zero to encode just the prefix.

Unless you pin a layout, QRayon tries all eight masks and four rotations. A mask changes the pattern of data squares. The status bar counts the combinations the search tried. For example, four suffix modes at two lengths each give eight suffix choices. With all 32 layouts, that makes 256 attempts. **Improve** can retry a combination with different choices of characters.

QRayon encodes each result again and compares every square of the base QR before accepting it. By default, the exported image matches that encoding exactly. The search can miss a better result. If no result appears, try a bigger grid, move the drawing or change some Required squares to High.

## Use error correction for art

The L, M, Q and H buttons set how much error correction the QR contains. The Error correction for art slider sets how much of that capacity QRayon can spend on your drawing. Start at zero. If a few squares still miss, try one byte per block. For a shirt, keep as much correction as possible for folds, blur and print defects. The warning above 25% is a rule of thumb. Even a perfect match on screen can fail to scan on fabric.

A QR divides bytes into separate blocks. Each block corrects its own errors. Changing several squares in the same byte costs one correction. Spare capacity in a different block cannot cover that byte. See the [block sizes](https://www.thonky.com/qr-code-tutorial/error-correction-table) and [DENSO WAVE's explanation of byte correction](https://www.qrcode.com/en/about/error_correction.html).

The slider sets a limit. Hover over the usage text to see what each block actually spends. With Show misses enabled, gold outlines mark changes to the base QR. Red outlines still mark misses. QRayon protects QR markers, format information and unused bits. It honors Required paint first. Among equally good matches, it favors the result that leaves the most correction available in the worst block.

Adjusted marks a QR that differs from the original encoding. The preview, PNG and SVG include the same changes. A nonzero allowance uses project format 2. Older versions of QRayon can still open projects saved with a zero allowance.

## Test an export

The editor can read the exported PNG with ZXing and OpenCV. To install the optional readers with [uv](https://docs.astral.sh/uv/), run these commands once.

```sh
uv venv .venv --python 3.12
uv pip install -r requirements-decode.txt
```

The launcher uses `.venv/bin/python` if it exists. Set `QRAYON_PYTHON` to use another interpreter. Each reader must return the entire URL. If you plan to print the code, test it on the final material with a phone.

See [the notices](THIRD_PARTY_NOTICES) for the origins of the search method.
