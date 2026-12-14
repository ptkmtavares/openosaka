---
name: openosaka-writing
description: Use before writing or editing any text people read: README, CONTRIBUTING, docs/, other Markdown, code comments and rustdoc, CLI help, errors and warnings, wizard dialogs, menu and HUD strings, commit messages, narrative, captions, announcements and promotional copy.
---

# Writing for people in OpenOsaka

Write for the person and the moment. A sentence earns its place by informing, guiding, clarifying, evoking a feeling,
revealing a character or giving a passage its rhythm. Technical prose should be useful and precise; creative prose should
have a reason to exist beyond sounding appealing. Neither needs filler. One invented factual claim makes every true one
doubtful.

## Voice and register

OpenOsaka takes its personality from Osaka: observant, unassuming, curious, affectionate and occasionally peculiar. Its
cultural roots are the original game and Azumanga Daioh; its writing is not an imitation of Japanese syntax or a nostalgic
persona. For the broader creative philosophy, read `assets/brand/BRAND.md` when available. Use `openosaka-art-direction`
when words and other media share an artistic concept.

The project's voice is human, specific and comfortable with the ordinary. Humor can emerge from a concrete observation,
an unexpected turn or a well-placed pause. Emotion can emerge from the subject itself. Do not manufacture sweetness,
whimsy or sentiment in every sentence. The project can be serious, exuberant, matter-of-fact or poetic when appropriate.
Do not make Osaka the narrator unless the brief calls for it.

| Context | Register and purpose |
|---|---|
| Technical docs, CLI, diagnostics, comments | Direct, exact and useful. Personality is expressed through consideration for the reader, not decorative prose. |
| Functional UI | Short, natural, actionable. Clarity, state and recovery take priority over jokes. |
| README and feature presentation | Concrete, approachable, confident without corporate language. Connect a feature to an experience; keep the claims verifiable. |
| Announcements, editorial and promotional copy | Adjust rhythm, length and expressiveness to the occasion. Allow specific imagery, humor, narrative or quiet observation. |
| Fictional items, in-world copy and character writing | Follow the speaker, medium and intended world; distinguish invention from claims about the original. Preserve imported game strings. |
| Personal statements and project history | Respect the maintainer's own experience and voice. Do not invent feelings, memories, motives, quotes or biographical details. |

These are registers, not templates. Choose the voice for the actual text. A technical explanation need not mention Osaka;
a fictional TV advertisement may be deliberately over-the-top. Do not apply a fixed catchphrase, vocabulary or cadence to
all writing.

For example, if a feature synchronizes room lighting with local time, documentation might say `Synchronizes the room's
lighting with the local system time.` A presentation might say `When it gets dark outside, it gets dark in Osaka's room,
too.` The same fact supports two different purposes. These are illustrative drafts, not a feature verification or reusable
slogan. Prefer a new sentence specific to the current subject.


## Before you write

1. **Name the reader.** A player, a modder, a contributor or the maintainer. Identify what they came to do or experience, what they already know, and the register that fits. Use the terms of `GLOSSARY.md`, one word per concept.
2. **Read the neighbors.** The page, the module or the dialog you are editing, and the one before it. Preserve continuity where it matters; choose a different register for a different purpose. Avoid repeating
   information unnecessarily: link to it when appropriate.
3. **Get each factual claim from its source, in this change.** A factual claim without support stays out. Clearly scoped fictional or conceptual writing may invent within the brief; do not present it as a verified feature, original content or the maintainer's lived experience.

| Fact | Where it comes from |
|---|---|
| A command or flag | `openosaka <command> --help`, `crates/openosaka-app/src/cli.rs`; run it |
| A setting, its default and values | `crates/openosaka-config/src/keys/<section>.rs`, `openosaka config explain KEY` |
| Build requirements | `rust-toolchain.toml`, `Cargo.toml` (`rust-version`), `docs/play/Installing.md` |
| Version, license, tags | `Cargo.toml`, `LICENSE`, `git tag` |
| Platforms and what CI runs | `.github/workflows/` |
| How the game behaves | the code and a run through `openosaka debug`; never your memory of the original |
| What a feature does for the user | use it, or read the code that implements it |

   Numbers (counts, sizes, percentages, times) are measured now or left out. When a fact can go stale, link to its
   source instead of copying it.
4. **Say what you could not check** to the maintainer, in the handoff. Do not hide an unverified claim behind a hedge.
   Include uncertainty in the published text when it is a real, relevant property of the subject (for example, a documented limitation).

## Craft the text

For creative briefs, find the idea or observation before writing the line. Consider whether a single concrete detail,
a short narrative, an unusual juxtaposition or plain language conveys it best. Vary sentence length and rhythm on purpose.
Allow space for a moment to land. A passage that evokes a feeling need not explain that feeling or end in a moral.
If the words could promote any cozy game or any modern software, make them more specific to this subject.
Avoid generic nostalgia, forced cuteness, corporate slogans and repeated brand metaphors.

For functional and reference prose, follow these defaults:

- In evergreen reference material, describe the present. Keep transient novelty, history and plans out unless needed for
  compatibility or understanding. Release notes, migration guides, retrospectives and narrative work may need history;
  roadmaps may describe approved plans. Verify dates and distinguish intent from shipped behavior.
- Do not narrate the document ("this section explains", "the table below") or close a paragraph by repeating it.
- Say the point. State a claim directly instead of denying a claim nobody made ("not X but Y"). Keep a triad only when
  there are three things. Use "is" and "has", not "serves as" or "boasts".
- Headings are sentence case and name what the section holds. No bold labels on list items, no emoji, no decorative
  arrows.
- Instructions are imperative and complete: the exact command in a code block, then what the user sees.
- An error says what failed, with the value, key or path involved, and what to do. A warning starts with `warning:` and
  an error with `error:`, lowercase, on stderr.
- A dialog is one short question or one fact. Pick the buttons that answer it (OK and Cancel to go ahead, Yes, No and
  Cancel to choose) and never explain the buttons in the text.
- A comment says why, or a fact the code cannot show. It does not restate the line. A transcribed constant or field ends
  with `Source: <where in the original>`; with no known source, say `Role unknown. Source: ...`.
- Strings the original game shows are data, not prose. Do not edit them to match this guide.

## Editorial defaults and tells to avoid

Use the existing house conventions for repository prose and functional strings. Creative artifacts may deliberately vary
punctuation, typography, fragments, headings or layout to serve a voice or form; that is not a reason to add decoration to
ordinary documentation. Preserve literal strings, quotations, proper names and localization conventions when they require
otherwise. Rewrite weak sentences rather than relying on punctuation bans as a proxy for quality.

- An em dash, or an en dash that is not a range (`0–3`). Use a period, a comma, a colon or parentheses.
- Curly quotes. Use straight ones.
- Chatbot phrases: "I hope this helps", "let me know if", "great question", "let's dive", "in conclusion", and the like.
- Filler words: delve, seamless, leverage, pivotal, tapestry, testament, vibrant, meticulous, robust, holistic,
  streamline, cutting-edge, game-changer.
- An emoji or an arrow in a heading or a list item.
- Unsupported factual claims, empty sentences, evasive hedges and unapproved promises.

## README.md

The maintainer owns its voice. Without being asked, change only facts: a command, a requirement, the version, a link, a
list of pages. The opening, the reason the project exists, `AI assistance`, `Credits` and `License` change only when
the maintainer asks for it, and the reason the project exists is in the maintainer's own words, never in yours. The
README introduces the project and points to `docs/`; details go to `docs/` or `CONTRIBUTING.md`.

`release.yml` copies the README into every release archive and rewrites the prefixes `assets/brand/`,
`](CONTRIBUTING.md` and `](AGENTS.md` into links to the tag. Keep those link forms; link `docs/` pages by their
`https://ptkmtavares.github.io/openosaka/` address, which works outside the repository; `(LICENSE)` stays relative
because the archive ships it.

## Where it goes

- Players and modders: `docs/` (`docs/play/`, `docs/modding/`). Link pages by their `.md` name and list a new page in
  `docs/SUMMARY.md`.
- Contributors: `CONTRIBUTING.md`, `ARCHITECTURE.md`, `AGENTS.md`, the skills.
- Commit messages: a Conventional Commits subject, then why the change was made and how it was verified. Name what a
  player or a save would notice. No marketing.

## Before you finish

1. Reread in the chosen register. For functional prose, ask what the reader learns or can do. For creative prose, ask what
   each passage contributes to the idea, character, atmosphere or rhythm. Cut empty repetition, generic sentiment and
   forced personality; keep meaningful pauses, narrative beats and expressive language. Check the text in its destination
   (including layout, truncation and localization where relevant).
2. Check each fact against its source again, and run each command you wrote.
3. Run `cargo fmt --all` if you touched Rust.
