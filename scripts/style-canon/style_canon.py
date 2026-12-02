#!/usr/bin/env python3
"""style_canon.py — style-canon/1 loader + grammar->clip compiler (C-04).

Subcommands:
  load      CANON.json                 validate (fail-closed, named errors)
  propose   CANON.json                 family classification PROPOSAL only
  compile   CANON.json --out CLIP.json [--date YYYY-MM-DD]
                                       canon -> torogao-motion-clip/2
  evaluate  CLIP.json --out TAKE.json  clip/2 -> per-frame take (evaluator)
  canonize  --measurements M.json --ref ID --spirit S.json --beat B
            --face-arc F.json --out CANON.json   atlas sources -> canon
  autocorr  TAKE.json --channel NAME   dominant period of an evaluated
                                       channel series (round-trip check)

Performance-term semantics are atlas_convert.py's (BQ-6) exactly:
const / anchors (cosine) / cycles / base / derived_roll / clamp.
Determinism: pure functions of the input documents; no clocks except
the caller-supplied --date recorded in freeze blocks.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from pathlib import Path

CAMERA_CLASSES = {"static", "pan", "shake/handheld", "slow drift / mixed"}
REQUIRED = ["format", "canon_id", "origin_lane", "content_label", "source",
            "source_hashes", "measurement", "camera", "face_arc",
            "must_survive", "signature_motion", "performance",
            "classification", "freeze"]
CYCLE_R_FLOOR = 0.30  # atlas section 3: a cycle is reported only at r >= 0.30


class CanonError(Exception):
    def __init__(self, code: str, msg: str = ""):
        super().__init__(f"{code}: {msg}")
        self.code = code


# ------------------------------------------------------------------ loader

def canonical_bytes(doc: dict, minus: str | None = "freeze") -> bytes:
    d = {k: v for k, v in doc.items() if k != minus} if minus else dict(doc)
    return json.dumps(d, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=False).encode("utf-8")


def load_canon(path: Path, check_freeze: bool = True) -> dict:
    try:
        doc = json.loads(Path(path).read_text())
    except Exception as e:
        raise CanonError("SC1-E-FORMAT", f"unparseable JSON: {e}")
    if not isinstance(doc, dict):
        raise CanonError("SC1-E-TYPE:<root>", "document is not an object")
    for f in REQUIRED:
        if f not in doc:
            raise CanonError(f"SC1-E-MISSING-FIELD:{f}")
    for f in doc:
        if f not in REQUIRED:
            raise CanonError(f"SC1-E-UNKNOWN-FIELD:{f}")
    if doc["format"] != "style-canon/1":
        raise CanonError("SC1-E-FORMAT", repr(doc["format"]))
    m = doc["measurement"]
    if not isinstance(m, dict):
        raise CanonError("SC1-E-TYPE:measurement")
    cs, cr = m.get("cycle_s"), m.get("cycle_r")
    if cs is not None and (cr is None or cr < CYCLE_R_FLOOR):
        raise CanonError("SC1-E-CYCLE-FLOOR",
                         f"cycle_s={cs} claimed with cycle_r={cr}")
    cam = doc["camera"]
    if not isinstance(cam, dict):
        raise CanonError("SC1-E-TYPE:camera")
    if "zoom" in cam:
        raise CanonError("SC1-E-ZOOM-CLAIM",
                         "zoom is never measurable by the atlas method")
    if cam.get("class") not in CAMERA_CLASSES:
        raise CanonError("SC1-E-CAMERA-CLASS", repr(cam.get("class")))
    fa = doc["face_arc"]
    if fa is not None:
        if not isinstance(fa, dict) or fa.get("readable") is not True:
            raise CanonError("SC1-E-FACE-ESTIMATED",
                             "face_arc non-null requires readable=true; "
                             "NOT READABLE sources carry null, never estimates")
        for st in fa.get("stages", []):
            if st.get("estimated") is True:
                raise CanonError("SC1-E-FACE-ESTIMATED",
                                 f"stage {st.get('f_code')} marked estimated")
            band = st.get("aperture_band")
            if band and band[0] > band[1]:
                raise CanonError("SC1-E-RANGE", "aperture_band lo>hi")
    if not str(doc["must_survive"]).strip():
        raise CanonError("SC1-E-MUST-SURVIVE", "empty")
    perf = doc["performance"]
    reg = perf["rig"]["channels"]
    chans = perf["channels"]
    missing = [c for c in reg if c not in chans]
    extra = [c for c in chans if c not in reg]
    if missing or extra:
        raise CanonError("SC1-E-REGISTER",
                         f"missing={missing} extra={extra}")
    if int(perf["frames"]) <= 0 or int(perf["target_fps"]) <= 0:
        raise CanonError("SC1-E-RANGE", "frames/target_fps must be > 0")
    if cs is not None and perf.get("cycle_frames") is not None:
        want = round(cs * int(perf["target_fps"]))
        if abs(int(perf["cycle_frames"]) - want) > 1:
            raise CanonError("SC1-E-PERIOD-MISMATCH",
                             f"cycle_frames={perf['cycle_frames']} vs "
                             f"round({cs}*{perf['target_fps']})={want}")
    cl = doc["classification"]
    if cl.get("status") == "LOCKED" and not (cl.get("disposed_by")
                                             and cl.get("date")):
        raise CanonError("SC1-E-CLASSIFICATION-LOCKED",
                         "locked without a disposition record")
    if check_freeze:
        want = doc["freeze"].get("sha256")
        got = hashlib.sha256(canonical_bytes(doc)).hexdigest()
        if want != got:
            raise CanonError("SC1-E-FREEZE",
                             f"declared {want} != computed {got}")
    return doc


# ------------------------------------------------------- performance terms
# Semantics identical to atlas_convert.py (BQ-6); f may be a float here
# (the compiler's derivative probe), anchors/cycles are well-defined on
# reals with the same formulas.

def _anchors(f: float, pts: list) -> float:
    if f <= pts[0][0]:
        return float(pts[0][1])
    for (f0, v0), (f1, v1) in zip(pts, pts[1:]):
        if f <= f1:
            u = (f - f0) / (f1 - f0)
            u = 0.5 - 0.5 * math.cos(math.pi * u)
            return v0 + (v1 - v0) * u
    return float(pts[-1][1])


def _cycle_sum(f: float, cycles: list, s: float) -> float:
    total = 0.0
    for c in cycles:
        amp = float(c["amp"])
        prog = c.get("amp_progress")
        if prog is not None:
            amp *= prog[0] + (prog[1] - prog[0]) * s
        total += amp * math.sin(2.0 * math.pi * f / float(c["period"])
                                + float(c.get("phase", 0.0)))
    return total


def channel_value(spec: dict, f: float, n_frames: int) -> float:
    s = f / (n_frames - 1) if n_frames > 1 else 0.0
    if "derived_roll" in spec:
        d = spec["derived_roll"]
        fy = _anchors(f, d["fy_anchors"])
        value = (float(d["fy_ref"]) - fy) / float(d["fy_scale"])
        value += _cycle_sum(f, d.get("cycles", []), s)
    elif "anchors" in spec:
        value = _anchors(f, spec["anchors"])
        value += _cycle_sum(f, spec.get("cycles", []), s)
    elif "cycles" in spec or "base" in spec:
        value = float(spec.get("base", 0.0))
        value += _cycle_sum(f, spec.get("cycles", []), s)
    elif "const" in spec:
        value = float(spec["const"])
    else:
        raise CanonError("SC1-E-TERM", f"no performance term: {spec!r}")
    clamp = spec.get("clamp")
    if clamp is not None:
        value = max(float(clamp[0]), min(float(clamp[1]), value))
    return value


def _deriv(spec: dict, f: float, n: int) -> float:
    h = 0.5
    if f - h < 0:
        return (channel_value(spec, f + h, n) - channel_value(spec, f, n)) / h
    if f + h > n - 1:
        return (channel_value(spec, f, n) - channel_value(spec, f - h, n)) / h
    return (channel_value(spec, f + h, n)
            - channel_value(spec, f - h, n)) / (2 * h)


# ---------------------------------------------------------------- compiler

def key_frames_for(spec: dict, n: int) -> list[int]:
    frames = {0, n - 1}
    pts = None
    if "anchors" in spec:
        pts = spec["anchors"]
    elif "derived_roll" in spec:
        pts = spec["derived_roll"]["fy_anchors"]
    if pts:
        for a, b in zip(pts, pts[1:]):
            frames.add(int(a[0]))
            frames.add(int(round((a[0] + b[0]) / 2)))
        frames.add(int(pts[-1][0]))
    cycles = spec.get("cycles") or spec.get("derived_roll", {}).get(
        "cycles", [])
    if cycles:
        step = max(2, round(min(float(c["period"]) for c in cycles) / 4))
        frames.update(range(0, n, step))
    return sorted(frames)


def compile_canon(doc: dict, date: str) -> dict:
    perf = doc["performance"]
    n = int(perf["frames"])
    fps = int(perf["target_fps"])
    rig_hash = hashlib.sha256(json.dumps(
        perf["rig"], sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()
    channels = []
    for name in perf["rig"]["channels"]:
        spec = perf["channels"][name]
        kfs = key_frames_for(spec, n)
        keys = []
        for i, f in enumerate(kfs):
            last = i == len(kfs) - 1
            keys.append({
                "frame": f,
                "interp": "step" if last else "cubic",
                "value": channel_value(spec, float(f), n),
                **({} if last else
                   {"out_tangent": _deriv(spec, float(f), n)}),
                **({} if i == 0 else
                   {"in_tangent": _deriv(spec, float(f), n)}),
            })
        channels.append({"target": {"kind": "parameter", "name": name,
                                    "property": "value"},
                         "keys": keys})
    clip = {
        "format": "torogao-motion-clip/2",
        "name": f"style-canon/{doc['canon_id']}",
        "rate": {"num": fps, "den": 1},
        "range": {"start": 0, "end": n - 1},
        "rig": rig_hash,
        "channels": channels,
        "op_log": [{
            "seq": 0, "actor": "agent",
            "op": "compiled by style_canon.py (C-04 grammar->clip compiler) "
                  f"from style-canon/1 canon {doc['canon_id']} "
                  f"freeze {doc['freeze']['sha256']}",
            "session": "commission-C-04-20261130",
        }],
    }
    if perf.get("loop"):
        clip["loop"] = {"start": 0, "end": n - 1}
    clip["freeze"] = {
        "band": "tier2-1e-6",
        "compiler": "style_canon.py grammar->clip compiler (C-04)",
        "date": date,
        "sha256": hashlib.sha256(canonical_bytes(clip)).hexdigest(),
    }
    return clip


# ------------------------------------------------------- clip/2 evaluator
# Semantics of record (clip2-evaluator RECORD): segment-start interp;
# Hermite over frame-derivative tangents; end hold.

def eval_channel(keys: list, f: float) -> float:
    if f <= keys[0]["frame"]:
        return float(keys[0]["value"])
    for k0, k1 in zip(keys, keys[1:]):
        if k0["frame"] <= f < k1["frame"]:
            interp = k0.get("interp", "linear")
            v0, v1 = float(k0["value"]), float(k1["value"])
            if interp == "step":
                return v0
            dt = k1["frame"] - k0["frame"]
            u = (f - k0["frame"]) / dt
            if interp == "cubic":
                m0 = float(k0.get("out_tangent", 0.0))
                m1 = float(k1.get("in_tangent", 0.0))
                h00 = 2 * u**3 - 3 * u**2 + 1
                h10 = u**3 - 2 * u**2 + u
                h01 = -2 * u**3 + 3 * u**2
                h11 = u**3 - u**2
                return h00 * v0 + h10 * dt * m0 + h01 * v1 + h11 * dt * m1
            return v0 + (v1 - v0) * u  # linear / unknown reads linearly
    return float(keys[-1]["value"])


def evaluate_clip(clip: dict) -> dict:
    n = int(clip["range"]["end"]) + 1
    frames = []
    for f in range(n):
        frame = {}
        for ch in clip["channels"]:
            frame[ch["target"]["name"]] = [eval_channel(ch["keys"], f), 0.0]
        frames.append(frame)
    return {"format": "torogao-mimicry-take/1", "frames": frames}


def autocorr_period(values: list[float], min_lag: int, max_lag: int):
    """First autocorrelation peak (atlas section 3 shape), pure python."""
    n = len(values)
    mean = sum(values) / n
    var = sum((v - mean) ** 2 for v in values)
    if var <= 0:
        return None, 0.0
    best = (None, 0.0)
    for lag in range(min_lag, min(max_lag, n - 1) + 1):
        num = sum((values[i] - mean) * (values[i + lag] - mean)
                  for i in range(n - lag))
        r = num / var
        if best[0] is None or r > best[1]:
            best = (lag, r)
    return best


# --------------------------------------------------------------- classifier

def propose_family(doc: dict) -> dict:
    """PROPOSAL ONLY. Rules over measured fields; never locks anything."""
    m = doc["measurement"]
    cam = doc["camera"]["class"]
    basis: list[str] = []
    family = None
    if m["cycle_s"] is not None:
        period_src = m["cycle_s"] * m["source_fps"]
        if period_src <= 4:
            family = "local-seamless-micro-loops"
            basis.append(f"source period {period_src:.1f} frames <= 4")
        elif cam == "static" and 0.15 <= m["cycle_s"] <= 0.55:
            family = "local-cinematic-locked-3d"
            basis.append("camera static (locked) and cycle "
                         f"{m['cycle_s']:.2f}s inside the family's "
                         "0.150-0.550s phrase-cadence band")
            if doc["face_arc"]:
                basis.append("expression arc present: tempo/expression "
                             "carries the beat under a locked camera")
        else:
            family = "local-smooth-3d-interpolation"
            basis.append("continuous measured cycle, non-locked camera")
    else:
        family = "local-held-cel-animation"
        basis.append("no cycle at/above the r>=0.30 floor: hold economy "
                     "is the grammar")
    return {"status": "PROPOSED", "family": family, "basis": basis,
            "disposed_by": None,
            "note": "Tool proposal only (C-04 scope c). Locking is an "
                    "Owner/agent disposition act; the compiler never "
                    "reads this block."}


# ---------------------------------------------------------------- canonize

def canonize(args) -> dict:
    measurements = json.loads(Path(args.measurements).read_text())
    meas = measurements[args.ref]
    spirit = json.loads(Path(args.spirit).read_text())
    beat = spirit["beats"][args.beat]
    face_arc = json.loads(Path(args.face_arc).read_text())
    perf = {
        "rig": spirit["rig"],
        "target_fps": int(beat["fps"]),
        "frames": int(beat["frames"]),
        "loop": False,
        "channels": beat["channels"],
    }
    if beat.get("cycle_frames") is not None:
        perf["cycle_frames"] = round(float(beat["cycle_frames"]))
    doc = {
        "format": "style-canon/1",
        "canon_id": f"beat{args.beat}-{args.ref}",
        "origin_lane": "ntranch",
        "content_label": "nsfw",
        "source": {"kind": "atlas-clip", "ref_id": args.ref,
                   "atlas": "danbooru-recreation-20261102/ATLAS.md"},
        "source_hashes": {},  # filled by caller-side pin step (--pin)
        "measurement": {
            "duration_s": meas["duration"],
            "source_fps": meas["fps"],
            "source_frames": meas["frames"],
            "width": meas["width"],
            "height": meas["height"],
            "mean_abs_diff": meas["mean_abs_diff"],
            "peak_diff": meas["peak_diff"],
            "motion_centroid_mean": meas["motion_centroid_mean"],
            "cycle_s": meas["loop_period_s"],
            "cycle_r": meas["loop_peak_r"],
            "hold_economy": {
                "class": "full-cadence" if meas["loop_period_s"]
                         else "held",
                "basis": "derived at canonize time from measured cycle "
                         "presence (cycle r>=0.30) - a recorded "
                         "derivation, not a measurement",
            },
        },
        "camera": {"class": meas["camera"],
                   "shift_median_px": meas["shift_median_px"],
                   "shift_p90_px": meas["shift_p90_px"],
                   "consistency": meas["shift_consistency"]},
        "face_arc": face_arc,
        "must_survive": args.must_survive,
        "signature_motion": args.signature_motion,
        "performance": perf,
        "classification": {"status": "PROPOSED", "family": None,
                           "basis": [], "disposed_by": None},
        "freeze": {"sha256": "", "frozen_by": "commission-C-04",
                   "date": args.date},
    }
    doc["classification"] = propose_family(doc)
    doc["freeze"]["sha256"] = hashlib.sha256(
        canonical_bytes(doc)).hexdigest()
    return doc


# --------------------------------------------------------------------- CLI

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("load", "propose"):
        p = sub.add_parser(name)
        p.add_argument("canon", type=Path)
    p = sub.add_parser("compile")
    p.add_argument("canon", type=Path)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--date", default="2026-11-30")
    p = sub.add_parser("evaluate")
    p.add_argument("clip", type=Path)
    p.add_argument("--out", type=Path, required=True)
    p = sub.add_parser("autocorr")
    p.add_argument("take", type=Path)
    p.add_argument("--channel", required=True)
    p.add_argument("--min-lag", type=int, default=5)
    p.add_argument("--max-lag", type=int, default=60)
    p = sub.add_parser("canonize")
    p.add_argument("--measurements", type=Path, required=True)
    p.add_argument("--ref", required=True)
    p.add_argument("--spirit", type=Path, required=True)
    p.add_argument("--beat", required=True)
    p.add_argument("--face-arc", type=Path, required=True)
    p.add_argument("--must-survive", required=True)
    p.add_argument("--signature-motion", required=True)
    p.add_argument("--date", default="2026-11-30")
    p.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    try:
        if args.cmd == "canonize":
            doc = canonize(args)
            args.out.write_text(json.dumps(doc, indent=1) + "\n")
            print(f"canonized {doc['canon_id']} -> {args.out}")
            return 0
        if args.cmd == "evaluate":
            clip = json.loads(args.clip.read_text())
            take = evaluate_clip(clip)
            args.out.write_text(json.dumps(take))
            print(f"evaluated {len(take['frames'])} frames -> {args.out}")
            return 0
        if args.cmd == "autocorr":
            take = json.loads(args.take.read_text())
            series = [fr[args.channel][0] for fr in take["frames"]]
            diffs = [abs(b - a) for a, b in zip(series, series[1:])]
            lag, r = autocorr_period(diffs, args.min_lag, args.max_lag)
            print(json.dumps({"channel": args.channel,
                              "period_frames": lag, "r": r}))
            return 0
        doc = load_canon(args.canon)
        if args.cmd == "load":
            print(f"LOAD OK {doc['canon_id']} freeze "
                  f"{doc['freeze']['sha256'][:12]}")
        elif args.cmd == "propose":
            print(json.dumps(propose_family(doc), indent=1))
        elif args.cmd == "compile":
            clip = compile_canon(doc, args.date)
            args.out.write_text(json.dumps(clip, indent=1) + "\n")
            nk = sum(len(c["keys"]) for c in clip["channels"])
            print(f"compiled {doc['canon_id']}: "
                  f"{len(clip['channels'])} channels, {nk} keys -> "
                  f"{args.out} freeze {clip['freeze']['sha256'][:12]}")
        return 0
    except CanonError as e:
        print(f"REFUSED {e}", file=sys.stderr)
        return 3


if __name__ == "__main__":
    sys.exit(main())
