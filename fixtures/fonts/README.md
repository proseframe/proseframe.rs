# Fixture fonts

Font files the public crates may ship. Everything here is under the **SIL
Open Font License 1.1**, which permits redistribution inside this
repository, so a checkout of it can render a page without the reader
fetching anything. `OFL.txt` beside this file is the licence of Noto Serif
and Noto Sans Mono; `OFL-NotoSerifHebrew.txt` and `OFL-NotoNaskhArabic.txt`
are the same licence with each project's copyright line.

`crates/proseframe-cosmic` and proseframe's egui front end read these files
and nothing else: no system font scan, no face from another crate's
assets. That is what makes a rendered page the same on two machines.
proseframe's `gpui::fonts::load_fonts` registers the same files, so Noto
is also the GPUI view's default face.

## Why Noto

The Noto superfamily covers most of the world's writing systems under one
licence and one set of design conventions. The Latin/Greek/Cyrillic builds
set the fixtures' text; a Hebrew and an Arabic face set right-to-left text
in the storybook's right-to-left story, from the same family and the same
licence rather than from a second source with second terms.

## The files

The zips are the official `notofonts` builds; the faces are the static,
unhinted TrueType instances inside them (`<Family>/unhinted/ttf/`).

Reading family — **Noto Serif**, release `NotoSerif-v2.015`,
<https://github.com/notofonts/latin-greek-cyrillic/releases/download/NotoSerif-v2.015/NotoSerif-v2.015.zip>

| file | SHA-256 |
|---|---|
| `NotoSerif-Regular.ttf` | `a15cfbbc1539d707115111d672d590a3d70d4f74b4c0a315956da20ae19a14e1` |
| `NotoSerif-Italic.ttf` | `c4b3c971741ecdb40f5a443bce754e8fe91efe761b6ea10c92be7c3597cdadc4` |
| `NotoSerif-Bold.ttf` | `24ad531e6b05ddad8c3d89572d2c93eb86a6b74e652ce7ee3c3e171de68e84c3` |
| `NotoSerif-BoldItalic.ttf` | `1bc4f86502eaa368718f6192bee022ea9a703d5af1c18b7d291212657b63074a` |

Code family — **Noto Sans Mono**, release `NotoSansMono-v2.014`,
<https://github.com/notofonts/latin-greek-cyrillic/releases/download/NotoSansMono-v2.014/NotoSansMono-v2.014.zip>

| file | SHA-256 |
|---|---|
| `NotoSansMono-Regular.ttf` | `87f8ce0522a6c99b743ee5fc75b4073cfdd575639119672828b7b9944b65b4f4` |
| `NotoSansMono-Bold.ttf` | `1100772b2f79c102402a1011df5e2226517d0f40ac553a25fb12fdbad8c11b85` |

Hebrew — **Noto Serif Hebrew**, release `NotoSerifHebrew-v2.004`,
<https://github.com/notofonts/hebrew/releases/download/NotoSerifHebrew-v2.004/NotoSerifHebrew-v2.004.zip>

| file | SHA-256 |
|---|---|
| `NotoSerifHebrew-Regular.ttf` | `193c639291b424c66c9074d2dfa21c985b5fbceda545603f8745ca1a9f8951cc` |
| `NotoSerifHebrew-Bold.ttf` | `17d5d36e529ff991b99a90439b0d6b2e1a24ad3b125393063265f4acd5b545e7` |

Arabic — **Noto Naskh Arabic**, release `NotoNaskhArabic-v2.021`,
<https://github.com/notofonts/arabic/releases/download/NotoNaskhArabic-v2.021/NotoNaskhArabic-v2.021.zip>

| file | SHA-256 |
|---|---|
| `NotoNaskhArabic-Regular.ttf` | `c34fdbd98af4dbc45ca192a23d2eeb77032add83086f5fe32957d23b3f36b221` |
| `NotoNaskhArabic-Bold.ttf` | `380ac34b249d336e1a43c21053df440594e1e3db8f75fabd4d85b649ca1ea4c6` |

Verify with `shasum -a 256 fixtures/fonts/*.ttf`.

The family names the files report — what a shaper is asked for — are
`Noto Serif`, `Noto Sans Mono`, `Noto Serif Hebrew` and `Noto Naskh Arabic`.

## Replacing or adding a face

Take it from an official release of a family under a licence that allows
redistribution, keep the static instance rather than the variable one (a
golden page must not depend on how a shaper instantiates an axis), record
the release, the URL and the SHA-256 above, and re-bless the golden pages:
every rendered page changes when a face does.
