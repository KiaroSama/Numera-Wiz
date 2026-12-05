# Third-party notices and provenance

First-party Numera Wiz code is GPL-3.0-or-later. This repository preserves a
research corpus with reference documents under their own licenses. Numera
records the separate runtime dependency closure in Cargo.lock.

- FFmWiz source: GPLv3; original license in docs/research-pack/research_v2/sources/ffmwiz/.
- Standalone MuxCls: MIT; original copyright/license in
  docs/research-pack/research_v7/muxcls-sources/standalone/LICENSE.
  Shared selection/metadata behavior is translated into nw-domain::mux, with
  intentional fixes documented in the mandate and development specification.
- FilmCraft: MIT/Apache-2.0; original notices/licenses remain in the donor archive.
  Workspace/panel/shortcut behavior is a reference; donor DSP is not a media engine.
- `craft-libs` linked interchange crates use the MIT license reproduced
  below. Cargo resolves them at the same exact revision selected by FilmCraft
  for these format libraries. Numera uses them for interchange metadata.
  [Pinned craft-libs source](https://github.com/storytold/craft-libs/tree/dc6adc3fbd9cf39e4a8210f94106a5b0c3e26e17)
- EffectCraft, Vidonex, codecs/build sources and manuals: retained original
  notices/licenses in their respective archived directories and manifests.
- Numera Video Sub Finder (GPL-3.0-or-later) guides the WebVTT cue formatting and
  literal-text checks. [Pinned caption exporter](https://github.com/KiaroSama/Numera-Video-Sub-Finder/blob/4f96ee7fc53c391c9209a7c23d8842a5478598df/crates/core/src/export.rs) · [Donor license](https://github.com/KiaroSama/Numera-Video-Sub-Finder/blob/4f96ee7fc53c391c9209a7c23d8842a5478598df/LICENSE)
- FFmpeg manuals/source: corresponding GPL/LGPL license files are preserved in
  docs/vendor/ffmpeg/n9.0.2 and the original source archive. No FFmpeg binary is
  redistributed by this initial source commit; portable component closure remains
  an explicit implementation and release task.
Publishing a source archive does not establish native component binary licensing
closure. Each future package must carry corresponding source, configuration,
notices, dependency/SBOM records and exact artifact identity before release.

## craft-libs MIT license

MIT License

Copyright (c) 2026 ArtCraft Team and the craft-libs contributors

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

## Vazirmatn

Numera Wiz embeds the unmodified Vazirmatn Regular font in its desktop and
browser interfaces. The font is from upstream release v33.003. Its SHA-256 is
`b69fd4c680b8f3f225feabcc655a2c585d97627b8f5f5c0f9985e894069f3a56`.
[Pinned Vazirmatn source](https://github.com/rastikerdar/vazirmatn/tree/83629f877e8f084cc07b47030b5d3a0ff06c76ec)

```text
Copyright 2015 The Vazirmatn Project Authors (https://github.com/rastikerdar/vazirmatn)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```
