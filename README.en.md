# Hanga: carve a 3D scene into woodblocks and print it on washi

[日本語](README.md) | **English**

Hanga (版画, "print") is a renderer that does not aim for realism. It turns a Blender scene into a Japanese woodblock print, in one of two styles:
*nishiki-e* (錦絵), color prints built up from layers of Edo-period pigments, and black-and-white prints made from a single block. It runs inside Blender as a render engine add-on.

| Color (*nishiki-e*) | Black and white |
|---|---|
| ![Snowy stone steps and a vermilion shrine gate under an indigo night sky, printed in color](docs/ishidan-nishikie.jpg) | ![The same scene from one black block, with only the parts lit by the lanterns carved away](docs/ishidan-shiro.jpg) |
| ![A traveler in a straw hat on a road through cedars, against a sunset sky, printed in color](docs/sugi-nishikie.jpg) | ![The same scene shown by rays spreading from a low sun, black trunks and long shadows on the road](docs/sugi-shiro.jpg) |

Each row is the same Blender scene. Only the style and settings differ (version 0.20.4).

[![Animation of a morning at sea: the blocks are printed one after another on white paper, then the waves roll in, the sailboats rock and the sun rises](docs/oki-no-asa.webp)](https://kamemamo.github.io/hanga/oki-no-asa.mp4)

*Morning Offshore* is a short animation in the color style. The blocks are laid down one by one, and then the picture starts to move. Every frame is made only by carving and printing. Click it for a larger video.

This page is an overview. The [Japanese README](README.md) explains each feature in detail.
The [manual](https://kamemamo.github.io/hanga/) shows all 66 settings with pictures printed at different values. It is in Japanese only.

## The one rule

**Never paint a pixel. Every picture is made only from blocks and printing.**

1. **Look** (`src/view.rs`): for each pixel, find only which surface is there and how far away it is. Lighting is computed only for shadows and for the black-and-white style.
2. **Carve** (`src/carve.rs`): trace the edges of surfaces to make the key block (the ink lines), and divide the surfaces among four color blocks.
   Each block carries a single pigment, and the only way to vary its tone is *bokashi*, a hand-wiped gradation. Areas too small to carve are merged into their neighbors.
3. **Print** (`src/suri.rs`, `src/ink.rs`): layer the pigments on paper with the Kubelka–Munk equations, using absorption and scattering at each wavelength.
   Then add wood grain, marks from the *baren* (the rubbing pad), paper texture and misregistration. Each of these can be set to 0.

## Install and use

You need an Apple Silicon Mac and Blender 4.2 or later. It has been tested only on Blender 5.3.1.

1. Download `hanga-0.20.4.zip` from [Releases](https://github.com/kamemamo/hanga/releases). To build it from source, run `./addon/build.sh`; the zip goes into `dist/`.
2. In Blender, open **Edit > Preferences > Get Extensions**, open the menu at the top right, choose **Install from Disk**, and pick the zip.
3. In the render properties, set the render engine to **Hanga（木版画）**, press **絵具の色をそのまま出す** ("show the pigment colors as they are"), and press F12.

The Rendered viewport works too. It shows a rough draft while you move and a finished print when you stop. The finished preview is carved a little less finely than F12, so small details of the lines differ.

- Shade and shadows follow the first Sun light. Without one, the light comes from the upper left of the camera.
- Curves with no thickness become ink lines directly, which is useful for power lines or rain. In the black-and-white style, rain modeled as long thin faces is cut as the same kind of line and casts no shadow, as long as "Carve outlines" is off for its material.
- In the black-and-white style, large, bright, rounded things such as faces are cut as plain areas of white and black, without shading lines. Eyes, noses, and mouths on them keep their original shapes (since 0.20.3; 0.20.4 fixes faces falling back to shading lines on large paper).
- Materials normally pick the closest of 16 block combinations by themselves. You can turn this off and choose the blocks by hand.

## Panel names

Hanga's interface is **in Japanese only**. These are the main settings.

| Where | Label | What it is |
|---|---|---|
| Render > 摺り (Printing) | 作風 | Style: 錦絵 (color) or 白黒の木版 (black and white) |
| | 摺り | Pigment preset, such as evening, night or all-indigo |
| | 空 | Sky: bare paper, evening, day or night |
| | 色版 1–4 / 濃さ / 力 | Pigment of each color block / amount / rubbing pressure |
| | 何枚目の摺り | Which impression from the same blocks, from 1 to 10,000 |
| | 1 枚ごとの違い | Variation from one impression to the next |
| | 版木の古び | Aging of the stored blocks |
| Render > 彫り (Carving), color | 線の抑揚 | Brush-like swelling and tapering of the lines |
| | 色を分ける | Give neighboring areas different colors |
| | 自動のぼかし | Automatic gradation |
| | 落ちる影 | Cast shadows |
| | 彫り線の量 | Amount of lines that follow the form |
| Render > 彫り (Carving), black and white | 刀の幅 | Width of the carving tool |
| | 黒の量 / 影の中の明るさ | Overall amount of black / brightness inside shadows |
| | 明暗の対比 / 光の筋 | Light-against-dark contrast / rays from the sun or moon |
| | 強弱 / 手前の荒さ | Clusters of black and white on broad surfaces / coarser carving in the foreground |
| | このコマの明暗にそろえる | Match every frame to the light and dark of this frame, for animation |
| Render > 彫り (Carving), both styles | 線の太さ | Line width |
| | 霞 | Bands of drifting mist |
| | 浮世絵の遠近 | Ukiyo-e perspective: larger foreground, smaller distance, taller mountains |
| | 版を書き出す先 | Folder for saving the blocks and the printing steps as PNG files |
| | SVG を書き出す | Export the carved blocks of the current frame as an SVG file |
| Render > 紙と手ざわり (Paper and texture) | 木目 / ばれん / 紙の目 / 版ずれ | Wood grain / baren marks / paper texture / misregistration |
| Material > 版（Hanga） | 色から版を選ぶ | Choose the blocks from the material color (color only) |
| | 輪郭を彫る / 陰の版を重ねる | Carve outlines / overprint a shade block (color only) |
| | ぼかし / 彫り線 | Gradation (color only) / lines that follow the form |
| | 裏を透かす | Show what is directly behind, as with a paper screen |
| | 刀 / 質感 | Carving tool / texture (leaves, needles, bark, stone), for black and white |
| | 波を彫る | Carve waves, for water surfaces with real wave geometry |
| Object > 吹抜屋台（Hanga） | 屋根を外す | Remove the roof to show the room from above, as in old picture scrolls |

## What it can do

- **15 pigments**, including Prussian blue, indigo, dayflower blue, safflower red, red lead, orpiment and shell white. Dyes let the layer below show through; mineral powders cover it when printed thickly.
- **Wear.** Choose which impression you want. Later impressions have broken lines, filled-in gaps and worn patches. The damage belongs to the blocks, so it grows in the same places.
- **Aging.** Splits along the grain, wormholes and crumbled edges, separate for each block.
- **Black-and-white carving.** There are no grays. Brightness comes only from the width and spacing of the cuts, whose direction follows the shapes and the light. Three kinds of chisel are used.
- **Waves.** Flowing lines follow the height of the water, with deep indigo in the troughs and bare paper on the crests.
- **SVG export.** Color prints become one layer per block; black-and-white prints become a black board with each white cut as a shape on top. Wood grain and paper texture are left out.
- **Picture-making conventions.** Bands of mist, ukiyo-e perspective and removed roofs change the scene itself, so lines and shadows stay consistent.

## Animation

Keyframes on the impression number or the aging make the blocks wear out over time. For moving scenes:

- **Color:** turn off 色から版を選ぶ for each material and choose its blocks by hand. Otherwise colors can switch partway through. When carving waves, set the line spacing (線の間隔) above 0.
- **Black and white:** press このコマの明暗にそろえる on a normally lit frame. This keeps still objects from being recarved whenever something else moves.
- If the camera moves, black-and-white cuts still rearrange from frame to frame.

## Limitations

- Image and node textures are averaged into one color per material.
- Not supported: transparency, motion blur and panoramic cameras. Point and area lights have no effect in the color style.
- In animations, brush-line swelling and black-and-white cuts can change between frames.
- The pigment absorption curves are estimates based on commonly known features, not measurements. The presets named after the Meiwa and Tenpō eras do not reproduce any particular print, and fading over time is not modeled.
- How impression number and age translate into damage was set by eye, not measured from real blocks.

## Without Blender

`cargo run --release` draws a small scene written in the code, a bridge at dusk, into `out/`.
`target/release/hanga iromihon <output.png>` prints a chart of the pigments (rows) at five pressures (columns).

Code comments and commit messages are in Japanese.

## License

**GPL-3.0-or-later**. See [LICENSE](LICENSE). [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) (explanations in Japanese) lists the bundled libraries with their notices.
