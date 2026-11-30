#!/usr/bin/env python3
"""Static (layer-1) validator for Dialogic-on-Godot VN projects.

Usage: validate.py PROJECT_DIR

Checks, without launching Godot:
  * project.godot wires the Dialogic autoload + editor plugin, and its
    dialogic/directories/* settings register every .dtl/.dch in the
    project (Dialogic resolves identifiers from those settings at
    runtime; they are written by the editor, so a project that was
    never editor-imported exports broken — this is the check that
    catches it).
  * every .dch parses as a Dialogic character resource with a
    display_name;
  * every .dtl: consistent indentation, unique labels, every `jump`
    target resolves (same-timeline label or timeline/label), and every
    text-event speaker resolves to a known character (identifier or
    display name). Dialogic itself auto-creates unknown speakers at
    runtime, so this layer is the authority for speaker errors.

Exit 0 = valid; exit 1 = one INVALID line per problem on stdout.
Stdlib only.
"""
import re
import sys
from pathlib import Path

# Line-leading tokens that are Dialogic events, not text. A line whose
# first token is one of these is never treated as a text event.
EVENT_KEYWORDS = {
    "join", "leave", "update", "jump", "label", "end", "wait", "call",
    "set", "signal", "clear", "background", "music", "sound", "voice",
    "style", "glossary", "save", "history", "comment", "choice",
    "text_input", "play", "stop", "show", "hide", "if", "elif", "else",
    "return", "breakpoint", "autoadvance", "autoskip",
}

SPEAKER_RE = re.compile(
    r'^(?P<name>"[^"]+"|[A-Za-z0-9_.\-]+)(?:\s*\([^)]*\))?:\s+(?P<text>\S.*)$'
)
LABEL_RE = re.compile(r"^label\s+(?P<label>\S+)\s*$")
JUMP_RE = re.compile(r"^jump\s+(?P<target>\S+)\s*$")


def fail(errors, where, msg):
    errors.append(f"INVALID {where}: {msg}")


def scan(project: Path, ext: str):
    out = []
    for path in sorted(project.rglob(f"*{ext}")):
        parts = set(path.parts)
        if "addons" in parts or ".godot" in parts:
            continue
        out.append(path)
    return out


def parse_project_settings(project: Path, errors):
    text = (project / "project.godot").read_text(encoding="utf-8")
    # The editor rewrites the autoload to a uid:// form; accept either.
    if not re.search(r'^Dialogic="\*(res://addons/dialogic/|uid://)', text, re.M):
        fail(errors, "project.godot", "Dialogic autoload not wired")
    if "addons/dialogic/plugin.cfg" not in text:
        fail(errors, "project.godot", "Dialogic editor plugin not enabled")
    dirs = {}
    for kind in ("dch", "dtl"):
        m = re.search(rf'{kind}_directory=\{{([^}}]*)\}}', text)
        entries = {}
        if m:
            for key, val in re.findall(r'"([^"]+)":\s*"([^"]+)"', m.group(1)):
                entries[key] = val
        dirs[kind] = entries
    return dirs


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    project = Path(sys.argv[1]).resolve()
    if not (project / "project.godot").is_file():
        print(f"INVALID {project}: no project.godot")
        return 1
    errors: list[str] = []
    dirs = parse_project_settings(project, errors)

    # --- characters -------------------------------------------------
    characters: dict[str, Path] = {}
    for path in scan(project, ".dch"):
        body = path.read_text(encoding="utf-8")
        rel = path.relative_to(project)
        if "addons/dialogic/Resources/character.gd" not in body:
            fail(errors, str(rel), "not a Dialogic character resource (@path)")
            continue
        m = re.search(r'"display_name":\s*"([^"]*)"', body)
        if not m or not m.group(1):
            fail(errors, str(rel), "missing display_name")
            continue
        characters[path.stem] = path
        characters[m.group(1)] = path
        registered = {v for v in dirs["dch"].values()}
        if f"res://{rel}" not in registered:
            fail(errors, str(rel),
                 "not registered in dialogic/directories/dch_directory "
                 "(run the editor import step)")

    # --- timelines --------------------------------------------------
    timelines: dict[str, Path] = {}
    labels: dict[str, set[str]] = {}
    jumps: list[tuple[str, int, str]] = []
    event_count = 0
    for path in scan(project, ".dtl"):
        rel = path.relative_to(project)
        if path.stem in timelines:
            fail(errors, str(rel),
                 f"duplicate timeline identifier {path.stem!r}")
        timelines[path.stem] = path
        registered = {v for v in dirs["dtl"].values()}
        if f"res://{rel}" not in registered:
            fail(errors, str(rel),
                 "not registered in dialogic/directories/dtl_directory "
                 "(run the editor import step)")
        file_labels: set[str] = set()
        labels[path.stem] = file_labels
        indent_unit = None
        for lineno, raw in enumerate(
                path.read_text(encoding="utf-8").splitlines(), 1):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            indent = raw[: len(raw) - len(raw.lstrip())]
            if indent:
                if indent_unit is None:
                    indent_unit = indent
                elif len(indent) % len(indent_unit) != 0 or \
                        indent != indent_unit * (len(indent) // len(indent_unit)):
                    fail(errors, f"{rel}:{lineno}",
                         "varying indentation (Dialogic infers one unit per file)")
            event_count += 1
            first = line.split(None, 1)[0].rstrip(":")
            if line.startswith("- "):
                continue  # choice; its block is validated as events
            if line.startswith("[") or line.startswith("\\"):
                continue  # shortcode-led event or escaped text
            m = LABEL_RE.match(line)
            if m:
                if indent:
                    fail(errors, f"{rel}:{lineno}", "label not at top level")
                if m.group("label") in file_labels:
                    fail(errors, f"{rel}:{lineno}",
                         f"duplicate label {m.group('label')!r}")
                file_labels.add(m.group("label"))
                continue
            m = JUMP_RE.match(line)
            if m:
                jumps.append((str(rel), lineno, m.group("target")))
                continue
            if first in EVENT_KEYWORDS:
                continue
            m = SPEAKER_RE.match(line)
            if m:
                name = m.group("name").strip('"')
                if name != "_" and name not in characters:
                    fail(errors, f"{rel}:{lineno}",
                         f"unknown speaker {name!r} (no .dch identifier or display_name)")

    # --- jump resolution ---------------------------------------------
    for rel, lineno, target in jumps:
        stem = Path(rel).stem
        if "/" in target:
            tl, _, lab = target.partition("/")
            if tl not in timelines:
                fail(errors, f"{rel}:{lineno}",
                     f"jump to unknown timeline {tl!r}")
            elif lab and lab not in labels[tl]:
                fail(errors, f"{rel}:{lineno}",
                     f"jump to unknown label {lab!r} in timeline {tl!r}")
        elif target not in labels[stem]:
            fail(errors, f"{rel}:{lineno}",
                 f"jump to unknown label {target!r}")

    for e in errors:
        print(e)
    if errors:
        print(f"STATIC INVALID problems={len(errors)}")
        return 1
    print(f"STATIC OK characters={len(scan(project, '.dch'))} "
          f"timelines={len(timelines)} events={event_count}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
