# Menu fonts

Subsets of two OFL 1.1 families, embedded by `src/fonts.rs`. The weight 500 face is the game's own
(`openosaka-content/fonts/`, which the shop's cards are composed in too); the others are here:

| File | Source | Weight |
| --- | --- | --- |
| `rounded-700.ttf` | M PLUS Rounded 1c Bold | 700 |
| `rounded-800.ttf` | M PLUS Rounded 1c ExtraBold | 800 |
| `rounded-900.ttf` | M PLUS Rounded 1c Black | 900 |
| `code-700.ttf` | M PLUS 1 Code, `wght=700` instance | 700 |

The upstream fonts are M PLUS Rounded 1c (<https://github.com/google/fonts/tree/main/ofl/mplusrounded1c>) and M PLUS 1
Code (<https://github.com/google/fonts/blob/main/ofl/mplus1code/MPLUS1Code%5Bwght%5D.ttf>), both under the SIL Open Font
License 1.1 (`OFL-MPLUSRounded1c.txt`, `OFL-MPLUS1Code.txt`). The commands below make the four files here again from the
upstream TTFs.

The Rounded weights keep Basic Latin, Latin-1, Latin Extended-A, general punctuation, the arrows and shapes the menu
draws, kana, CJK punctuation, full-width forms and the kanji of the menu labels; `code-700.ttf` keeps only the Latin
ranges. `src/fonts.rs` ends every family with the weight 500 face, so a kanji missing from a bold face or from the code
face is drawn in weight 500. Add a kanji used by a menu label to `T` below and make the three bold faces again.

To make the files again (fontTools 4.69):

```sh
fonttools varLib.instancer "MPLUS1Code[wght].ttf" wght=700 -o mplus1code-700.ttf
L="U+0020-007E,U+00A0-017F,U+2010-2027,U+2030-203B,U+2190-2193,U+2212,U+25A0-25CF"
U="$L,U+3000-30FF,U+FF01-FF60,U+FFE0-FFE6"
T="環境設定改造表示窓画面描画動作音操作壁紙詳細円"
for w in Bold:700 ExtraBold:800 Black:900; do
  fonttools subset "MPLUSRounded1c-${w%:*}.ttf" --unicodes="$U" --text="$T" --output-file="rounded-${w#*:}.ttf"
done
fonttools subset mplus1code-700.ttf --unicodes="$L" --output-file=code-700.ttf
```
