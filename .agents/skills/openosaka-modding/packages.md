# Packages

Read [`Mod-Manifest.md`](../../../docs/modding/Mod-Manifest.md), [`Mod-Layout.md`](../../../docs/modding/Mod-Layout.md), [`Installing-Mods.md`](../../../docs/modding/Installing-Mods.md) and [`Limits-and-Safety.md`](../../../docs/modding/Limits-and-Safety.md). Use [`Your-First-Mod.md`](../../../docs/modding/Your-First-Mod.md) for the smallest working package.

- Set `mod.toml` at the source root with the target build's manifest API. Keep the ID stable across updates. Declare dependencies explicitly and place each enabled, built dependency before its consumer. An explicit dependency version is an exact match.
- Check the templates in `openosaka mod init --help` before making a starter. Resolve replacement names from `<content>/base/content.toml`; use the existing spelling, and distinguish replacement lookup from exact case-sensitive references in rules. A root README or license changes the source hash too.
- Use `mod add` for a fresh isolated installation. Use `mod update` to replace it from a working folder or ZIP, or `mod build <id>` after editing the installed source itself. A running game or wallpaper does not reload it. Let the CLI manage `.built` and recovery; it never needs a hand-edited built layer.
- Inspect `mod list` for stale, disabled or ignored entries, the intended base replacements and conflicts. Whole-model replacements discard patches below them. For a dependency or conflict test, recreate the intended `order.txt` through the CLI and test with the other packs enabled.
- Pack to a fresh output path. Inspect the archive root, asset set and license before sharing. For a mod profile, export the locked IDs, versions, hashes and order; the profile contains neither the sources nor saves. Install the matching sources before applying it.
