# Third-party notices

Genetic is distributed under the MIT License (see [`LICENSE`](LICENSE)). It includes material from the projects below. Their licenses apply to that material.

## Archify

Genetic reuses the SVG markup, CSS styles, text metrics and hover highlighting of [Archify](https://github.com/tt-a1i/archify), version 2.17.0-dev.1. The styles in `assets/style.css` and the script in `assets/hover.js` are adapted copies; the markup and text metrics in `src/svg.rs`, `src/lines.rs` and `src/text.rs` are rewritten in Rust. Much of it has been rewritten since; what is adapted from Archify is the styles of the diagrams, the SVG markup with its classes and attributes, the text metrics and the hover highlighting.

Archify is licensed under the MIT License:

```
MIT License

Copyright (c) 2026 tt-a1i (Archify)
Copyright (c) 2025 Cocoon AI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## JetBrains Mono

`assets/fonts.css` embeds subsets of the [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) variable font as served by Google Fonts. `assets/jetbrains-mono.ttf` is the variable font of the official JetBrains Mono 2.304 release with its weight axis limited to 400–800; the engine cuts it to the characters of a picture. Copyright 2020 The JetBrains Mono Project Authors. The font is licensed under the SIL Open Font License 1.1, which names no Reserved Font Name; the full license text is kept in `assets/fonts-license.txt`. A generated SVG is a document made with the font: it carries the subsets or the glyphs its text needs and a short notice — the copyright line, the name of the license and the address `https://openfontlicense.org` — not the full text.

## Clicker Script

`assets/credit.svg` is the signature of the credit in the corner of a picture: the text `shadrenkov/genetic` set in [Clicker Script](https://fonts.google.com/specimen/Clicker+Script) and turned once into one path; a picture carries that path, not the font. The font came from Google Fonts' repository, `ofl/clickerscript/ClickerScript-Regular.ttf`. Copyright (c) 2012 by Brian J. Bonislawsky and Jim Lyles DBA Astigmatic (AOETI). The font is licensed under the SIL Open Font License 1.1; the license file served beside it, kept in `assets/clicker-script-license.txt`, names the Reserved Font Name "Mouse Memoirs", another font of the same foundry — a reservation that binds only modified versions of a font, while the signature is a drawing made with it.

## Node pictures

`docs/examples/pictures/` contains drawings made for Genetic; they are original and covered by the license of the repository.

## Brand icons

`assets/brands/` contains product logos used only to identify technologies in diagrams. Their inclusion does not imply sponsorship, endorsement or affiliation. All product names, logos and brands are the property of their respective owners and remain subject to their trademark policies and brand guidelines; you are responsible for making sure your use is permitted.

- SVG icons come from [Simple Icons](https://github.com/simple-icons/simple-icons), whose collection is released under [CC0 1.0](https://github.com/simple-icons/simple-icons/blob/develop/LICENSE.md). CC0 for the collection does not grant rights to the marks themselves; see the Simple Icons [disclaimer](https://github.com/simple-icons/simple-icons/blob/develop/DISCLAIMER.md). Recorded individual licenses: Apache Kafka — [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0), subject to the [ASF trademark policy](https://www.apache.org/foundation/marks/); JavaScript — [MIT](https://github.com/voodootikigod/logo.js/blob/1544bdeed6d618a6cfe4f0650d04ab8d9cfa76d9/LICENSE); Markdown — [CC0 1.0](https://github.com/dcurtis/markdown-mark).
- PNG icons (`apache-apisix.png`, `cube.png`, `redpanda.png`, `tilt.png`) come from the products' own websites. Apache APISIX is a trademark of the Apache Software Foundation.
