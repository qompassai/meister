# The Twine pipeline — hypertext fiction as a first-class estate output

**Status:** built and trial-proven, 2026-11-30 (VN-4 as ruled,
overruling the VN review's prototyping-only recommendation; the
build-ahead doctrine of the same morning is the commission's second
leg). Design of record for the pipeline; the trial report lives in
`~/workspace/vn-methods-review-20261130/TWINE-TRIAL-REPORT.md`.

## 1. What this is, and what it is not

The VN census (REVIEW.md §2.7) drew the boundary and it stands: a
Twine work manages a link graph over prose pages — no persistent
stage, no engine-owned presentation state, no VN reading state — so
a Twine title is **hypertext fiction, not a visual novel**. This
pipeline does not blur that line. It makes the hypertext form a
first-class estate output with the same discipline the VN pipelines
get: a source of record, a pinned compiler, a validator that fails
closed, a standard host, and a bridge toward the estate's story
data. A Twine title declares `host: twine` at birth (A17), with the
core waiver that records what it leaves behind (the lumen shared
core), exactly like every other foreign host.

## 2. Shape

```
story.twee ──validate──► meister-twine ──Tweego──► story.html
 (source of      │            │                        │
  record)        │            └─ bridge ─► story-data.bridge.json
                 │                                     (VN-2 projection)
                 └─ build ─► index.html (estate host shell)
                             manifest.json (pins + hashes)
```

- **Authoring source of record: Twee 3 text.** One `.twee` file per
  title, kept in the title's repo. The Twine editor's visual map is
  a fine sketching surface but is not the record; HTML exports are
  build artifacts, never source.
- **Compiler: Tweego 2.1.1**, pinned by SHA-256 (binary
  `7270b882…`, release archive `2ed11c3a…`), installed at
  `~/.local/share/meister/twine-toolchain/2.1.1-sugarcube-2.37.3/`.
  The CLI verifies both hashes before every compile and refuses an
  unpinned tool. (Tweego's `--version`/`--list-formats` print to
  stderr and exit 1; the verifier reads the text, not the code.)
- **Story format: SugarCube 2.37.3**, pinned by SHA-256 as its
  own artifact (format.js `64ccdac8…`; release archive
  `sugarcube-2.37.3-for-twine-2.1-local.zip`, `da00a8c1…`, from
  the SugarCube-2 project's v2.37.3 release), installed alongside
  the unchanged Tweego pin. Why SugarCube over Harlowe: the
  estate's host conventions need real state and save machinery —
  slot saves, autosaves, disk export, a bounded history — and
  SugarCube is the format that has them as designed features
  rather than add-ons; Harlowe's model (passage history as the
  reading model, no comparable save system) cannot carry the
  conventions in §4. Pin history: the pipeline originally shipped
  SugarCube 2.30.0 (2019), the version inside the pinned
  compiler's own archive, so one archive hash covered compiler +
  format; it was re-pinned to 2.37.3 on 2026-11-30 — the format
  as a separately hashed artifact, the compiler pin untouched —
  to retire the 2019 runtime and its pre-rewrite Save API, with
  the trial title rebuilt and the full gate re-run under the new
  pin. A format bump is a deliberate re-pin: new archive, new
  hashes, trial title rebuilt and re-verified.
- **Tooling home: the `meister-twine` CLI** in this repo
  (`src/bin/meister-twine.rs`). It is deliberately *not* MCP tools:
  the plan of record's pack rule is that genre packs are data plus
  emitters and add zero tools to the served surface. The CLI is
  the emitter-side tooling; meister's MCP surface is unchanged.

## 3. The validator (fail-closed, before any compile)

`meister-twine validate` parses the Twee subset the pipeline
supports and refuses, with typed codes: duplicate passages,
dangling link/goto/include targets, unreachable story passages,
malformed StoryData JSON, a missing or non-canonical IFID, a
format or format-version that differs from the pin, unbalanced
SugarCube block macros (`<<if>>` and kin), unterminated macros,
escaped passage names (outside the subset), and bound violations
(1 MiB source, 512 passages, 4096 links). Warnings (not refusals)
cover the state discipline: a variable assigned with no StoryInit
default, and a missing Story JavaScript passage. Lane law applies
before the source is read: `--origin-lane qompass` and
`--content-label sfw` are required; anything else is refused
untouched.

## 4. The host

The build's output directory is the shippable package:

| file | what it is |
|---|---|
| `index.html` | the estate host shell (below) — the entry point |
| `story.html` | the Tweego-compiled story, byte-for-byte as compiled |
| `story-data.bridge.json` | the VN-2 bridge projection (§5) |
| `manifest.json` | pins, source hash, output hashes, save convention — no timestamps, so twin builds are byte-identical |

The shell (`assets/twine-host-shell.html`) is a standard wrapper,
the same for every Twine title: a header carrying the title and
the form's honest label ("hypertext fiction · Twine / SugarCube"),
**Saves** and **Restart** controls wired to the story's own
SugarCube APIs inside the frame, a link to open the story alone,
and a footer with the IFID and the current passage name (polled
from the frame). It adds no runtime of its own and no external
assets.

**Save/state conventions** (what "the format supports" means,
made uniform): story state is declared in `StoryInit` with a
default for every variable; autosave is on for passages tagged
`autosave` (set in the title's Story JavaScript:
`Config.saves.autosave = ["autosave"]`); history is bounded
(`Config.history.maxStates`); saves are SugarCube browser saves
keyed by story title + IFID, with disk export from the Saves
dialog as the portable form. A title that needs more (named slot
schemes, settings) extends its Story JavaScript, not the shell.

**Distribution:** itch.io HTML5 (upload the whole directory, or a
zip of it; `index.html` is the entry point) or any static web
host. There is no Android/F-Droid route for a web artifact and
none is claimed.

## 5. The bridge to VN-2 (built, as a projection)

`meister-twine bridge` emits `story-data.bridge.json`: a
deterministic, loss-aware projection of the Twee graph into the
story-data shape the VN-2 ink-JSON interchange consumes —
passages as knot candidates (with a byte-exact name-mapping
table), wiki/link-macro links as choices with diverts, `<<goto>>`
as unconditional diverts, StoryInit `<<set>>` defaults as VAR
declarations with their initial expressions recorded verbatim,
and a `losses` list naming what is *not* translated (macro
semantics, presentation passages, save semantics, expression
evaluation). Its `status` field says plainly:
`loss-aware-projection-not-runnable-ink-json`. It is not
executable by the ink runtime and pretends to be nothing else;
VN-2's emitter/reader pair, built with M2 as ruled, is the
runnable form, and this projection is its specified input from
the Twine side.

## 6. Operating it

```sh
# verify the pinned toolchain
cargo run --bin meister-twine -- toolchain

# validate / bridge / build a title
cargo run --bin meister-twine -- validate --source TITLE.twee \
  --origin-lane qompass --content-label sfw
cargo run --bin meister-twine -- build --source TITLE.twee \
  --output-dir BUILD-DIR --origin-lane qompass --content-label sfw
```

Toolchain re-install (from the pinned artifacts): download
`tweego-2.1.1-linux-x64.zip` (SHA-256 `2ed11c3a…`) for the
`tweego` binary, and `sugarcube-2.37.3-for-twine-2.1-local.zip`
(SHA-256 `da00a8c1…`) for `storyformats/sugarcube-2/`; place both
under `~/.local/share/meister/twine-toolchain/2.1.1-sugarcube-2.37.3/`
in the layout the verifier expects. `MEISTER_TWINE_TOOLCHAIN`
overrides the location; `--toolchain` overrides it per run.
