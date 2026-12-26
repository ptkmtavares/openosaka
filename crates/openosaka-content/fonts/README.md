# Game font

`rounded-500.ttf` is a subset of M PLUS Rounded 1c Medium (<https://github.com/google/fonts/tree/main/ofl/mplusrounded1c>),
under the SIL Open Font License 1.1 (`OFL-MPLUSRounded1c.txt`). `src/font.rs` embeds it: the TV shop's cards and the
speech balloons are composed in it (`openosaka-render`) and the menu draws its text in it (`openosaka-menu`).

It keeps Basic Latin, Latin-1, Latin Extended-A, general punctuation, the arrows and shapes the menu draws, `★`, kana,
CJK punctuation, full-width forms, the 2,965 JIS X 0208 level-1 kanji and the kanji of the menu labels. Add a kanji used
by a menu label to `T` below and to the command of the other weights (`openosaka-menu/fonts/README.md`).

To make the file again (fontTools 4.69):

```sh
python3 -c "print(''.join(c for c in map(chr, range(0x4E00, 0xA000)) if len(c.encode('euc_jp', 'ignore')) == 2 and 0xB0 <= c.encode('euc_jp')[0] <= 0xCF))" > jis1.txt
U="U+0020-007E,U+00A0-017F,U+2010-2027,U+2030-203B,U+2190-2193,U+2212,U+25A0-25CF,U+2605,U+3000-30FF,U+FF01-FF60,U+FFE0-FFE6"
T="環境設定改造表示窓画面描画動作音操作壁紙詳細円"
fonttools subset MPLUSRounded1c-Medium.ttf --unicodes="$U" --text-file=jis1.txt --text="$T" --output-file=rounded-500.ttf
```
