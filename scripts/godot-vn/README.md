# scripts/godot-vn — Dialogic-on-Godot VN tooling

Design: `docs/GODOT-VN-PIPELINE.md`. Pin: `dialogic-pin.env`
(Dialogic 2.0-alpha-20, Godot ≥ 4.5; estate Godot 4.7.2).

```sh
# 1. install the pinned addon into a title project
scripts/godot-vn/install-dialogic.sh path/to/project

# 2. gate it (editor import + static layer + engine layer)
scripts/godot-vn/validate.sh path/to/project

# 3. export through the slipway Godot route
scripts/godot-vn/export.sh path/to/project Linux out/game.x86_64
scripts/godot-vn/export.sh path/to/project Android out/game.apk
```

Reference project: `examples/godot-vn/night-ferry/` (copy it as a new
title's starting point; it intentionally ships without `addons/` —
step 1 installs the pin).
