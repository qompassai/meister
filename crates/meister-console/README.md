# meister-console — meister's hand surface

The console a human drives meister with, over meister's own MCP
(dual-usability rewrite #2, census row M4). It spawns the
`meister` server as a child and speaks the modern-era
(`2026-07-28`) stdio protocol through a typed facade — the same
tools, the same store, the same lane gates as any MCP client.
There is no forked logic and no second write path: this crate
contains no game rules; every behaviour lives in the server.

Two presentations, one command grammar:

- **Line mode** (`--line`, or whenever stdin is not a
  terminal): commands on stdin, JSON results on stdout. A
  session is a script; the exit code is non-zero if any command
  failed.
- **Full-screen mode** (`--screen`, or on a terminal): a
  project list, the last result, and the same command line.

```console
$ meister-console --server /path/to/meister --store /path/to/store
meister> create demo "Demo" godot puzzle
meister> rate demo esrb Everyone
meister> preflight demo google-play
meister> quit
```

Object-shaped arguments ride `@file.json` tokens (the file's
JSON is the argument body); `call <tool> <json>` reaches any
tool with raw arguments — the hand surface hides nothing the
code surface can do. Writes carry the lane provenance envelope
(`--origin-lane`, `--content-label`); the server's gate judges
them like any other lane's.

Run `help` inside the console for the full grammar. Build with
`cargo build --release` in this directory (a detached workspace;
meister's root package is untouched).
