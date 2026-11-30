# The Glass Observatory — Twine pipeline trial title

An original SFW hypertext miniature, written to prove the estate
Twine pipeline end to end (VN-4 as ruled, 2026-11-30). Thirteen story
passages, one stateful branch: the brass key taken (or left) at the
Dome Landing decides whether the Star Cabinet opens, and the two
routes reach different endings.

Build it with the pipeline CLI from the meister repo root:

```sh
cargo run --bin meister-twine -- build \
  --source examples/twine/glass-observatory/story.twee \
  --output-dir /tmp/glass-observatory-build \
  --origin-lane qompass --content-label sfw
```

The output directory is the shippable web package: `index.html`
(the estate host shell), `story.html` (the compiled story),
`story-data.bridge.json` (the VN-2 interchange projection), and
`manifest.json` (hashes and pins). The trial report lives with the
VN review records, not here.
