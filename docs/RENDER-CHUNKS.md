# The render-chunk stage contract

`meister-render-task/1` / `meister-render-queue/1` — the stage
contract for chunked rendering, landed ahead of the render
queue's formalization (OpenToonz walk Item 12, Owner-ruled
2026-12-01). The contract code is `src/render.rs`; the operator
surface is the `meister-render` CLI (`src/bin/meister-render.rs`).

## Shapes

A **task** names one frozen artefact and one frame range:

```json
{
  "format": "meister-render-task/1",
  "task_id": "aino1-frames-0-12",
  "artefact": { "kind": "frozen-clip", "path": "…/aino1.mp4",
                "freeze_hash": "<sha256 of the artefact's bytes>" },
  "range": { "start": 0, "end": 12 },
  "seed": 7,
  "output": { "dir": "frames", "pattern": "frame-{frame:04}.png" },
  "chunk_frames": 4,
  "executor": ["sh", "lane.sh", "{start}", "{end}", "{out_dir}", "{artefact}"],
  "origin_lane": "qompass", "content_label": "sfw", "evidence": "…"
}
```

- `range` is end-exclusive. `output.pattern` supports `{frame}`,
  `{frame:04}`, `{frame:06}`. Relative `artefact.path` and
  `output.dir` resolve against the queue file's directory.
- `executor` is the adapter binding: an argv template for
  whichever primo render lane executes a chunk (Blender lane,
  ffmpeg frame lane, lumen stage — the contract is back-end
  agnostic). Placeholders: `{artefact}`, `{start}`, `{end}`,
  `{count}`, `{out_dir}`, `{seed}`.
- A task is a Meister record: lane law applies from birth
  (`lane::check_fields` decides; anything but born
  qompass/SFW-with-evidence is refused).

A **queue** (`meister-render-queue/1`) is the state document —
tasks plus their chunks. Each **chunk** is
`{ chunk_id: "<task>#<index>", range, status, attempts,
failure?, result? }` with status `queued | running | done |
failed`. A chunk result lists every frame of its range with the
frame file's SHA-256, plus a manifest hash over that list. The
queue file is the only state; status is read from it, never
from logs.

## Laws

- **Freeze before render.** The artefact is re-hashed and
  compared to `freeze_hash` before enqueue mutates any state
  and again before any chunk dispatches. Mismatch →
  `render_freeze_hash_mismatch`, nothing changes.
- **Exact tiling.** Chunk ranges tile the task range with no
  gaps or overlaps; the census runs at enqueue and in `verify`.
- **One-way transitions.** `queued → running → done | failed`;
  `failed → queued` only via `redispatch`. A `done` chunk can
  never be dispatched again — its recorded result is the
  checkpoint (job-guards: success is the artefact's presence,
  not the runner's exit code), so re-dispatching a failed chunk
  provably re-renders nothing already completed.
- **Failures are data.** A failed chunk carries
  `{ code, reason }` (executor exit + stderr tail, budget
  exhaustion, missing frame files) on the chunk itself.

## Operator surface (`meister-render`)

Every command answers with one JSON document. Mutating commands
require `--origin-lane qompass --content-label sfw`, refused
before any file is touched; read-only commands need no flags.

| Command | Effect |
|---|---|
| `enqueue --queue Q --task T.json` | Freeze-verify, split, record. |
| `status --queue Q [--task ID]` | Queue state / one task + summary, as JSON. |
| `dispatch --queue Q --chunk ID [--budget-secs N]` | Execute one queued chunk as a named, guarded job (default budget 1200 s): freeze re-verified, executor run under the budget, frames hashed into the result. Writes the job's `STATUS.md` (`jobs/<task>/<chunk>/` beside the queue) in the job-guards vocabulary with exactly one terminal line per attempt outcome. |
| `redispatch --queue Q --chunk ID` | Return one failed chunk to `queued`. |
| `verify --queue Q [--task ID]` | Census: artefact hashes, tiling, and every recorded frame re-hashed against the files on disk. |

Exit codes: 0 success; 1 the operation ran and failed (a chunk
dispatch failure, a verify census failure); 2 a refusal (lane,
contract, or usage), with the typed code in the JSON.

## Trial of record

2026-12-01, on primo: the light-show footage artefact
`aino1.mp4` (SHA-256 `6ca854f1…`, 1171 frames) rendered through
the ffmpeg frame-lane binding, frames 0..12 as three 4-frame
chunks vs one single-shot chunk. Chunk #1 was planted to fail
(sentinel file): it failed as data (`executor_exit`, planted
reason kept), re-dispatched, and completed on attempt 2. All
12 per-frame SHA-256s are identical between the chunked and
single-shot queues, and chunk #0's queue record is byte-identical
before and after chunk #1's failure and re-dispatch. Evidence:
`~/.local/share/pax/meister-chunk-20261201/trial/` on primo;
full record in the OpenToonz adaptation programme's
`ITEM12-RECORD.md`.
