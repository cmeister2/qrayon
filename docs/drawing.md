# Drawing and importing artwork

Choose a tool, a paint mode and a [priority](search.md#priorities). Each drag takes one undo step. Use Ctrl+Z to undo and Ctrl+Y to redo.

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

Move preserves every color and priority. It stops at the grid edge. Select Try nearby positions to compare up to eight one-square moves. Choose Move drawing to accept a suggestion or Keep current to dismiss it.

Scroll to zoom. To pan the view without moving the drawing, drag with the middle button or hold Space and drag with the left button.

## Import a picture

Choose Import picture (Ctrl+I) or drop a file on the window. QRayon reads PNG, JPEG, BMP, GIF, WebP and SVG files up to 32 MiB. It reads the first frame of an animation. SVG import reads shapes and paths and skips embedded or linked images. Convert SVG text to paths before import.

1. Drag a corner to resize the picture or set Width and Height in grid squares. Clear Keep proportions to stretch the picture in one direction. Fit grid restores the original proportions and centers the picture at the largest size that fits. SVGs start at this size.
2. Drag the outlined picture to position it or set Column and Row. Reduce the size if the picture fills the grid.
3. Adjust Threshold to turn light and dark areas into white and black squares. Use Invert to swap them. Transparent areas keep the existing drawing. For a dark logo on a white background, select Ignore white to leave the background untouched.
4. Choose the priority for the imported squares. Click Apply picture to add them to the drawing. Ctrl+Z undoes the whole import.

## Window controls on WSL

Run `./run` from the project directory to build and start the editor. If the default Wayland socket is missing from the user runtime directory, the launcher looks for it in `/mnt/wslg/runtime-dir`. It respects explicit display choices.

On WSL with Wayland, the window controls sit in the toolbar. Drag the project name to move the window. Double-click it to maximize or restore the window. Drag an edge or corner to resize it.
