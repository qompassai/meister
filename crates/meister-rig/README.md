# meister-rig

The `estate-rig/1` rig core inside meister (Qompass SFW game-maker
MCP), built under VTuber grill item 7 (Owner ruling 2026-12-28:
"adopt into torogao/ lumen/ ardor/ meister and any other mcp that
makes sense").

A native Rust rebuild of the iki mechanism (zeikar/iki, MIT —
format, validator, pixel-measurement auto-rigger, MCP surface
shape), in meister's idiom. Never a dependency on the TypeScript
code.

## What it carries

- `model` — the `estate-rig/1` format (on the `.iki` v1 contract,
  versioned as the estate's own): typed model, fail-fast
  path-qualified validator, deterministic writer. Load → save →
  load is lossless.
- `rig` — the deterministic measurement rigger over role-named,
  full-canvas transparent PNG layers (the core role set; the
  output shape of sumus C1 `layersplit/1`). Same layers in,
  byte-identical model JSON out.
- `render` — a deterministic CPU driven render for the pose gates
  and the MCP surface. It is NOT a replacement for a production
  renderer (lumen-live2d / torogao-live2d).
- `png` — a std-only PNG codec (the meister root package carries
  no PNG dependency; a from-scratch inflater was smaller than the
  dependency). Encode is stored-block zlib: lossless, not compact.

## Barred legs

No image-generation leg, no Gemini/hosted/paid leg in any form.
Drawn parts route to wai txt2img; cutting an existing picture
routes to sumus C1.

## Residuals

Upstream's rigPlan/patches/customParts/extraParameters/
extraPhysics and forearm/eye-set zoo are out of scope; atlas
quantisation is skipped (lossless PNG); the blink is a linear
eyelid fold, not upstream's crease-sampled lid; physics is
declared and validated but not stepped by the driven render
(poses are static parameter sets).
