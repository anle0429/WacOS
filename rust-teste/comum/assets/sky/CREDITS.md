# Weather sky assets

## Procedural layers

The three PNGs are original, tileable opacity and lighting data generated for
WacOS. The red, green and blue channels encode independent masks. The renderer
reads them in WIC's BGR order, uploads single-channel A8 textures and supplies
the light, movement, color and coverage at draw time.

| Asset | Dimensions | Channels in BGR order |
| --- | --- | --- |
| `clouds.png` | 1536 × 576 | Cumulus density, direct light, thin vapor |
| `atmosphere.png` | 1024 × 448 | Shelf cloud, lower scud, light shafts |
| `detail.png` | 896 × 448 | Cirrus, precipitation curtain, edge ice |

Rebuild all three from `rust-teste` on Windows with
`cargo run --locked --release -p wacos-ferramentas --example cloud_atlas`.
Pass `-- <existing-directory>/clouds.png` to write a comparison set elsewhere.
The generator uses a fixed seed and Windows Imaging Component. It needs no
downloaded textures or third-party art.

## Photographic detail

The JPEGs are reframed and color-graded from the sky portions of [Poly Haven panoramas](https://polyhaven.com/hdris/pure-skies).
The source assets and these derivatives are available under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
The renderer uses `overcast.jpg`, `rain.jpg` and `snow.jpg` for fine structure
under the moving cloud layers. The other three images are retained for
provenance and are no longer embedded by Weather. [Poly Haven license](https://polyhaven.com/license)

| File | Source | Credit |
| --- | --- | --- |
| `clear.jpg` | [Pizzo Pernice (Pure Sky)](https://polyhaven.com/a/pizzo_pernice_puresky) | Andreas Mischok, Jarod Guest |
| `partly-cloudy.jpg` | [Kloofendal 48d Partly Cloudy (Pure Sky)](https://polyhaven.com/a/kloofendal_48d_partly_cloudy_puresky) | Greg Zaal, Jarod Guest |
| `overcast.jpg` | [Kloofendal Overcast (Pure Sky)](https://polyhaven.com/a/kloofendal_overcast_puresky) | Greg Zaal |
| `rain.jpg` | [Approaching Storm](https://polyhaven.com/a/approaching_storm) | Greg Zaal |
| `snow.jpg` | [Snow Field 2 (Pure Sky)](https://polyhaven.com/a/snow_field_2_puresky) | Sergej Majboroda, Jarod Guest |
| `night.jpg` | [Qwantani Moon Noon (Pure Sky)](https://polyhaven.com/a/qwantani_moon_noon_puresky) | Greg Zaal, Jarod Guest |
