//! Curse-depth mechanism core — the tiered curse-depth + dispel-ladder
//! + zone-gauge mechanism family, folded from the Hypnosis Night
//! Princess clean-room build (pixel-art RE programme, 2026-12-20;
//! mechanism of record: SK-0683 `game-mechanism-curse-depth-ladder`).
//!
//! The mechanism shapes were measured from the studied title's data
//! layer (census #385, reconciled in that title's CLOSURE): a 3-tier
//! curse-depth state family whose depth survives battle end, curse
//! application as a pure state-add with no HP-formula effect, a
//! five-rung non-consumable dispel-stone ladder (stone tier >= depth
//! lifts the curse; the stone is retained), six per-zone gauge / exp /
//! level triples with a stored next-level threshold and
//! threshold-carry level-ups, and a curse-judgment gate variable for
//! rescue progression. This crate is the clean-room build's mechanism
//! layer carried into the fleet as a library: it contains no text,
//! art, audio, names, or data from the studied title — mechanism only.
//! Std-only, bounded everywhere (Tiger Style).

// ---------- curse depth (measured: tiers 1-3, persistent) ----------
pub const MAX_DEPTH: u8 = 3;
pub const STONE_TIERS: u8 = 5;
pub const ZONES: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Ward {
    pub depth: u8, // 0 = uncursed, 1..=3 cursed tiers
}
impl Ward {
    pub fn new() -> Self {
        Self { depth: 0 }
    }
    /// Curse application: a pure state-add, one tier at a time; applying
    /// at MAX_DEPTH is refused (the measured family has no 4th tier).
    pub fn apply_curse(&mut self) -> Result<(), String> {
        if self.depth >= MAX_DEPTH {
            return Err("curse depth ceiling: no 4th tier".into());
        }
        self.depth += 1;
        Ok(())
    }
    /// Battle end never clears depth (removeAtBattleEnd = false).
    pub fn battle_end(&mut self) { /* persistence is the measured behaviour */
    }
    /// Dispel: requires a stone of tier >= depth; the stone is a key item
    /// and is NOT consumed. Dispelling depth 0 is a no-op success.
    pub fn dispel(&mut self, stone_tier: u8) -> Result<(), String> {
        if stone_tier == 0 || stone_tier > STONE_TIERS {
            return Err("stone tier out of range".into());
        }
        if self.depth == 0 {
            return Ok(());
        }
        if stone_tier < self.depth {
            return Err(format!(
                "stone tier {stone_tier} cannot lift depth {}",
                self.depth
            ));
        }
        self.depth = 0;
        Ok(())
    }
}
impl Default for Ward {
    fn default() -> Self {
        Self::new()
    }
}

// ---------- per-zone gauge / exp / level triples (measured) ----------
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneGauge {
    pub gauge: i64,
    pub exp: i64,
    pub level: i64,
    pub next_threshold: i64, // stored threshold variable (measured shape)
}
impl ZoneGauge {
    pub fn new(threshold: i64) -> Result<Self, String> {
        if threshold <= 0 {
            return Err("threshold must be positive".into());
        }
        Ok(Self {
            gauge: 0,
            exp: 0,
            level: 1,
            next_threshold: threshold,
        })
    }
    /// Accumulate gauge; level rises against the stored threshold and the
    /// remainder carries (measured threshold-carry behaviour).
    pub fn train(&mut self, amount: i64) -> Result<i64, String> {
        if amount < 0 {
            return Err("negative training refused".into());
        }
        self.gauge += amount;
        self.exp += amount;
        let mut ups = 0_i64;
        while self.gauge >= self.next_threshold {
            self.gauge -= self.next_threshold;
            self.level += 1;
            ups += 1;
        }
        Ok(ups)
    }
}

// ---------- game state + checksummed one-line save ----------
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub heroine: Ward,
    pub zones: Vec<ZoneGauge>,
    pub stones: [bool; STONE_TIERS as usize], // key items held (never consumed)
    pub judgment: i64,                        // curse-judgment variable
    pub rescued: u32,
}
impl Game {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            heroine: Ward::new(),
            zones: (0..ZONES)
                .map(|_| ZoneGauge::new(10))
                .collect::<Result<Vec<_>, _>>()?,
            stones: [true, false, false, false, false], // starts holding the 1-star stone
            judgment: 0,
            rescued: 0,
        })
    }
    pub fn best_stone(&self) -> u8 {
        (0..STONE_TIERS)
            .rev()
            .find(|&i| self.stones[i as usize])
            .map(|i| i + 1)
            .unwrap_or(0)
    }
    /// Rescue one cursed villager: gated by the judgment variable and by
    /// holding a stone of sufficient tier (measured quest shape).
    pub fn rescue(&mut self, villager: &mut Ward) -> Result<(), String> {
        if self.judgment < 1 {
            return Err("curse judgment not yet made".into());
        }
        villager.dispel(self.best_stone())?;
        self.rescued += 1;
        Ok(())
    }
    fn body(&self) -> String {
        let zones: Vec<String> = self
            .zones
            .iter()
            .map(|z| format!("{},{},{}", z.gauge, z.exp, z.level))
            .collect();
        let stones: String = self
            .stones
            .iter()
            .map(|b| if *b { "1" } else { "0" })
            .collect();
        format!(
            "depth={};zones={};stones={};judgment={};rescued={}",
            self.heroine.depth,
            zones.join("/"),
            stones,
            self.judgment,
            self.rescued
        )
    }
    pub fn save(&self) -> String {
        let body = self.body();
        let sum: u64 = body.bytes().map(|b| b as u64).sum::<u64>() * 2654435761 % 1_000_000_007;
        format!("{body};sum={sum}")
    }
    pub fn load(s: &str) -> Result<Self, String> {
        let (body, sum) = s.rsplit_once(";sum=").ok_or("no checksum")?;
        let want: u64 = sum.parse().map_err(|_| "bad checksum")?;
        let got: u64 = body.bytes().map(|b| b as u64).sum::<u64>() * 2654435761 % 1_000_000_007;
        if want != got {
            return Err("checksum mismatch".into());
        }
        let mut g = Game::new()?;
        for kv in body.split(';') {
            let (k, v) = kv.split_once('=').ok_or("bad field")?;
            match k {
                "depth" => {
                    let d: u8 = v.parse().map_err(|_| "bad depth")?;
                    if d > MAX_DEPTH {
                        return Err("forged depth refused".into());
                    }
                    g.heroine.depth = d;
                }
                "zones" => {
                    let parts: Vec<&str> = v.split('/').collect();
                    if parts.len() != ZONES {
                        return Err("zone count".into());
                    }
                    for (i, p) in parts.iter().enumerate() {
                        let n: Vec<i64> = p
                            .split(',')
                            .map(|x| x.parse().map_err(|_| "bad zone number"))
                            .collect::<Result<_, _>>()?;
                        if n.len() != 3 || n.iter().any(|x| *x < 0) || n[2] < 1 {
                            return Err("zone range".into());
                        }
                        g.zones[i].gauge = n[0];
                        g.zones[i].exp = n[1];
                        g.zones[i].level = n[2];
                    }
                }
                "stones" => {
                    if v.len() != STONE_TIERS as usize {
                        return Err("stone count".into());
                    }
                    for (i, c) in v.chars().enumerate() {
                        g.stones[i] = match c {
                            '1' => true,
                            '0' => false,
                            _ => return Err("stone flag".into()),
                        };
                    }
                }
                "judgment" => g.judgment = v.parse().map_err(|_| "bad judgment")?,
                "rescued" => g.rescued = v.parse().map_err(|_| "bad rescued")?,
                _ => return Err("unknown field".into()),
            }
        }
        if g.judgment < 0 {
            return Err("judgment range".into());
        }
        Ok(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // ---- validation half ----
    #[test]
    fn tier_climb_and_persistence() {
        let mut w = Ward::new();
        w.apply_curse().unwrap();
        w.apply_curse().unwrap();
        w.battle_end();
        assert_eq!(w.depth, 2);
    }
    #[test]
    fn dispel_equal_and_higher_tier() {
        let mut w = Ward::new();
        w.apply_curse().unwrap();
        w.apply_curse().unwrap();
        w.dispel(2).unwrap();
        assert_eq!(w.depth, 0);
        w.apply_curse().unwrap();
        w.dispel(5).unwrap();
        assert_eq!(w.depth, 0);
    }
    #[test]
    fn dispel_zero_depth_noop() {
        let mut w = Ward::new();
        w.dispel(1).unwrap();
        assert_eq!(w.depth, 0);
    }
    #[test]
    fn zone_threshold_carry() {
        // The #385 planted shape: 25 against threshold 10 -> 2 ups, gauge 5.
        let mut z = ZoneGauge::new(10).unwrap();
        assert_eq!(z.train(25).unwrap(), 2);
        assert_eq!((z.gauge, z.level), (5, 3));
    }
    #[test]
    fn rescue_flow() {
        let mut g = Game::new().unwrap();
        g.judgment = 1;
        g.stones[2] = true;
        let mut v = Ward::new();
        v.apply_curse().unwrap();
        v.apply_curse().unwrap();
        v.apply_curse().unwrap();
        g.rescue(&mut v).unwrap();
        assert_eq!((g.rescued, v.depth), (1, 0));
    }
    #[test]
    fn save_roundtrip() {
        let mut g = Game::new().unwrap();
        g.heroine.apply_curse().unwrap();
        g.zones[3].train(15).unwrap();
        let back = Game::load(&g.save()).unwrap();
        assert_eq!(back, g);
    }
    // ---- adversarial half ----
    #[test]
    fn fourth_application_refused() {
        let mut w = Ward::new();
        for _ in 0..3 {
            w.apply_curse().unwrap();
        }
        assert!(w.apply_curse().is_err());
        assert_eq!(w.depth, 3);
    }
    #[test]
    fn weaker_stone_refused_depth_kept() {
        let mut w = Ward::new();
        w.apply_curse().unwrap();
        w.apply_curse().unwrap();
        assert!(w.dispel(1).is_err());
        assert_eq!(w.depth, 2);
    }
    #[test]
    fn stone_tiers_out_of_range_refused() {
        let mut w = Ward::new();
        w.apply_curse().unwrap();
        assert!(w.dispel(0).is_err());
        assert!(w.dispel(6).is_err());
    }
    #[test]
    fn zero_threshold_refused_at_construction() {
        assert!(ZoneGauge::new(0).is_err());
        assert!(ZoneGauge::new(-5).is_err());
    }
    #[test]
    fn negative_training_refused() {
        let mut z = ZoneGauge::new(10).unwrap();
        assert!(z.train(-1).is_err());
    }
    #[test]
    fn rescue_requires_judgment() {
        let mut g = Game::new().unwrap();
        let mut v = Ward::new();
        v.apply_curse().unwrap();
        assert!(g.rescue(&mut v).is_err());
    }
    #[test]
    fn save_tamper_and_forgery_refused() {
        // Planted controls, as in #385: bit-flipped and forged saves.
        let g = Game::new().unwrap();
        let mut s = g.save();
        s.replace_range(0..1, "X");
        assert!(Game::load(&s).is_err());
        assert!(Game::load("depth=4;zones=0,0,1/0,0,1/0,0,1/0,0,1/0,0,1/0,0,1;stones=10000;judgment=0;rescued=0;sum=0").is_err());
        assert!(Game::load("garbage").is_err());
    }
}
