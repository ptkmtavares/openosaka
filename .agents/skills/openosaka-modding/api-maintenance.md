# API maintenance

Update this skill in the same change as a public modding change, including a changed contract with no manifest bump. Compare the public surface before and after; do not infer coverage from the maximum API number alone.

| Change | Source to inspect |
|---|---|
| Manifest API and dependencies | [Manifest reader](../../../crates/openosaka-content/src/mods.rs), [`Mod-Manifest.md`](../../../docs/modding/Mod-Manifest.md) |
| Package members, conversion and validation | [Mod pack importer](../../../crates/openosaka-import/src/modpack/), [`Mod-Layout.md`](../../../docs/modding/Mod-Layout.md) and the format page |
| Prototypes, fields, sandbox and script calls | [Rules registry and reference generator](../../../crates/openosaka-rules/src/), [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md) and the runtime consumer |
| Authoring, packaging and diagnostics commands | [CLI source](../../../crates/openosaka-app/src/cli.rs), target binary help and [`Installing-Mods.md`](../../../docs/modding/Installing-Mods.md) |

1. Add or remove a route in [the skill index](SKILL.md) when an authoring task gains or loses a distinct workflow. Update the affected topic's decision or proof; keep field schemas and limits in the authoritative guide. If the skill needs no text change, record why in the change summary.
2. For public Luau changes, review the generated reference and its equality test in [reference.rs](../../../crates/openosaka-rules/src/reference.rs). Test acceptance of the current manifest and refusal of unsupported versions when the number changes. Maintain a real build/load proof and an in-game proof when the change only manifests after build.
3. Check every affected topic link and route a representative request through the index. A new prototype or format must have a clear destination, and a retired feature must no longer be offered as supported.
