# The SFW game catalogue

One JSON file per entry, schema `meister-game-catalogue/1`. This is
the catalogue the `meister-catalog-tui` crate browses: SFW
game-making entries only (Bloch lane law — nothing crosses from the
other lane's catalogue, in either direction).

Entry kinds:

- `title` — a shipped or in-production SFW title, the worked
  example of its stack.
- `pack` — a meister genre pack (`packs/<slug>/pack.json`); the
  entry's `pack` field names the pack slug a project picks at
  scaffolding.
- `pipeline` — a meister pipeline (Twine, Godot VN, Ren'Py VN)
  that turns canon story data into a title on a foreign host.

Fields:

- `genres` — slugs from the genre vocabulary in meister's README
  ("Genre categories"): action, adventure, educational, fighting,
  narrative, platformer, puzzle, rhythm, roguelike, role_playing,
  shooter, simulation, strategy.
- `animation` — the estate medium list: `2d`, `3d`, `live2d`,
  `pixel_sprite`, `cel`, `composite`. Empty means the entry has no
  animation surface of its own (content packs, hypertext) — it is
  never a claim of "all of them".
- `stack.class` — `single` (exactly one language) or `hybrid`
  (two or more, with `purpose` naming what the pairing is for).
  The class is checked against the language list at load: a
  mislabelled entry fails the whole catalogue load, closed.
- `stack.targets` — where titles on this stack ship (desktop,
  android, web, ...).

Entries are added by adding a file. An entry is a claim about the
estate, so it names its `source` (the repo or document of record)
and only states what that source supports.
