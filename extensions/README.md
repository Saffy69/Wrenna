# Forge extensions for Wrenna

A pack is a reviewed JSON file that contributes plain text to the editor. Start with [Rust Field Kit](packages/forge.rust-tools/1.0.0.json), [Markdown Project Notes](packages/forge.markdown-team/1.0.0.json) or [Review Lab](packages/forge.review-lab/1.0.0.json). Browse all available packs in the [catalog](index.json).

- **Snippets** have a language and a completion prefix. In Rust, for example, `rsfreq` inserts a word-counting function.
- **Templates** start unsaved documents. You choose whether and where to save them.
- **Prompts** are editable drafts. Review the draft and add only the context you intend to share before sending it.

Installation applies across projects in your local Forge profile. Disable a pack to hide its contributions while keeping its installed version. Uninstall to remove it. Neither action changes text you already inserted.

## How downloads work

Browsing starts with a bundled snapshot or the last valid catalog saved on this device. An explicit refresh downloads [the production index](https://raw.githubusercontent.com/Saffy69/Wrenna/main/extensions/index.json). An install or update retrieves one versioned JSON file from the same GitHub repository. No sign-in is needed. GitHub receives a normal HTTPS request, including the requested path, IP address and Wrenna version. The extension client sends no project content, account credentials or analytics.

Wrenna checks the package length, SHA-256, schema, identity, version, compatibility, metadata and list of contributions before saving. The digest protects against a mismatched download. Trust in the catalog itself comes from the repository and HTTPS. Read a pack’s text before using it. Treat suggested code and prompts as material for review.

Refreshing leaves installed versions pinned. Updates require an explicit choice and keep disabled packs disabled. Failed downloads leave the previous version available offline. If a pack leaves the catalog, an existing installation can still be disabled or removed. The cache and packages live together in `extensions.sqlite` in the app data directory.

## Contribute a pack

[Suggest an extension](https://github.com/Saffy69/Wrenna/issues/new?template=extension.yml) with a concrete use case and an example. To contribute directly, fork the repository, make a branch and submit a [pull request](https://github.com/Saffy69/Wrenna/compare). Use content you have the right to distribute. Keep examples small, accurate and free of secrets or private paths.

1. Create `extensions/packages/publisher.name/1.0.0.json`. Start from the example below or copy one of the existing packs into a **new** directory. Save as UTF-8 with LF line endings.
2. Choose a stable, unique ID. Keep both the ID and the version identical in the file and its path. Include all three arrays, with an empty array for any contribution type you omit.
3. From the repository root, run the following commands with Python 3.11 or newer and the repository’s Rust toolchain.

```sh
python3 scripts/extension_index.py --write
python3 scripts/extension_index.py
cargo test --locked -p forge-extensions
```

4. Include the new package and regenerated index in your pull request. Explain how to try each action and what it should insert. The test suite validates the JSON and its catalog pins without executing package content.

Pull requests also check every published path against the target branch, including older versions and retired packs. To run that check locally with an up-to-date `origin/main`, run `python3 scripts/extension_index.py --base "$(git rev-parse origin/main)"`. If another pack landed first, update your branch and regenerate the index from the new base.

```json
{
  "schema": 1,
  "metadata": {
    "id": "example.notes",
    "version": "1.0.0",
    "min_forge": "1.0.0",
    "name": "Meeting Notes",
    "description": "Capture a decision and its owner in a Markdown note.",
    "author": "Example contributors",
    "license": "Apache-2.0",
    "category": "Markdown",
    "readme": "Use mddecision in a Markdown document, then fill in each field.",
    "changelog": "First version with a decision block."
  },
  "contributions": {
    "snippets": [
      {
        "title": "Record a decision",
        "language": "Markdown",
        "prefix": "mddecision",
        "body": "## Decision\n\n**Owner**\n\n**Reason**\n\n**Next check**"
      }
    ],
    "templates": [],
    "prompts": []
  }
}
```

### Format limits

The [Rust validator](../crates/extensions/src/manifest.rs) defines the complete schema. Sizes are in UTF-8 bytes. Unknown fields are rejected. Keep descriptions and instructions in plain text. Package files cannot provide installation commands, executable hooks, URLs to fetch, HTML views, template expansion or automatic AI requests.

| Field | Rule |
| --- | --- |
| ID | One dot separating two lowercase ASCII names, at most 64 bytes total. Begin each name with a letter. Digits and single internal hyphens are allowed. Avoid reserved Windows names. |
| Versions | Use stable `major.minor.patch` versions with no leading zeroes, prerelease or build suffix. Set `min_forge` to the minimum compatible Forge version. Wrenna 1.0.0 ships with Forge 1.0.0. |
| Metadata | Up to 64 bytes each for name and author, 240 for description, 32 for category, 2,048 for readme and 768 for changelog. |
| License | `Apache-2.0`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause` or `MPL-2.0`. Include any required attribution. |
| Pack | At most 64 KiB and 1–48 actions. Use a distinct title of up to 80 bytes for each action. |
| Snippet | Up to 4 KiB of body text. Start the prefix with an ASCII letter. Use letters, digits and underscores up to 32 bytes. Prefixes must be unique within a language in each pack. |
| Language | `Rust`, `TOML`, `Markdown`, `JavaScript`, `TypeScript`, `TSX`, `CSS`, `JSON`, `Go`, `C`, `CPP`, `Python` or `Plain Text`. |
| Template | Supply `title`, `name` and `body` up to 16 KiB. Use a unique base name with an extension, such as `release-notes.md`, up to 80 bytes. Use ASCII letters, digits, underscores, hyphens and dots. No paths or hidden files. |
| Prompt | Supply `title` and `body` up to 4 KiB. Write a self-contained draft without assuming access to a project or credentials. |

### Updating and reviewing

Published files are immutable, including whitespace. For any change, copy the previous package into a **new** version file in the same directory. Update the version, changelog and content. Keep every previous release intact. The generator selects the highest stable version per ID, computes size and SHA-256 from the exact file bytes, and advances the catalog revision when the listings change. Running it twice without changes produces identical output.

Reviewers should compare against the target branch and confirm that the diff only **adds** package files. Check attribution, license, compatibility and every text body, including prompts. Verify the package is useful without credentials, automatic execution or hidden dependencies. Run both checks above and confirm the catalog includes the intended version. Resolve stale revisions by regenerating on top of the latest target branch. To retire a pack, add its ID to `RETIRED` in the [generator](../scripts/extension_index.py) and regenerate. Keep the old files for users with pinned versions. The catalog supports up to 256 entries and 512 KiB.

Maintainers can run either of these explicit online smoke tests once the relevant GitHub branch serves the files. Each downloads the catalog and all compatible packages into a fresh temporary profile and verifies an offline reopen.

```sh
cargo test --locked -p forge-extensions github_validation -- --ignored
cargo test --locked -p forge-extensions github_main -- --ignored
```

The first test uses the fixed `codex/stable-validation` branch. Debug builds can opt in with the `forge-extensions/validation-catalog` feature, which uses a separate `extensions-validation.sqlite` database. Normal builds and production releases use `main`.
