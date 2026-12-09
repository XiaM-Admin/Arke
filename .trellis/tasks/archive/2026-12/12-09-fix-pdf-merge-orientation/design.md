# Design — page placement matrix

## Coordinate systems

- **Source raster**: `s` runs left→right, `t` runs top→bottom, both in `[0, 1]` over the whole
  picture. That is the orientation `image` decoders and `apply_orientation` work in.
- **PDF image space**: the picture is the unit square, `(0, 0)` is its **lower-left**, and the
  first decoded sample row lies along `y = 1`. So a raster point `(s, t)` enters the `cm`
  matrix as `x = s`, `y = 1 - t`.
- **Page space**: A4, y-up. The picture is drawn into the box `[left, left + w] × [bottom,
  bottom + h]`.

For a matrix `[a b c d e f]` the mapping is

```
X = a·s + c·(1 - t) + e
Y = b·s + d·(1 - t) + f
```

and a displayed raster coordinate `(s', t')` satisfies `X = left + w·s'`,
`Y = bottom + h·(1 - t')`.

## Orientation → displayed raster

`image`'s `DynamicImage::apply_orientation` is the ground truth (the decoded path already uses it,
so the JPEG passthrough must agree with it):

| case | `Orientation` | transform of `(s, t)` |
| ---- | ------------- | --------------------- |
| 1 | NoTransforms | `(s, t)` |
| 2 | FlipHorizontal | `(1-s, t)` |
| 3 | Rotate180 | `(1-s, 1-t)` |
| 4 | FlipVertical | `(s, 1-t)` |
| 5 | Rotate90FlipH (rotate90 then fliph) | `(t, s)` |
| 6 | Rotate90 | `(1-t, s)` |
| 7 | Rotate270FlipH (rotate270 then fliph) | `(1-t, 1-s)` |
| 8 | Rotate270 | `(t, 1-s)` |

## Matrices (the fix)

Substituting the tables above:

| case | `[a b c d e f]` |
| ---- | --------------- |
| 1 | `[ w,  0,  0,  h, left,     bottom    ]` |
| 2 | `[-w,  0,  0,  h, left + w, bottom    ]` |
| 3 | `[-w,  0,  0, -h, left + w, bottom + h]` |
| 4 | `[ w,  0,  0, -h, left,     bottom + h]` |
| 5 | `[ 0, -h, -w,  0, left + w, bottom + h]` |
| 6 | `[ 0, -h,  w,  0, left,     bottom + h]` |
| 7 | `[ 0,  h,  w,  0, left,     bottom    ]` |
| 8 | `[ 0,  h, -w,  0, left + w, bottom    ]` |

Case 1 is the plain upright draw: `d` is **positive**. A negative `d` mirrors the picture about
its horizontal centre line — the reported bug.

What the code has today is these eight with every case mirrored vertically, which is why JPEGs
with EXIF 6/8 (`d` and `b` are zero there) also came out mirrored, and why 5–8 ended a quarter
turn away: mirroring a 90°-turned matrix turns it the other way.

## Validation of the table

Before changing code, the eight matrices were exercised outside Rust: a PNG-like RGB raster with
four distinct corner blocks was written into a minimal PDF for each case with both the current
and the corrected matrix, at the real page geometry, rendered by MuPDF at 72 dpi and sampled at
the box corners. All eight corrected matrices put every block on the corner
`apply_orientation` predicts; all eight current ones fail.

## Tests

- **Replace** `every_orientation_draws_its_corners_on_the_image_box` with
  `every_orientation_puts_each_corner_where_the_decoder_does`: a 2×2 image with four distinct
  colours is run through `apply_orientation` for each case; the matrix is then evaluated on each
  source corner `(s, t) ∈ {0,1}²` and its page point converted back to a display corner by
  comparing with the drawn box (`left`, `bottom`, `w`, `h`); the two must agree for all four
  corners within 0.01 pt. Corner agreement pins all eight transforms (the dihedral group acts
  faithfully on the corners).
- Keep the existing geometry tests; they prove A4/orientation/centring, not handedness.
- Optionally assert the box is centred: `left + w/2 == page_width/2`,
  `bottom + h/2 == page_height/2` for a non-square image; cheap and stops a later refactor from
  moving the box.

## API / ripple

- `placement(orientation, drawn_w, drawn_h, left, bottom)` — the second offset changes name from
  `top` to `bottom` because it is the lower edge of the box in page space; `PageLayout::of` already
  computes the centred offset, which is both the top and the bottom of the centred box.
- No public API, no app code, no PDF object structure changes.
- `PageLayout::content` is untouched; only the numbers change.

## Risks

- A PDF reader that ignores `cm` would already be broken by any placement; all mainstream readers
  honour it, and MuPDF (the pdf.js/Preview family behaves the same) confirmed the corrected set.
- A regression would silently mirror pages again; that is why the new test compares against
  `apply_orientation` instead of hand-written expectations.
