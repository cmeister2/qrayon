# Finding a QR code that fits

1. Open [the Q](../examples/letter-q.qrayon) or [the heart](../examples/heart.qrayon), or start with a blank grid.
2. Enter a URL prefix such as `https://example.org/go/`. Choose a destination that accepts extra text in the path, query or fragment. QRayon preserves your prefix exactly. Percent-encode spaces and non-ASCII characters.
3. Choose a grid and an error correction level. The default grid is 41 × 41. At a given size, L leaves the most room for the suffix. M, Q and H reserve progressively more space for [error correction](scanning.md).
4. [Paint or import your design](drawing.md). Leave other squares free so the search can use either color.
5. Use Prev and Next to compare results. Improve spends up to three seconds on more variations. Stop keeps the results that passed verification.
6. Choose Copy URL to get the full address. Save a `.qrayon` project to keep the painting and selected QR together. [Export a PNG or SVG](scanning.md) to use the code outside the editor.

## Read the two grids

In a new project, Your drawing starts with zero painted squares. Blue marks squares that the suffix cannot change in the current layout. Gray leaves the color open. You can paint over blue because a different mask, rotation or suffix format can change which squares are fixed.

Complete QR shows the code you can export. Even before you paint, QRayon can pick a suffix and encode the full URL. Click Full URL to see your prefix in dark text and the generated suffix in teal. QRayon does not contact the site or create a redirect.

If no result matches all Required paint, Layout guide shows fixed colors and your Required squares. Red outlines mark conflicts for that example. Use Prev and Next to inspect one example for each mask and rotation the search tried. You can save the drawing while export is disabled.

## Priorities

Every accepted result matches all Required squares. QRayon tries to match as many High squares as it can, then as many Preferred squares as it can. Use Show misses to see where the preview differs. Select Fixed squares to see which colors the current layout and suffix format lock in place.

## Suffixes and layouts

When you select Auto, the search tries digits, uppercase text, mixed-case text and an uppercase segment followed by digits. Mixed case allows letters, digits and `-._~`. Use Limit suffix to cap the length. Set the limit to zero to encode just the prefix.

Unless you pin a layout, QRayon tries all eight masks and four rotations. A mask changes the pattern of data squares. The status bar counts the combinations the search tried. For example, four suffix modes at two lengths each give eight suffix choices. With all 32 layouts, that makes 256 attempts. Improve can retry a combination with different choices of characters.

QRayon encodes each result again and compares every square of the base QR before accepting it. By default, the exported image matches that encoding exactly. You can [use some error correction for art](scanning.md#use-error-correction-for-art) to match more squares.

The search can miss a better result. If no result appears, try a bigger grid, move the drawing or change some Required squares to High.

See the [third-party notices](../THIRD_PARTY_NOTICES) for the origins of the search method.
