# QRayon

Paint the parts of a QR code you want to keep. Give QRayon a URL it can extend, and it searches for a suffix that makes the code match your drawing. The desktop editor works offline.

![QRayon showing a white Q on a black square and the finished QR code with all 121 painted squares matched](docs/images/letter-q.png)

## Get started

Install with Cargo and Rust 1.88 or later (edition 2024).

```sh
cargo install qrayon --locked
qrayon
```

On Linux, run `./run examples/letter-q.qrayon` in the project directory to edit [the Q shown above](examples/letter-q.qrayon).

[Drawing and importing artwork](docs/drawing.md) · [Finding a match](docs/search.md) · [Error correction and scanning](docs/scanning.md)
