# 借りたライブラリとライセンスの一覧

Hanga そのもののライセンスは **GPL-3.0-or-later** です（全文は [LICENSE](LICENSE)）。
この一覧には、描画プログラムに組み込まれる、ほかの人が作ったライブラリの著作権表示とライセンス文を載せます。
配るときは、この一覧と LICENSE を必ず付けます（`addon/build.sh` がアドオンの zip に入れます）。
`Cargo.lock` を変えたら `python3 tools/licenses.py` で作り直します。

<!-- ここから下は tools/licenses.py が作る。手で直さない -->

## 1. Rust のライブラリ

アドオンの `bin/hanga` に入るものです。「選んだもの」は、いくつかのライセンスから選べるときに Hanga が使う方です。

| ライブラリ | 版 | ライセンス | 選んだもの |
|---|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | MIT |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | MIT |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | MIT |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | MIT |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 | MIT |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | MIT |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | MIT |
| either | 1.19.0 | MIT OR Apache-2.0 | MIT |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | MIT |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | MIT |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | MIT |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | MIT |
| png | 0.18.1 | MIT OR Apache-2.0 | MIT |
| rayon | 1.12.0 | MIT OR Apache-2.0 | MIT |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 | MIT |
| simd-adler32 | 0.3.10 | MIT | MIT |
| zlib-rs | 0.6.9 | Zlib | Zlib |

**Rust の標準ライブラリ**（1.99.1）: Apache-2.0 OR MIT（MIT を選ぶ）。Copyright (c) The Rust Project Developers（https://thanks.rust-lang.org ）。文字の表（`library/core/src/unicode`）は Unicode-3.0、Copyright © 1991-2024 Unicode, Inc.。下の crate も含みます（使われずに消えるものもあります）。このほか、addr2line（Copyright (c) 2016-2018 The gimli Developers）・object（Copyright (c) 2015 The Gimli Developers）を使います。どちらも Apache-2.0 OR MIT です（MIT を選ぶ）。

| ライブラリ | 版 | ライセンス | 選んだもの |
|---|---|---|---|
| cfg-if | 1.0.4 | MIT OR Apache-2.0 | MIT |
| gimli | 0.34.0 | MIT OR Apache-2.0 | MIT |
| hashbrown | 0.12.3 | MIT OR Apache-2.0 | MIT |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | MIT |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 | MIT |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | MIT |
| libc | 0.2.184 | MIT OR Apache-2.0 | MIT |
| libc | 0.2.189 | MIT OR Apache-2.0 | MIT |
| memchr | 2.8.0 | Unlicense OR MIT | MIT |
| rustc-demangle | 0.1.28 | MIT/Apache-2.0 | MIT |

## 2. Rust のライブラリの著作権表示とライセンス文

同じ文はまとめています。「（作者）」は、ライセンス文の中に著作権者の名前がないので、crate の作者の欄を写したものです。

### MIT（1）

- **adler2 2.0.1**: Jonas Schievink, oyvindln（作者）
- **bitflags 2.13.2**: Copyright (c) 2014 The Rust Project Developers
- **cfg-if 1.0.5**: Copyright (c) 2014 Alex Crichton
- **crc32fast 1.5.6**: Copyright (c) 2018 Sam Rijs, Alex Crichton and contributors
- **crossbeam-deque 0.8.8**: Copyright (c) 2019 The Crossbeam Project Developers
- **crossbeam-epoch 0.9.21**: Copyright (c) 2019 The Crossbeam Project Developers
- **crossbeam-utils 0.8.23**: Copyright (c) 2019 The Crossbeam Project Developers
- **either 1.19.0**: Copyright (c) 2015
- **fdeflate 0.3.7**: The image-rs Developers（作者）
- **flate2 1.1.11**: Copyright (c) 2014-2026 Alex Crichton
- **miniz_oxide 0.8.9**: Copyright 2013-2014 RAD Game Tools and Valve Software / Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC / Copyright (c) 2017 Frommi / Copyright (c) 2017-2024 oyvindln
- **miniz_oxide 0.9.1**: Copyright 2013-2014 RAD Game Tools and Valve Software / Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC / Copyright (c) 2017 Frommi / Copyright (c) 2017-2024 oyvindln
- **png 0.18.1**: Copyright (c) 2015 nwin
- **rayon 1.12.0**: Copyright (c) 2010 The Rust Project Developers
- **rayon-core 1.13.0**: Copyright (c) 2010 The Rust Project Developers
- **simd-adler32 0.3.10**: Copyright (c) [2021] [Marvin Countryman]
- **cfg-if 1.0.4（標準ライブラリの中）**: Copyright (c) 2014 Alex Crichton
- **gimli 0.34.0（標準ライブラリの中）**: Copyright (c) 2015 The Rust Project Developers
- **hashbrown 0.12.3（標準ライブラリの中）**: Copyright (c) 2016 Amanieu d'Antras
- **hashbrown 0.15.5（標準ライブラリの中）**: Copyright (c) 2016 Amanieu d'Antras
- **hashbrown 0.16.1（標準ライブラリの中）**: Copyright (c) 2016 Amanieu d'Antras
- **hashbrown 0.17.1（標準ライブラリの中）**: Copyright (c) 2016 Amanieu d'Antras
- **libc 0.2.184（標準ライブラリの中）**: Copyright (c) The Rust Project Developers
- **libc 0.2.189（標準ライブラリの中）**: Copyright (c) The Rust Project Developers
- **memchr 2.8.0（標準ライブラリの中）**: Copyright (c) 2015 Andrew Gallant
- **rustc-demangle 0.1.28（標準ライブラリの中）**: Copyright (c) 2014 Alex Crichton

```text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

### Zlib（1）

- **zlib-rs 0.6.9**: (C) 2024 Trifecta Tech Foundation

```text
This software is provided 'as-is', without any express or implied
warranty. In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.

2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.
```

### Unicode-3.0（標準ライブラリの文字の表）

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```
