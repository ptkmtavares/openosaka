---
name: openosaka-writing
description: Use before writing or editing any text people read: README, CONTRIBUTING, docs/, other Markdown, code comments and rustdoc, CLI help, errors and warnings, wizard dialogs, menu and HUD strings, commit messages.
---

# Writing for people in OpenOsaka

A sentence earns its place by giving the reader a fact they lack and can act on. Text that sounds right and says nothing
is the failure to avoid: it costs the reader time, and one invented claim makes every true one doubtful.

## Before you write

1. **Name the reader.** A player, a modder, a contributor or the maintainer. Say what they came to do and write only
   what helps them do it. Use the terms of `GLOSSARY.md`, one word per concept.
2. **Read the neighbors.** The page, the module or the dialog you are editing, and the one before it. Match their
   voice, and do not repeat what they already say: link to it.
3. **Get each fact from its source, in this change.** A claim without a source stays out.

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
4. **Say what you could not check** to the maintainer, in the chat. Do not write it into the text as a hedge.

## How to write it

- Describe the present. No history ("used to", "now", "was replaced"), no "new" or "recently", no plans. History is for
  the commit message.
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

## Tells to avoid

Rewrite the sentence; do not decorate it.

- An em dash, or an en dash that is not a range (`0–3`). Use a period, a comma, a colon or parentheses.
- Curly quotes. Use straight ones.
- Chatbot phrases: "I hope this helps", "let me know if", "great question", "let's dive", "in conclusion", and the like.
- Filler words: delve, seamless, leverage, pivotal, tapestry, testament, vibrant, meticulous, robust, holistic,
  streamline, cutting-edge, game-changer.
- An emoji or an arrow in a heading or a list item.
- A fact with no source, history, a sentence that says nothing, a hedge, a promise.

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

1. Reread every sentence you wrote and ask what the reader now knows that they did not. Delete the sentence if the
   answer is nothing.
2. Check each fact against its source again, and run each command you wrote.
3. Run `cargo fmt --all` if you touched Rust.
