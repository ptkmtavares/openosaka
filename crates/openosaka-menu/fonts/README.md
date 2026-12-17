# Menu fonts

Subsets of two OFL 1.1 families, embedded by `src/fonts.rs`:

| File | Source | Weight |
| --- | --- | --- |
| `rounded-500.ttf` | M PLUS Rounded 1c Medium | 500 |
| `rounded-700.ttf` | M PLUS Rounded 1c Bold | 700 |
| `rounded-800.ttf` | M PLUS Rounded 1c ExtraBold | 800 |
| `rounded-900.ttf` | M PLUS Rounded 1c Black | 900 |
| `code-700.ttf` | M PLUS 1 Code, `wght=700` instance | 700 |

The upstream fonts are M PLUS Rounded 1c (<https://github.com/google/fonts/tree/main/ofl/mplusrounded1c>) and M PLUS 1
Code (<https://github.com/google/fonts/blob/main/ofl/mplus1code/MPLUS1Code%5Bwght%5D.ttf>), both under the SIL Open Font
License 1.1 (`OFL-MPLUSRounded1c.txt`, `OFL-MPLUS1Code.txt`). The commands below make the five files here again from the
upstream TTFs.

`rounded-500.ttf` keeps Basic Latin, Latin-1, Latin Extended-A, general punctuation, the arrows and shapes the menu
draws, kana, CJK punctuation, full-width forms, the 2,965 JIS X 0208 level-1 kanji and the kanji of the menu labels.
The other Rounded weights keep the same set without the level-1 kanji, and `code-700.ttf` keeps only the Latin ranges.
`src/fonts.rs` ends every family with `rounded-500`, so a kanji missing from a bold face or from the code face is drawn
in weight 500. Add a kanji used by a menu label to `T` below and make the three bold faces again.

To make the files again (fontTools 4.69):

```sh
python3 -c "print(''.join(c for c in map(chr, range(0x4E00, 0xA000)) if len(c.encode('euc_jp', 'ignore')) == 2 and 0xB0 <= c.encode('euc_jp')[0] <= 0xCF))" > jis1.txt
fonttools varLib.instancer "MPLUS1Code[wght].ttf" wght=700 -o mplus1code-700.ttf
L="U+0020-007E,U+00A0-017F,U+2010-2027,U+2030-203B,U+2190-2193,U+2212,U+25A0-25CF"
U="$L,U+3000-30FF,U+FF01-FF60,U+FFE0-FFE6"
T="環境設定改造表示窓画面描画動作音操作壁紙詳細円"
fonttools subset MPLUSRounded1c-Medium.ttf --unicodes="$U" --text-file=jis1.txt --text="$T" --output-file=rounded-500.ttf
for w in Bold:700 ExtraBold:800 Black:900; do
  fonttools subset "MPLUSRounded1c-${w%:*}.ttf" --unicodes="$U" --text="$T" --output-file="rounded-${w#*:}.ttf"
done
fonttools subset mplus1code-700.ttf --unicodes="$L" --output-file=code-700.ttf
```
