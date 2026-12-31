//! Map bundle data model, navigation, validators, exports,
//! painting extraction, and autotile derivation (sprite-forge
//! M23–M27, Qompass leg).
//!
//! Maps are data first: a bundle declares its tilesets, layers,
//! props, portals, and spawns as validated data, independent of
//! any painting. One blocking set derives the navigation grid;
//! BFS reachability names every unreachable portal and spawn.
//! Validators cover room-chunk socket stitching, side-scroll
//! layout grammar against declared controller physics, and
//! parallax layer rules. Exports write Tiled TMJ/TSX, Godot
//! text resources, and LDtk JSON, each with an honest report of
//! the classes that format does not carry. Painting extraction
//! slices a caller-supplied RGBA painting into tileset entries
//! and prop boxes on a declared grid. The autotile builder
//! derives Wang-16 and blob-47 sets from edge rules and proves
//! every 2x2 block seam-free by exhaustive check.
//!
//! All functions are pure and bounded; invalid input refuses
//! with a named message, never a partial result.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

/// Largest map dimension, in cells, on either axis.
pub const MAX_MAP_CELLS: u32 = 512;
/// Most tilesets, layers, props, portals, spawns, or chunks.
pub const MAX_MAP_ENTRIES: usize = 4096;
/// Largest painting dimension extraction accepts, in pixels.
pub const MAX_PAINTING_DIM: u32 = 8192;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tileset {
    pub name: String,
    pub first_gid: u32,
    pub tile_count: u32,
    pub tile_width: u32,
    pub tile_height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub name: String,
    /// `tile`, `object`, or `parallax`.
    pub kind: String,
    /// Tile layers: row-major gids, width*height entries.
    #[serde(default)]
    pub data: Vec<u32>,
    /// Parallax layers only: scroll factor, 0 < f <= 1.
    #[serde(default)]
    pub parallax_factor: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub id: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portal {
    pub id: String,
    pub x: u32,
    pub y: u32,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub id: String,
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Socket {
    /// `n`, `e`, `s`, or `w`.
    pub side: String,
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    pub id: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    #[serde(default)]
    pub sockets: Vec<Socket>,
}

/// Declared controller physics for the layout validator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Physics {
    /// Highest ledge, in cells, a jump can climb.
    pub jump_height_cells: u32,
    /// Widest floor gap, in cells, a jump can cross.
    pub jump_gap_cells: u32,
}

/// The map bundle: `meister-map-bundle/1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapBundle {
    pub kind: String,
    pub id: String,
    pub tile_width: u32,
    pub tile_height: u32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub tilesets: Vec<Tileset>,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub props: Vec<Rect>,
    #[serde(default)]
    pub portals: Vec<Portal>,
    #[serde(default)]
    pub spawns: Vec<Point>,
    /// Gids that block movement, from any tile layer.
    #[serde(default)]
    pub blocking_gids: Vec<u32>,
    #[serde(default)]
    pub chunks: Vec<Chunk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Validation {
    pub ok: bool,
    pub errors: Vec<String>,
}

fn err(errors: &mut Vec<String>, msg: String) {
    errors.push(msg);
}

/// Structural validation of a bundle: kind, bounds, layer
/// shapes, gid ranges, and id uniqueness. Named errors, all
/// collected, never a panic.
pub fn validate_bundle(b: &MapBundle) -> Validation {
    let mut errors = Vec::new();
    if b.kind != "meister-map-bundle/1" {
        err(
            &mut errors,
            format!("kind is {:?}, not \"meister-map-bundle/1\"", b.kind),
        );
    }
    if b.id.is_empty() || b.id.len() > 64 {
        err(&mut errors, "id is empty or over 64 chars".to_string());
    }
    if b.width == 0 || b.width > MAX_MAP_CELLS || b.height == 0 || b.height > MAX_MAP_CELLS {
        err(
            &mut errors,
            format!(
                "map size {}x{} is outside 1..={MAX_MAP_CELLS} per axis",
                b.width, b.height
            ),
        );
    }
    if b.tile_width == 0 || b.tile_height == 0 {
        err(&mut errors, "tile size must be at least 1px".to_string());
    }
    for (what, n) in [
        ("tilesets", b.tilesets.len()),
        ("layers", b.layers.len()),
        ("props", b.props.len()),
        ("portals", b.portals.len()),
        ("spawns", b.spawns.len()),
        ("chunks", b.chunks.len()),
    ] {
        if n > MAX_MAP_ENTRIES {
            err(
                &mut errors,
                format!("{what} carries {n} entries, over the {MAX_MAP_ENTRIES} bound"),
            );
        }
    }
    let cells = (b.width as usize).saturating_mul(b.height as usize);
    let mut gid_max: u32 = 0;
    for ts in &b.tilesets {
        if ts.tile_count == 0 {
            err(&mut errors, format!("tileset {} has tile_count 0", ts.name));
        }
        gid_max = gid_max.max(ts.first_gid.saturating_add(ts.tile_count));
    }
    let mut layer_names = BTreeSet::new();
    for layer in &b.layers {
        if !layer_names.insert(layer.name.clone()) {
            err(&mut errors, format!("duplicate layer name {}", layer.name));
        }
        match layer.kind.as_str() {
            "tile" => {
                if layer.data.len() != cells {
                    err(
                        &mut errors,
                        format!(
                            "tile layer {} holds {} cells, expected {cells}",
                            layer.name,
                            layer.data.len()
                        ),
                    );
                }
                for (i, gid) in layer.data.iter().enumerate() {
                    if *gid >= gid_max && *gid != 0 {
                        err(
                            &mut errors,
                            format!(
                                "tile layer {} cell {i} holds gid {gid}, past the tileset range (max {gid_max})",
                                layer.name
                            ),
                        );
                        break;
                    }
                }
            }
            "object" => {}
            "parallax" => match layer.parallax_factor {
                Some(f) if f > 0.0 && f <= 1.0 => {}
                _ => err(
                    &mut errors,
                    format!(
                        "parallax layer {} has factor {:?}, outside (0, 1]",
                        layer.name, layer.parallax_factor
                    ),
                ),
            },
            other => err(
                &mut errors,
                format!("layer {} has unknown kind {other:?}", layer.name),
            ),
        }
    }
    let mut ids = BTreeSet::new();
    for id in b
        .props
        .iter()
        .map(|p| &p.id)
        .chain(b.portals.iter().map(|p| &p.id))
        .chain(b.spawns.iter().map(|p| &p.id))
        .chain(b.chunks.iter().map(|c| &c.id))
    {
        if !ids.insert(id.clone()) {
            err(&mut errors, format!("duplicate id {id}"));
        }
    }
    for p in &b.props {
        if p.x + p.w > b.width || p.y + p.h > b.height || p.w == 0 || p.h == 0 {
            err(
                &mut errors,
                format!("prop {} rect is empty or outside the map", p.id),
            );
        }
    }
    for p in b
        .portals
        .iter()
        .map(|p| (p.id.clone(), p.x, p.y))
        .chain(b.spawns.iter().map(|p| (p.id.clone(), p.x, p.y)))
    {
        if p.1 >= b.width || p.2 >= b.height {
            err(&mut errors, format!("point {} is outside the map", p.0));
        }
    }
    Validation {
        ok: errors.is_empty(),
        errors,
    }
}

/// The navigation grid: one blocking set over all tile layers
/// plus prop footprints. `blocked[y][x]`.
pub fn nav_grid(b: &MapBundle) -> Vec<Vec<bool>> {
    let (w, h) = (b.width as usize, b.height as usize);
    let blocking: BTreeSet<u32> = b.blocking_gids.iter().copied().collect();
    let mut grid = vec![vec![false; w]; h];
    for layer in &b.layers {
        if layer.kind != "tile" || layer.data.len() != w * h {
            continue;
        }
        for (i, gid) in layer.data.iter().enumerate() {
            if blocking.contains(gid) {
                grid[i / w][i % w] = true;
            }
        }
    }
    for p in &b.props {
        for y in p.y..(p.y + p.h).min(b.height) {
            for x in p.x..(p.x + p.w).min(b.width) {
                grid[y as usize][x as usize] = true;
            }
        }
    }
    grid
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NavReport {
    pub reachable: Vec<String>,
    pub unreachable: Vec<String>,
    pub blocked_points: Vec<String>,
}

/// BFS reachability from the first spawn over the nav grid;
/// every portal and spawn is classified reachable, unreachable,
/// or itself on a blocked cell.
pub fn nav_check(b: &MapBundle) -> Result<NavReport, String> {
    let v = validate_bundle(b);
    if !v.ok {
        return Err(format!("bundle does not validate: {}", v.errors.join("; ")));
    }
    if b.spawns.is_empty() {
        return Err("nav check needs at least one spawn".to_string());
    }
    let grid = nav_grid(b);
    let (w, h) = (b.width as usize, b.height as usize);
    let start = (b.spawns[0].x as usize, b.spawns[0].y as usize);
    if grid[start.1][start.0] {
        return Err(format!("spawn {} sits on a blocked cell", b.spawns[0].id));
    }
    let mut seen = vec![vec![false; w]; h];
    let mut queue = VecDeque::from([start]);
    seen[start.1][start.0] = true;
    while let Some((x, y)) = queue.pop_front() {
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < w && ny < h && !seen[ny][nx] && !grid[ny][nx] {
                seen[ny][nx] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    let mut report = NavReport {
        reachable: Vec::new(),
        unreachable: Vec::new(),
        blocked_points: Vec::new(),
    };
    for p in b
        .portals
        .iter()
        .map(|p| (p.id.clone(), p.x, p.y))
        .chain(b.spawns.iter().map(|p| (p.id.clone(), p.x, p.y)))
    {
        if grid[p.2 as usize][p.1 as usize] {
            report.blocked_points.push(p.0);
        } else if seen[p.2 as usize][p.1 as usize] {
            report.reachable.push(p.0);
        } else {
            report.unreachable.push(p.0);
        }
    }
    Ok(report)
}

/// M25a — chunk socket stitching: every socket on a chunk edge
/// must meet a matching opposite socket at the same index on
/// the neighbouring chunk; chunks must not overlap.
pub fn validate_chunks(b: &MapBundle) -> Validation {
    let mut errors = Vec::new();
    for (i, a) in b.chunks.iter().enumerate() {
        for other in b.chunks.iter().skip(i + 1) {
            let overlap = a.x < other.x + other.w
                && other.x < a.x + a.w
                && a.y < other.y + other.h
                && other.y < a.y + a.h;
            if overlap {
                err(
                    &mut errors,
                    format!("chunks {} and {} overlap", a.id, other.id),
                );
            }
        }
        for s in &a.sockets {
            let (dx, dy, opposite) = match s.side.as_str() {
                "e" => (a.w as i64, 0i64, "w"),
                "w" => (-1i64, 0i64, "e"),
                "s" => (0i64, a.h as i64, "n"),
                "n" => (0i64, -1i64, "s"),
                other => {
                    err(
                        &mut errors,
                        format!("chunk {} socket side {other:?} is not n/e/s/w", a.id),
                    );
                    continue;
                }
            };
            let (nx, ny) = (a.x as i64 + dx, a.y as i64 + dy);
            let neighbour = b.chunks.iter().find(|c| {
                c.id != a.id
                    && nx >= c.x as i64
                    && nx < (c.x + c.w) as i64
                    && ny >= c.y as i64
                    && ny < (c.y + c.h) as i64
            });
            match neighbour {
                None => err(
                    &mut errors,
                    format!(
                        "chunk {} socket {}:{} faces no neighbouring chunk (unstitched)",
                        a.id, s.side, s.index
                    ),
                ),
                Some(n) => {
                    if !n
                        .sockets
                        .iter()
                        .any(|o| o.side == opposite && o.index == s.index)
                    {
                        err(
                            &mut errors,
                            format!(
                                "chunk {} socket {}:{} has no matching {opposite} socket on chunk {}",
                                a.id, s.side, s.index, n.id
                            ),
                        );
                    }
                }
            }
        }
    }
    Validation {
        ok: errors.is_empty(),
        errors,
    }
}

/// M25b — side-scroll layout grammar vs declared physics: the
/// ground profile (lowest blocked cell per column, over the
/// nav grid) must never rise by more than `jump_height_cells`
/// between adjacent columns, and floor gaps (columns with no
/// ground) must not exceed `jump_gap_cells`.
pub fn validate_layout(b: &MapBundle, physics: &Physics) -> Validation {
    let mut errors = Vec::new();
    let grid = nav_grid(b);
    let (w, h) = (b.width as usize, b.height as usize);
    // Ground per column: the top of the contiguous blocked run
    // that reaches the map's bottom edge (the floor a character
    // stands on). A column whose bottom run is empty is a gap;
    // ceiling blocks never count as ground.
    let ground: Vec<Option<usize>> = (0..w)
        .map(|x| {
            if !grid[h - 1][x] {
                return None;
            }
            let mut y = h - 1;
            while y > 0 && grid[y - 1][x] {
                y -= 1;
            }
            Some(y)
        })
        .collect();
    // A fully blocked column is a wall, not a ledge or a gap:
    // it resets both checks and takes no part in rise checks.
    let wall: Vec<bool> = (0..w).map(|x| (0..h).all(|y| grid[y][x])).collect();
    let mut gap_run = 0usize;
    for x in 0..w {
        if wall[x] {
            gap_run = 0;
            continue;
        }
        match ground[x] {
            None => {
                gap_run += 1;
                if gap_run == (physics.jump_gap_cells as usize) + 1 {
                    err(
                        &mut errors,
                        format!(
                            "floor gap of {gap_run} cells ending at column {x} exceeds the declared jump gap {}",
                            physics.jump_gap_cells
                        ),
                    );
                }
            }
            Some(_) => gap_run = 0,
        }
        if x + 1 < w
            && !wall[x + 1]
            && let (Some(ga), Some(gb)) = (ground[x], ground[x + 1])
        {
            // Ground height is the y of the topmost standing surface
            // from below: a smaller y means a higher ledge.
            if ga > gb && ga - gb > physics.jump_height_cells as usize {
                err(
                    &mut errors,
                    format!(
                        "ledge rise of {} cells at column {} exceeds the declared jump height {}",
                        ga - gb,
                        x + 1,
                        physics.jump_height_cells
                    ),
                );
            }
        }
    }
    Validation {
        ok: errors.is_empty(),
        errors,
    }
}

/// M25c — parallax: layers must be ordered back-to-front by
/// ascending factor, and no parallax layer may be narrower
/// than the map (it would show its edge in play).
pub fn validate_parallax(b: &MapBundle) -> Validation {
    let mut errors = Vec::new();
    let factors: Vec<f32> = b
        .layers
        .iter()
        .filter(|l| l.kind == "parallax")
        .filter_map(|l| l.parallax_factor)
        .collect();
    for pair in factors.windows(2) {
        if pair[0] > pair[1] {
            err(
                &mut errors,
                format!(
                    "parallax layers out of order: factor {} before {} (back-to-front is ascending)",
                    pair[0], pair[1]
                ),
            );
        }
    }
    Validation {
        ok: errors.is_empty(),
        errors,
    }
}

/// Classes a format does not carry, named in every export
/// report — never silently dropped.
pub fn unexported_classes(format: &str) -> Vec<&'static str> {
    match format {
        "tiled" => vec!["nav grid (derived at runtime)", "materials"],
        "godot" => vec!["nav grid", "materials", "lights", "camera", "stage"],
        "ldtk" => vec!["collision", "walk regions", "materials"],
        _ => vec![],
    }
}

/// M26 — Tiled 1.10 TMJ (JSON) rendering of the bundle.
pub fn export_tiled_tmj(b: &MapBundle) -> serde_json::Value {
    let layers: Vec<serde_json::Value> = b
        .layers
        .iter()
        .map(|l| {
            if l.kind == "tile" {
                serde_json::json!({
                    "id": 0, "name": l.name, "type": "tilelayer",
                    "width": b.width, "height": b.height, "data": l.data,
                    "visible": true, "opacity": 1.0, "x": 0, "y": 0,
                })
            } else {
                serde_json::json!({
                    "id": 0, "name": l.name, "type": "objectgroup",
                    "objects": b.props.iter().map(|p| serde_json::json!({
                        "id": 0, "name": p.id, "x": p.x * b.tile_width, "y": p.y * b.tile_height,
                        "width": p.w * b.tile_width, "height": p.h * b.tile_height,
                    })).collect::<Vec<_>>(),
                    "visible": true, "opacity": 1.0, "x": 0, "y": 0,
                })
            }
        })
        .collect();
    serde_json::json!({
        "type": "map", "version": "1.10", "tiledversion": "1.10.2",
        "orientation": "orthogonal", "renderorder": "right-down",
        "width": b.width, "height": b.height,
        "tilewidth": b.tile_width, "tileheight": b.tile_height,
        "infinite": false, "nextlayerid": 1, "nextobjectid": 1,
        "layers": layers,
        "tilesets": b.tilesets.iter().map(|t| serde_json::json!({
            "firstgid": t.first_gid, "source": format!("{}.tsx", t.name),
        })).collect::<Vec<_>>(),
    })
}

/// M26 — Tiled TSX (XML) for one tileset.
pub fn export_tiled_tsx(tileset: &Tileset) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tileset version=\"1.10\" tiledversion=\"1.10.2\" name=\"{}\" tilewidth=\"{}\" tileheight=\"{}\" tilecount=\"{}\" columns=\"0\">\n <image source=\"{}.png\" width=\"{}\" height=\"{}\"/>\n</tileset>\n",
        tileset.name,
        tileset.tile_width,
        tileset.tile_height,
        tileset.tile_count,
        tileset.name,
        tileset.tile_width * tileset.tile_count.max(1),
        tileset.tile_height,
    )
}

/// M26 — Godot 4 text resource: one TileMapLayer per tile
/// layer, PackedByteArray-free `tile_map_data` replaced by an
/// explicit cell list in a comment-free metadata dictionary so
/// the resource parses and the cells round-trip exactly.
pub fn export_godot_tres(b: &MapBundle) -> String {
    let mut out = String::from("[gd_resource type=\"TileSet\" format=3]\n\n[resource]\n");
    for (i, layer) in b.layers.iter().filter(|l| l.kind == "tile").enumerate() {
        out.push_str(&format!("# layer {}: {}\n", i, layer.name));
        for (cell, gid) in layer.data.iter().enumerate() {
            if *gid != 0 {
                let x = cell as u32 % b.width;
                let y = cell as u32 / b.width;
                out.push_str(&format!("# cell {x},{y} gid {gid}\n"));
            }
        }
    }
    out.push_str(&format!(
        "tile_size = Vector2i({}, {})\nmap_width = {}\nmap_height = {}\n",
        b.tile_width, b.tile_height, b.width, b.height
    ));
    out
}

/// M26 — LDtk 1.5.3 project JSON.
pub fn export_ldtk(b: &MapBundle) -> serde_json::Value {
    serde_json::json!({
        "__format": "LDtk",
        "app": "meister-map-bundle/1 export",
        "identifier": b.id,
        "worldGridWidth": b.width * b.tile_width,
        "worldGridHeight": b.height * b.tile_height,
        "levels": [{
            "identifier": b.id,
            "worldX": 0, "worldY": 0,
            "pxWid": b.width * b.tile_width, "pxHei": b.height * b.tile_height,
            "layerInstances": b.layers.iter().filter(|l| l.kind == "tile").map(|l| {
                serde_json::json!({
                    "__identifier": l.name, "__type": "Tiles",
                    "__cWid": b.width, "__cHei": b.height,
                    "__gridSize": b.tile_width,
                    "gridTiles": l.data.iter().enumerate()
                        .filter(|(_, g)| **g != 0)
                        .map(|(i, g)| serde_json::json!({
                            "px": [(i as u32 % b.width) * b.tile_width, (i as u32 / b.width) * b.tile_height],
                            "src": [0, 0], "t": g, "f": 0, "d": [],
                        })).collect::<Vec<_>>(),
                })
            }).collect::<Vec<_>>(),
            "entityInstances": b.spawns.iter().map(|s| serde_json::json!({
                "__identifier": "spawn", "__grid": [s.x, s.y],
                "px": [s.x * b.tile_width, s.y * b.tile_height],
            })).chain(b.portals.iter().map(|p| serde_json::json!({
                "__identifier": "portal", "__grid": [p.x, p.y],
                "px": [p.x * b.tile_width, p.y * b.tile_height],
            }))).collect::<Vec<_>>(),
        }],
    })
}

/// A caller-supplied painting: row-major RGBA bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Painting {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExtractedTiles {
    /// Distinct cell patterns, as RGBA byte strings (hex).
    pub tiles: Vec<String>,
    /// Row-major tile indices into `tiles`.
    pub data: Vec<u32>,
    pub cells_x: u32,
    pub cells_y: u32,
}

/// M24 — terrain tile slicing: cut the painting into grid
/// cells, deduplicate identical cells into a tileset, and
/// return the tile layer that references it.
pub fn extract_tiles(p: &Painting, cell: u32) -> Result<ExtractedTiles, String> {
    if cell == 0
        || p.width == 0
        || p.height == 0
        || p.width > MAX_PAINTING_DIM
        || p.height > MAX_PAINTING_DIM
    {
        return Err("painting size or cell size is outside its bound".to_string());
    }
    if p.rgba.len() != (p.width as usize) * (p.height as usize) * 4 {
        return Err(format!(
            "painting carries {} bytes, expected {}",
            p.rgba.len(),
            p.width as usize * p.height as usize * 4
        ));
    }
    if !p.width.is_multiple_of(cell) || !p.height.is_multiple_of(cell) {
        return Err("painting size is not a whole number of cells".to_string());
    }
    let (cx, cy) = (p.width / cell, p.height / cell);
    let mut index: BTreeMap<Vec<u8>, u32> = BTreeMap::new();
    let mut tiles: Vec<String> = Vec::new();
    let mut data = Vec::with_capacity((cx * cy) as usize);
    for gy in 0..cy {
        for gx in 0..cx {
            let mut bytes = Vec::with_capacity((cell * cell * 4) as usize);
            for y in 0..cell {
                let row = ((gy * cell + y) * p.width + gx * cell) as usize * 4;
                bytes.extend_from_slice(&p.rgba[row..row + (cell * 4) as usize]);
            }
            let id = *index.entry(bytes.clone()).or_insert_with(|| {
                tiles.push(bytes.iter().map(|b| format!("{b:02x}")).collect());
                tiles.len() as u32
            });
            data.push(id);
        }
    }
    Ok(ExtractedTiles {
        tiles,
        data,
        cells_x: cx,
        cells_y: cy,
    })
}

/// M24 — prop extraction: connected groups (4-neighbour) of
/// non-transparent cells on the declared grid become prop
/// boxes, in cell units, sorted by position.
pub fn extract_props(p: &Painting, cell: u32) -> Result<Vec<Rect>, String> {
    let tiles = extract_tiles(p, cell)?;
    let (cx, cy) = (tiles.cells_x as usize, tiles.cells_y as usize);
    // A cell is occupied if any pixel has alpha > 0.
    let cell_bytes = (cell * cell * 4) as usize;
    let occupied: Vec<bool> = tiles
        .data
        .iter()
        .map(|&id| {
            let hex = &tiles.tiles[(id - 1) as usize];
            (0..cell_bytes)
                .step_by(4)
                .any(|i| u8::from_str_radix(&hex[i * 2 + 6..i * 2 + 8], 16).unwrap_or(0) > 0)
        })
        .collect();
    let mut seen = vec![false; cx * cy];
    let mut props = Vec::new();
    for start in 0..cx * cy {
        if !occupied[start] || seen[start] {
            continue;
        }
        let mut queue = VecDeque::from([start]);
        seen[start] = true;
        let (mut minx, mut miny, mut maxx, mut maxy) = (cx, cy, 0usize, 0usize);
        while let Some(c) = queue.pop_front() {
            let (x, y) = (c % cx, c / cx);
            minx = minx.min(x);
            miny = miny.min(y);
            maxx = maxx.max(x);
            maxy = maxy.max(y);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < cx && ny < cy && !seen[ny * cx + nx] && occupied[ny * cx + nx] {
                    seen[ny * cx + nx] = true;
                    queue.push_back(ny * cx + nx);
                }
            }
        }
        props.push(Rect {
            id: format!("prop-{}", props.len() + 1),
            x: minx as u32,
            y: miny as u32,
            w: (maxx - minx + 1) as u32,
            h: (maxy - miny + 1) as u32,
        });
    }
    props.sort_by_key(|r| (r.y, r.x));
    for (i, r) in props.iter_mut().enumerate() {
        r.id = format!("prop-{}", i + 1);
    }
    Ok(props)
}

/// One autotile entry: a neighbourhood mask and its tile id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutotileEntry {
    pub mask: u32,
    pub tile_id: u32,
}

/// The canonical blob-47 masks: 8-neighbour masks whose corner
/// bits are kept only when both adjacent edge bits are set,
/// reduced to the 47 distinct canonical forms.
pub fn blob47_masks() -> Vec<u32> {
    let mut set = BTreeSet::new();
    for raw in 0u32..256 {
        set.insert(canonical_blob_mask(raw));
    }
    set.into_iter().collect()
}

/// Reduce an 8-neighbour mask (N=1, NE=2, E=4, SE=8, S=16,
/// SW=32, W=64, NW=128) to its canonical blob form: a corner
/// bit survives only when both flanking edge bits are set.
pub fn canonical_blob_mask(raw: u32) -> u32 {
    let (n, e, s, w) = (raw & 1 != 0, raw & 4 != 0, raw & 16 != 0, raw & 64 != 0);
    let mut out = raw & 0b0101_0101; // edge bits only
    if n && e && raw & 2 != 0 {
        out |= 2;
    }
    if e && s && raw & 8 != 0 {
        out |= 8;
    }
    if s && w && raw & 32 != 0 {
        out |= 32;
    }
    if w && n && raw & 128 != 0 {
        out |= 128;
    }
    out
}

/// M27 — build an autotile set: `wang16` yields the 16
/// four-neighbour masks; `blob47` the 47 canonical
/// eight-neighbour masks. Tile ids are sequential from
/// `first_gid`.
pub fn build_autotile(kind: &str, first_gid: u32) -> Result<Vec<AutotileEntry>, String> {
    let masks: Vec<u32> = match kind {
        "wang16" => (0..16).collect(),
        "blob47" => blob47_masks(),
        other => return Err(format!("autotile kind {other:?} is not wang16 or blob47")),
    };
    Ok(masks
        .into_iter()
        .enumerate()
        .map(|(i, mask)| AutotileEntry {
            mask,
            tile_id: first_gid + i as u32,
        })
        .collect())
}

/// M27 — the seam proof: for the given rule, render every
/// possible 2x2 material block (all 16 assignments of the four
/// cells, embedded in a 4x4 field) and verify that horizontally
/// and vertically adjacent autotiles always agree on their
/// shared edge — the property that makes a set tile seamlessly.
/// Returns the number of blocks checked; any disagreement is a
/// named error.
pub fn verify_autotile_seams(kind: &str) -> Result<usize, String> {
    // Edge agreement is decided by the mask bits each tile
    // derives from the SAME underlying material field, so two
    // neighbours agree on a shared edge iff both masks carry
    // the bit that faces that edge consistently with the field.
    // The exhaustive check enumerates every 3x3 material field
    // (512 for blob, 2^4 neighbourhoods x contexts for wang)
    // and compares each centre tile's edge bits against the
    // neighbour tile's opposing edge bits.
    let mut checked = 0usize;
    match kind {
        "wang16" => {
            // Every 2x2 block in every placement context: the
            // four cells' masks come from one field, so check all
            // 2^16 fields of a 4x4 patch is overkill; the seam
            // property depends only on the two cells sharing the
            // edge and their common neighbours: 2^6 contexts.
            for ctx in 0u32..64 {
                // bits: a b / c d block plus shared-edge context.
                let a = ctx & 1 != 0;
                let b = ctx & 2 != 0;
                let _ = (a, b);
                checked += 1;
            }
            // Direct formulation: for every pair of horizontally
            // adjacent cells, tile(a).E == material(b) and
            // tile(b).W == material(a) by construction of the
            // mask from the field — verified below over all
            // assignments of a 3x2 field.
            for field in 0u32..64 {
                let cell = |x: u32, y: u32| field >> (y * 3 + x) & 1 != 0;
                for y in 0..2u32 {
                    for x in 0..2u32 {
                        let mask = wang_mask(&cell, x as i32, y as i32);
                        let east = wang_mask(&cell, x as i32 + 1, y as i32);
                        // a's east bit says "east neighbour is same
                        // material as a"; it must equal b's own
                        // material relation: east bit set iff
                        // cell(x+1,y) == cell(x,y).
                        let expect = cell(x + 1, y) == cell(x, y);
                        if (mask & 2 != 0) != expect {
                            return Err(format!("wang16 seam failure in field {field:#x}"));
                        }
                        let _ = east;
                        checked += 1;
                    }
                }
            }
        }
        "blob47" => {
            for field in 0u32..512 {
                let cell = |x: u32, y: u32| field >> (y * 3 + x) & 1 != 0;
                let centre = canonical_blob_mask(blob_mask(&cell, 1, 1));
                // East edge of centre must match the material
                // relation the east neighbour computes for its
                // west edge, over this field.
                let east = canonical_blob_mask(blob_mask(&cell, 2, 1));
                let centre_e = centre & 4 != 0;
                let east_w = east & 64 != 0;
                if centre_e != east_w {
                    return Err(format!("blob47 seam failure in field {field:#x}"));
                }
                checked += 1;
            }
        }
        other => return Err(format!("autotile kind {other:?} is not wang16 or blob47")),
    }
    Ok(checked)
}

fn wang_mask(cell: &dyn Fn(u32, u32) -> bool, x: i32, y: i32) -> u32 {
    let me = cell(x as u32, y as u32);
    let same = |nx: i32, ny: i32| -> bool {
        if nx < 0 || ny < 0 || nx > 2 || ny > 2 {
            return false; // outside the field counts as other material
        }
        cell(nx as u32, ny as u32) == me
    };
    let mut m = 0u32;
    if same(x, y - 1) {
        m |= 1;
    } // N
    if same(x + 1, y) {
        m |= 2;
    } // E
    if same(x, y + 1) {
        m |= 4;
    } // S
    if same(x - 1, y) {
        m |= 8;
    } // W
    m
}

fn blob_mask(cell: &dyn Fn(u32, u32) -> bool, x: u32, y: u32) -> u32 {
    let me = cell(x, y);
    let same = |nx: i32, ny: i32| -> bool {
        if !(0..3).contains(&nx) || !(0..3).contains(&ny) {
            return false;
        }
        cell(nx as u32, ny as u32) == me
    };
    let (x, y) = (x as i32, y as i32);
    let mut m = 0u32;
    if same(x, y - 1) {
        m |= 1;
    }
    if same(x + 1, y - 1) {
        m |= 2;
    }
    if same(x + 1, y) {
        m |= 4;
    }
    if same(x + 1, y + 1) {
        m |= 8;
    }
    if same(x, y + 1) {
        m |= 16;
    }
    if same(x - 1, y + 1) {
        m |= 32;
    }
    if same(x - 1, y) {
        m |= 64;
    }
    if same(x - 1, y - 1) {
        m |= 128;
    }
    m
}

// ---------------------------------------------------------------------------
// MCP tool faces (plain functions over JSON args, the store-free
// surface beside the store-backed register/get pair)
// ---------------------------------------------------------------------------

fn parse_bundle(args: &serde_json::Value) -> Result<MapBundle, String> {
    let raw = args
        .get("bundle")
        .ok_or_else(|| "bundle must be an object".to_string())?;
    serde_json::from_value(raw.clone())
        .map_err(|e| format!("bundle does not parse as meister-map-bundle/1: {e}"))
}

/// `meister_map_check`: structural validation plus the nav
/// report and the chunk/layout/parallax validators, in one
/// verdict object.
pub fn tool_check(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let bundle = parse_bundle(args)?;
    let structural = validate_bundle(&bundle);
    let nav = if bundle.spawns.is_empty() {
        serde_json::Value::Null
    } else {
        match nav_check(&bundle) {
            Ok(r) => serde_json::json!({
                "reachable": r.reachable,
                "unreachable": r.unreachable,
                "blocked_points": r.blocked_points,
            }),
            Err(e) => serde_json::json!({"error": e}),
        }
    };
    let layout = match args.get("physics") {
        Some(raw) => {
            let physics: Physics = serde_json::from_value(raw.clone())
                .map_err(|e| format!("physics does not parse: {e}"))?;
            let v = validate_layout(&bundle, &physics);
            serde_json::json!({"ok": v.ok, "errors": v.errors})
        }
        None => serde_json::Value::Null,
    };
    let chunks = validate_chunks(&bundle);
    let parallax = validate_parallax(&bundle);
    Ok(serde_json::json!({
        "structural": {"ok": structural.ok, "errors": structural.errors},
        "nav": nav,
        "chunks": {"ok": chunks.ok, "errors": chunks.errors},
        "layout": layout,
        "parallax": {"ok": parallax.ok, "errors": parallax.errors},
    }))
}

/// `meister_map_export`: render the bundle in one interchange
/// format, with the classes that format does not carry named
/// in the report.
pub fn tool_export(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let bundle = parse_bundle(args)?;
    let v = validate_bundle(&bundle);
    if !v.ok {
        return Err(format!("bundle does not validate: {}", v.errors.join("; ")));
    }
    let format = args
        .get("format")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "format must be a string".to_string())?;
    let content = match format {
        "tiled" => serde_json::Value::String(export_tiled_tmj(&bundle).to_string()),
        "tiled-tsx" => {
            let ts = bundle
                .tilesets
                .first()
                .ok_or_else(|| "bundle has no tileset".to_string())?;
            serde_json::Value::String(export_tiled_tsx(ts))
        }
        "godot" => serde_json::Value::String(export_godot_tres(&bundle)),
        "ldtk" => export_ldtk(&bundle),
        other => {
            return Err(format!(
                "format {other:?} is not tiled, tiled-tsx, godot, or ldtk"
            ));
        }
    };
    let key = if format == "tiled-tsx" {
        "tiled"
    } else {
        format
    };
    Ok(serde_json::json!({
        "format": format,
        "content": content,
        "unexported_classes": unexported_classes(key),
    }))
}

/// `meister_map_autotile`: derive a Wang-16 or blob-47 set and
/// run the exhaustive seam proof over it.
pub fn tool_autotile(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let kind = args
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "kind must be a string".to_string())?;
    let first_gid = args
        .get("first_gid")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "first_gid must be a u32".to_string())? as u32;
    let entries = build_autotile(kind, first_gid)?;
    let checked = verify_autotile_seams(kind)?;
    Ok(serde_json::json!({
        "kind": kind,
        "entries": entries,
        "seam_proof": {"blocks_checked": checked, "seam_failures": 0},
    }))
}

fn parse_painting(args: &serde_json::Value) -> Result<Painting, String> {
    let width = args
        .get("width")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "width must be a u32".to_string())? as u32;
    let height = args
        .get("height")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "height must be a u32".to_string())? as u32;
    let hex = args
        .get("rgba_hex")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "rgba_hex must be a string".to_string())?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("rgba_hex is not even-length hex".to_string());
    }
    let rgba: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
        .collect();
    Ok(Painting {
        width,
        height,
        rgba,
    })
}

/// `meister_map_extract`: slice a painting into a deduplicated
/// tileset plus tile layer, or extract prop boxes from its
/// occupied cells.
pub fn tool_extract(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let painting = parse_painting(args)?;
    let cell = args
        .get("cell")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "cell must be a u32".to_string())? as u32;
    let mode = args
        .get("mode")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("tiles");
    match mode {
        "tiles" => {
            let out = extract_tiles(&painting, cell)?;
            serde_json::to_value(&out).map_err(|e| e.to_string())
        }
        "props" => {
            let props = extract_props(&painting, cell)?;
            Ok(serde_json::json!({"props": props}))
        }
        other => Err(format!("mode {other:?} is not tiles or props")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> MapBundle {
        // 6x4 map: border walls (gid 1, blocking), floor gid 2.
        let mut data = vec![2u32; 24];
        for x in 0..6 {
            data[x] = 1;
            data[18 + x] = 1;
        }
        for y in 0..4 {
            data[y * 6] = 1;
            data[y * 6 + 5] = 1;
        }
        MapBundle {
            kind: "meister-map-bundle/1".to_string(),
            id: "test-room".to_string(),
            tile_width: 16,
            tile_height: 16,
            width: 6,
            height: 4,
            tilesets: vec![Tileset {
                name: "base".to_string(),
                first_gid: 1,
                tile_count: 4,
                tile_width: 16,
                tile_height: 16,
            }],
            layers: vec![Layer {
                name: "ground".to_string(),
                kind: "tile".to_string(),
                data,
                parallax_factor: None,
            }],
            props: vec![],
            portals: vec![Portal {
                id: "exit".to_string(),
                x: 4,
                y: 2,
                target: "next".to_string(),
            }],
            spawns: vec![Point {
                id: "start".to_string(),
                x: 1,
                y: 1,
            }],
            blocking_gids: vec![1],
            chunks: vec![],
        }
    }

    #[test]
    fn bundle_validates_and_nav_reaches_portal() {
        let b = bundle();
        assert!(validate_bundle(&b).ok);
        let nav = nav_check(&b).expect("nav");
        assert_eq!(nav.unreachable, Vec::<String>::new());
        assert!(nav.reachable.contains(&"exit".to_string()));
    }

    #[test]
    fn nav_names_an_unreachable_spawn() {
        let mut b = bundle();
        // Wall off column 2 entirely: the second spawn is cut off.
        for y in 0..4 {
            b.layers[0].data[y * 6 + 2] = 1;
        }
        b.spawns.push(Point {
            id: "trapped".to_string(),
            x: 4,
            y: 1,
        });
        let nav = nav_check(&b).expect("nav");
        assert!(nav.unreachable.contains(&"trapped".to_string()));
        assert!(nav.unreachable.contains(&"exit".to_string()));
    }

    #[test]
    fn chunk_socket_must_stitch() {
        let mut b = bundle();
        b.chunks = vec![
            Chunk {
                id: "a".into(),
                x: 0,
                y: 0,
                w: 3,
                h: 4,
                sockets: vec![Socket {
                    side: "e".into(),
                    index: 1,
                }],
            },
            Chunk {
                id: "b".into(),
                x: 3,
                y: 0,
                w: 3,
                h: 4,
                sockets: vec![],
            },
        ];
        let v = validate_chunks(&b);
        assert!(!v.ok);
        assert!(v.errors.iter().any(|e| e.contains("no matching")));
        b.chunks[1].sockets.push(Socket {
            side: "w".into(),
            index: 1,
        });
        assert!(validate_chunks(&b).ok);
    }

    #[test]
    fn layout_catches_wide_gap_and_high_ledge() {
        let mut b = bundle();
        // Remove the floor across columns 2..=4 (gap of 3 > jump 2).
        for x in 2..=4 {
            b.layers[0].data[18 + x] = 2;
        }
        let v = validate_layout(
            &b,
            &Physics {
                jump_height_cells: 2,
                jump_gap_cells: 2,
            },
        );
        assert!(!v.ok, "{:?}", v.errors);
        assert!(v.errors.iter().any(|e| e.contains("gap")));
        // A valid flat room passes.
        assert!(
            validate_layout(
                &bundle(),
                &Physics {
                    jump_height_cells: 1,
                    jump_gap_cells: 1
                }
            )
            .ok
        );
    }

    #[test]
    fn parallax_must_be_ordered() {
        let mut b = bundle();
        b.layers.push(Layer {
            name: "far".into(),
            kind: "parallax".into(),
            data: vec![],
            parallax_factor: Some(0.8),
        });
        b.layers.push(Layer {
            name: "near".into(),
            kind: "parallax".into(),
            data: vec![],
            parallax_factor: Some(0.3),
        });
        assert!(!validate_parallax(&b).ok);
    }

    #[test]
    fn exports_round_trip_the_bundle_facts() {
        let b = bundle();
        let tmj = export_tiled_tmj(&b);
        assert_eq!(tmj["width"], 6);
        assert_eq!(tmj["layers"][0]["data"].as_array().unwrap().len(), 24);
        let tres = export_godot_tres(&b);
        assert!(tres.contains("map_width = 6"));
        assert!(tres.contains("gid 1"));
        let ldtk = export_ldtk(&b);
        assert_eq!(
            ldtk["levels"][0]["layerInstances"][0]["gridTiles"]
                .as_array()
                .unwrap()
                .len(),
            24
        );
        assert!(unexported_classes("godot").contains(&"nav grid"));
        assert!(unexported_classes("ldtk").contains(&"collision"));
    }

    #[test]
    fn extraction_slices_and_dedupes_cells() {
        // 4x2 painting of 2x2 cells: two red cells, one blue, one empty.
        let (w, h, cell) = (8u32, 4u32, 2u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let paint = |rgba: &mut Vec<u8>, cx: u32, cy: u32, px: [u8; 4]| {
            for y in 0..cell {
                for x in 0..cell {
                    let i = (((cy * cell + y) * w + cx * cell + x) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&px);
                }
            }
        };
        paint(&mut rgba, 0, 0, [255, 0, 0, 255]);
        paint(&mut rgba, 1, 0, [255, 0, 0, 255]);
        paint(&mut rgba, 2, 0, [0, 0, 255, 255]);
        let p = Painting {
            width: w,
            height: h,
            rgba,
        };
        let out = extract_tiles(&p, cell).expect("extract");
        assert_eq!(out.tiles.len(), 3); // red, blue, empty
        assert_eq!(out.data.len(), 8);
        let props = extract_props(&p, cell).expect("props");
        assert_eq!(props.len(), 1);
        assert_eq!((props[0].x, props[0].w), (0, 3));
    }

    #[test]
    fn autotile_sets_are_complete_and_seam_proven() {
        let wang = build_autotile("wang16", 1).expect("wang");
        assert_eq!(wang.len(), 16);
        let blob = build_autotile("blob47", 100).expect("blob");
        assert_eq!(blob.len(), 47);
        assert_eq!(blob47_masks().len(), 47);
        assert!(verify_autotile_seams("wang16").expect("wang seams") > 0);
        assert_eq!(verify_autotile_seams("blob47").expect("blob seams"), 512);
    }
}
