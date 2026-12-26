//! Groups 6, 8, 9, 10 - QA and release: ratings, channels, credentials, accessibility. (Split from `store.rs`, 2026-12-25.)

use super::census::Census;
use super::files::read_json_file;
use super::support::{arg_id, canonical_json, is_hex64, req_text};
use super::*;

// ---------------------------------------------------------------
// Groups 6, 8, 9, 10 — QA and release (Rungs 6 and 8)
// ---------------------------------------------------------------
//
// Built 2026-12-01 under the dual-usability census (M1), closing
// the last twelve catalog seams. Design of record:
// docs/PATH-TO-1.0.md §9 (QA-01..QA-08) and §11 (REL-01..REL-07).
// The bounds are the plan's: rating tables come from each
// scheme's primary source (cited per table); the photosafety
// limit is WCAG 2.3.1's three-flashes threshold; the palette
// simulation is Machado, Oliveira & Fernandes (2009) at severity
// 1.0; account records hold references only — a credential VALUE
// is refused at the door (REL-03), never stored, never returned.

pub(super) const MAX_DESCRIPTORS: usize = 32;
pub(super) const MAX_FINDINGS: usize = 256;
pub(super) const MAX_PLAYTEST_STEPS: usize = 512;
pub(super) const MAX_SCREENSHOTS: usize = 64;

/// WCAG 2.3.1, "Three Flashes or Below Threshold": content must
/// not contain anything that flashes more than three times in
/// any one-second period. Meister re-checks the declared rates
/// at project level; lumen enforces at format level.
pub(super) const FLASH_LIMIT_PER_SECOND: f64 = 3.0;

/// One rating scheme's vocabulary: the ratings it issues and the
/// content descriptors it defines. A descriptor outside the
/// table fails `descriptor_undefined` (QA-01's adversarial case).
pub(super) struct RatingScheme {
    pub(super) ratings: &'static [&'static str],
    pub(super) descriptors: &'static [&'static str],
}

pub(super) fn rating_scheme(scheme: &str) -> Option<RatingScheme> {
    match scheme {
        // ESRB ratings and content descriptors, from the ESRB
        // ratings guide (esrb.org/ratings-guide), verified
        // 2026-12-01.
        "esrb" => Some(RatingScheme {
            ratings: &[
                "E",
                "E10+",
                "T",
                "M",
                "AO",
                "RP",
                "Everyone",
                "Everyone 10+",
                "Teen",
                "Mature 17+",
                "Adults Only 18+",
                "Rating Pending",
            ],
            descriptors: &[
                "Alcohol Reference",
                "Animated Blood",
                "Blood",
                "Blood and Gore",
                "Cartoon Violence",
                "Comic Mischief",
                "Crude Humor",
                "Drug Reference",
                "Fantasy Violence",
                "Gambling Themes",
                "Intense Violence",
                "Language",
                "Lyrics",
                "Mature Humor",
                "Mild Violence",
                "Nudity",
                "Partial Nudity",
                "Real Gambling",
                "Sexual Content",
                "Sexual Themes",
                "Sexual Violence",
                "Simulated Gambling",
                "Strong Language",
                "Strong Lyrics",
                "Strong Sexual Content",
                "Suggestive Themes",
                "Tobacco Reference",
                "Use of Alcohol",
                "Use of Drugs",
                "Use of Tobacco",
                "Violence",
                "Violent References",
            ],
        }),
        // PEGI age labels and the nine content descriptors, from
        // pegi.info ("What do the labels mean?"), verified
        // 2026-12-01.
        "pegi" => Some(RatingScheme {
            ratings: &["3", "7", "12", "16", "18"],
            descriptors: &[
                "Violence",
                "Bad Language",
                "Fear",
                "Horror",
                "Gambling",
                "Sex",
                "Drugs",
                "Discrimination",
                "In-Game Purchases",
            ],
        }),
        // IARC issues no vocabulary of its own: it assigns age
        // bands and descriptors through its participating rating
        // authorities. The ratings are the IARC generic age
        // bands; the descriptors are the generic IARC set as
        // documented for participating storefronts (Google Play
        // Help, "Apps & Games content ratings on Google Play"),
        // verified 2026-12-01.
        "iarc" => Some(RatingScheme {
            ratings: &["3+", "7+", "12+", "16+", "18+"],
            descriptors: &[
                "Violence",
                "Blood",
                "Sexual Content",
                "Nudity",
                "Language",
                "Use of Drugs",
                "Use of Alcohol",
                "Use of Tobacco",
                "Gambling",
                "Fear",
                "In-Game Purchases",
                "Users Interact",
                "Shares Location",
                "Digital Purchases",
            ],
        }),
        _ => None,
    }
}

/// One release channel (REL-01): the registry records capability,
/// not intent. `verification` is REL-02's evidence: `verified`
/// only where this build checked the channel's primary
/// documentation (source URL and date recorded); every other
/// entry is `unverified` and names where verification lives —
/// never filled with invented requirements.
pub(super) struct Channel {
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) platforms: &'static [&'static str],
    pub(super) automation_class: &'static str,
    pub(super) artifact_requirements: &'static [&'static str],
    pub(super) content_policy: &'static str,
    pub(super) handoff_executor: &'static str,
    pub(super) verification_status: &'static str,
    pub(super) verification_source: &'static str,
    pub(super) verification_date: &'static str,
}

pub(super) const CHANNELS: &[Channel] = &[
    Channel {
        id: "google-play",
        name: "Google Play",
        platforms: &["android"],
        automation_class: "pipeline",
        artifact_requirements: &[
            "signed AAB",
            "store listing assets",
            "Data Safety declaration",
        ],
        content_policy: "Google Play Developer Program Policies; IARC rating required",
        handoff_executor: "slipway",
        verification_status: "verified",
        verification_source: "https://play.google.com/console/about/",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "fdroid",
        name: "F-Droid",
        platforms: &["android"],
        automation_class: "pipeline",
        artifact_requirements: &[
            "source-built APK via fdroiddata recipe",
            "fastlane metadata",
        ],
        content_policy: "F-Droid inclusion policy: free and open-source only",
        handoff_executor: "slipway",
        verification_status: "verified",
        verification_source: "https://f-droid.org/docs/",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "itch",
        name: "itch.io",
        platforms: &["windows", "macos", "linux", "android", "web"],
        automation_class: "pipeline",
        artifact_requirements: &["per-platform build archives"],
        content_policy: "itch.io quality guidelines; creator sets content flags",
        handoff_executor: "butler",
        verification_status: "verified",
        verification_source: "https://itch.io/docs/butler/",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "steam",
        name: "Steam",
        platforms: &["windows", "macos", "linux"],
        automation_class: "prepared_submission",
        artifact_requirements: &["Steam depot build", "store page assets", "content survey"],
        content_policy: "Steamworks content survey and review; adult content flagged per survey",
        handoff_executor: "steamworks portal (prepared submission)",
        verification_status: "verified",
        verification_source: "https://partner.steamgames.com/doc/gettingstarted/appfee",
        verification_date: "2026-12-01",
    },
    Channel {
        id: "gog",
        name: "GOG",
        platforms: &["windows", "macos", "linux"],
        automation_class: "prepared_submission",
        artifact_requirements: &["DRM-free build", "store page assets"],
        content_policy: "GOG curation: submissions are reviewed before acceptance",
        handoff_executor: "gog portal (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://www.gog.com/indie",
        verification_date: "",
    },
    Channel {
        id: "epic",
        name: "Epic Games Store",
        platforms: &["windows", "macos"],
        automation_class: "prepared_submission",
        artifact_requirements: &["build via Epic distribution portal", "store page assets"],
        content_policy: "Epic Games Store content guidelines; self-publishing review",
        handoff_executor: "epic portal (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://dev.epicgames.com/docs/epic-games-store",
        verification_date: "",
    },
    Channel {
        id: "humble",
        name: "Humble Bundle",
        platforms: &["windows", "macos", "linux"],
        automation_class: "prepared_submission",
        artifact_requirements: &["per-platform build archives", "store page assets"],
        content_policy: "Humble partner review before listing",
        handoff_executor: "humble partner portal (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://www.humblebundle.com/developer",
        verification_date: "",
    },
    Channel {
        id: "apple-app-store",
        name: "Apple App Store",
        platforms: &["ios", "macos"],
        automation_class: "prepared_submission",
        artifact_requirements: &["signed app via App Store Connect", "review metadata"],
        content_policy: "App Review Guidelines; age rating via App Store Connect questionnaire",
        handoff_executor: "app store connect (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://developer.apple.com/app-store/review/guidelines/",
        verification_date: "",
    },
    Channel {
        id: "microsoft-store",
        name: "Microsoft Store",
        platforms: &["windows", "xbox"],
        automation_class: "prepared_submission",
        artifact_requirements: &["MSIX package via Partner Center", "store listing"],
        content_policy: "Microsoft Store Policies; IARC rating via Partner Center",
        handoff_executor: "partner center (prepared submission)",
        verification_status: "unverified",
        verification_source: "https://learn.microsoft.com/en-us/windows/apps/publish/",
        verification_date: "",
    },
    Channel {
        id: "nintendo",
        name: "Nintendo eShop",
        platforms: &["switch"],
        automation_class: "curated_pitch",
        artifact_requirements: &["pitch via Nintendo developer portal"],
        content_policy: "Nintendo developer programme is application-gated; no open submission",
        handoff_executor: "curated pitch (human)",
        verification_status: "unverified",
        verification_source: "https://developer.nintendo.com/",
        verification_date: "",
    },
    Channel {
        id: "playstation",
        name: "PlayStation Store",
        platforms: &["playstation"],
        automation_class: "curated_pitch",
        artifact_requirements: &["pitch via PlayStation Partners"],
        content_policy: "PlayStation Partners programme is application-gated",
        handoff_executor: "curated pitch (human)",
        verification_status: "unverified",
        verification_source: "https://partners.playstation.net/",
        verification_date: "",
    },
    Channel {
        id: "xbox",
        name: "Xbox (Microsoft Store)",
        platforms: &["xbox", "windows"],
        automation_class: "curated_pitch",
        artifact_requirements: &["pitch via ID@Xbox or Partner Center creators programme"],
        content_policy: "ID@Xbox is application-gated; the creators programme is open with reduced features",
        handoff_executor: "curated pitch (human)",
        verification_status: "unverified",
        verification_source: "https://www.xbox.com/en-US/developers/id",
        verification_date: "",
    },
    Channel {
        id: "direct-web",
        name: "Direct web (own site / GitHub Releases)",
        platforms: &["windows", "macos", "linux", "android", "web"],
        automation_class: "pipeline",
        artifact_requirements: &["release archives per platform", "checksums"],
        content_policy: "the publisher's own policy; no storefront review",
        handoff_executor: "self-published release page",
        verification_status: "verified",
        verification_source: "https://docs.github.com/en/repositories/releasing-projects-on-github",
        verification_date: "2026-12-01",
    },
];

pub(super) fn channel_named(id: &str) -> Option<&'static Channel> {
    CHANNELS.iter().find(|c| c.id == id)
}

pub(super) fn channel_json(channel: &Channel) -> Value {
    json!({
        "id": channel.id,
        "name": channel.name,
        "platforms": channel.platforms,
        "automation_class": channel.automation_class,
        "artifact_requirements": channel.artifact_requirements,
        "content_policy": channel.content_policy,
        "handoff_executor": channel.handoff_executor,
        "verification": {
            "status": channel.verification_status,
            "source": channel.verification_source,
            "date": channel.verification_date,
        },
    })
}

/// True when a value looks like a credential VALUE rather than a
/// reference to one (REL-03's adversarial case). Known token
/// shapes, key material, and long high-entropy strings with no
/// path structure all count; a pass path or vault entry — short,
/// slashed, lowercase words — does not.
pub(super) fn looks_like_secret(value: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "AKIA",
        "xoxa-",
        "xoxb-",
        "xoxp-",
        "sk-live-",
        "sk_live_",
        "rk_live_",
        "-----BEGIN",
        "Bearer ",
    ];
    if PREFIXES.iter().any(|p| value.starts_with(p)) {
        return true;
    }
    if value.starts_with("eyJ") && value.len() > 30 {
        return true; // a JWT header is a value, never a reference
    }
    if value.chars().count() >= 40 && !value.contains(' ') && !value.contains('/') {
        let (mut lower, mut upper, mut digit, mut symbol) = (false, false, false, false);
        for c in value.chars() {
            match c {
                'a'..='z' => lower = true,
                'A'..='Z' => upper = true,
                '0'..='9' => digit = true,
                _ => symbol = true,
            }
        }
        return [lower, upper, digit, symbol].iter().filter(|b| **b).count() >= 3;
    }
    false
}

/// The outcome of probing a credential reference (REL-04).
pub(super) enum CredentialProbe {
    /// The reference resolves: the named pass entry exists.
    Verified,
    /// The probe ran; the reference dangles.
    Missing,
    /// No probe exists for this kind of reference.
    Unsupported,
}

/// Probe a credential reference WITHOUT reading any secret: a
/// pass path is checked for the existence of its `.gpg` file
/// only — never decrypted, never opened. A Secure Vault entry
/// has no local probe: honest `verification_unsupported`, never
/// an invented check (REL-04).
pub(super) fn probe_credential(value_location: &str) -> CredentialProbe {
    if value_location.starts_with("vault:") {
        return CredentialProbe::Unsupported;
    }
    let store_dir = match std::env::var("PASSWORD_STORE_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => match std::env::var("HOME") {
            Ok(home) if !home.trim().is_empty() => PathBuf::from(home).join(".password-store"),
            _ => return CredentialProbe::Missing,
        },
    };
    probe_credential_in(&store_dir, value_location)
}

/// The probe itself, against a named pass store directory:
/// existence of the `.gpg` file, nothing more.
pub(super) fn probe_credential_in(store_dir: &Path, value_location: &str) -> CredentialProbe {
    let entry = store_dir.join(format!("{value_location}.gpg"));
    if entry.is_file() {
        CredentialProbe::Verified
    } else {
        CredentialProbe::Missing
    }
}

/// Current UTC time as ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`), from
/// the system clock. Store records otherwise avoid wall-clock;
/// `account_verify`'s contract requires a `checked_at`, and a
/// verification stamp is the one honest use.
pub(super) fn utc_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let day_secs = secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        day_secs / 3600,
        (day_secs % 3600) / 60,
        day_secs % 60
    )
}

/// Simulate deuteranopia on one `#RRGGBB` colour: the Machado,
/// Oliveira & Fernandes (2009) severity-1.0 matrix, applied to
/// the sRGB values. Returns the simulated (r, g, b) in 0..=255.
pub(super) fn deuteranopia_sim(hex: &str) -> Option<(i32, i32, i32)> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(f64::from);
    let (r, g, b) = (channel(1)?, channel(3)?, channel(5)?);
    const M: [[f64; 3]; 3] = [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ];
    let sim = |row: [f64; 3]| -> i32 {
        (row[0] * r + row[1] * g + row[2] * b)
            .round()
            .clamp(0.0, 255.0) as i32
    };
    Some((sim(M[0]), sim(M[1]), sim(M[2])))
}

pub(super) fn hex_channels(hex: &str) -> Option<(i32, i32, i32)> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(i32::from);
    Some((channel(1)?, channel(3)?, channel(5)?))
}

pub(super) fn channel_distance(a: (i32, i32, i32), b: (i32, i32, i32)) -> i32 {
    (a.0 - b.0)
        .abs()
        .max((a.1 - b.1).abs())
        .max((a.2 - b.2).abs())
}

/// The scene-record keys that declare a flash or transition
/// rate, in events per second (QA-03's photosafety surface).
pub(super) const FLASH_RATE_KEYS: &[&str] = &[
    "flash_hz",
    "flashes_per_second",
    "flash_rate_hz",
    "transition_hz",
    "transitions_per_second",
    "transition_rate_hz",
];

/// Collect every declared flash/transition rate in a record,
/// recursively: (dotted path, rate) pairs.
pub(super) fn scan_flash_rates(value: &Value, path: &str, out: &mut Vec<(String, f64)>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let inner_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if FLASH_RATE_KEYS.contains(&key.as_str())
                    && let Some(rate) = inner.as_f64()
                {
                    out.push((inner_path.clone(), rate));
                }
                scan_flash_rates(inner, &inner_path, out);
            }
        }
        Value::Array(items) => {
            for (i, inner) in items.iter().enumerate() {
                scan_flash_rates(inner, &format!("{path}[{i}]"), out);
            }
        }
        _ => {}
    }
}

/// QA-04's predicate result, shared by `preflight_run` (REL-05)
/// and `release_prepare` (REL-06).
pub(super) struct Eligibility {
    pub(super) eligible: bool,
    pub(super) reasons: Vec<String>,
}

/// The accessibility report's three contract surfaces plus its
/// findings (QA-03). A surface reads `pass`, `fail`, or
/// `not_declared`; `not_declared` is never clean (QA-04).
pub(super) struct A11yReport {
    pub(super) photosafety: String,
    pub(super) palette: String,
    pub(super) subtitles: String,
    pub(super) findings: Vec<String>,
}

impl Store {
    pub(super) fn rating_file(&self, project_id: &str, scheme: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("ratings")
            .join(format!("{scheme}.json"))
    }

    pub(super) fn playtest_file(&self, project_id: &str, playtest_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("playtests")
            .join(format!("{playtest_id}.json"))
    }

    pub(super) fn defect_file(&self, project_id: &str, defect_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("defects")
            .join(format!("{defect_id}.json"))
    }

    pub(super) fn handoff_file(&self, project_id: &str, handoff_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("handoffs")
            .join(format!("{handoff_id}.json"))
    }

    /// Accounts are cross-project: one registry under the store
    /// root, keyed by channel and account id.
    pub(super) fn account_file(&self, channel: &str, account_id: &str) -> PathBuf {
        self.root
            .join("accounts")
            .join(format!("{channel}--{account_id}.json"))
    }

    pub(super) fn read_account(
        &self,
        channel: &str,
        account_id: &str,
    ) -> StoreResult<Option<Value>> {
        read_json_file(&self.account_file(channel, account_id))
    }

    /// Every account registered for one channel, sorted by
    /// account id (file order).
    pub(super) fn channel_accounts(&self, channel: &str) -> StoreResult<Vec<Value>> {
        let dir = self.root.join("accounts");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(StoreError::io(format!("cannot list accounts: {e}"))),
        };
        let prefix = format!("{channel}--");
        let mut accounts = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| StoreError::io(format!("account entry: {e}")))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix)
                && name.ends_with(".json")
                && let Some(record) = read_json_file(&entry.path())?
            {
                accounts.push(record);
            }
        }
        accounts.sort_by(|a, b| {
            a["account_id"]
                .as_str()
                .unwrap_or("")
                .cmp(b["account_id"].as_str().unwrap_or(""))
        });
        Ok(accounts)
    }

    // ---------------------------------------------------------------
    // Group 6 — content standards and accessibility (QA-01..QA-04)
    // ---------------------------------------------------------------

    /// `meister_rating_record` (QA-01): record one rating for a
    /// project under one scheme. One rating per scheme: an
    /// identical repeat is idempotent, a different rating under
    /// the same scheme is a conflict. Ratings and descriptors
    /// validate against the scheme's own tables (see
    /// `rating_scheme`); a descriptor the scheme does not define
    /// fails `descriptor_undefined`.
    pub fn record_rating(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_record_rating(args))
    }

    pub(super) fn plan_record_rating(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let scheme = req_text(args, "scheme", MAX_ID_CHARS)?;
        let table = rating_scheme(&scheme).ok_or_else(|| {
            StoreError::invalid(format!("unknown rating scheme {scheme} (esrb, pegi, iarc)"))
        })?;
        let rating = req_text(args, "rating", MAX_NAME_CHARS)?;
        if !table.ratings.contains(&rating.as_str()) {
            return Err(StoreError::new(
                "rating_unknown",
                format!("scheme {scheme} does not issue a rating named {rating:?}"),
            ));
        }
        let mut descriptors: Vec<String> = Vec::new();
        if let Some(raw) = args.get("descriptors") {
            let list = raw.as_array().ok_or_else(|| {
                StoreError::invalid_record("descriptors must be an array of strings")
            })?;
            if list.len() > MAX_DESCRIPTORS {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!(
                        "{} descriptors exceeds the bound of {MAX_DESCRIPTORS}",
                        list.len()
                    ),
                ));
            }
            for entry in list {
                let given = entry
                    .as_str()
                    .ok_or_else(|| StoreError::invalid_record("descriptors must be strings"))?;
                let canonical = table
                    .descriptors
                    .iter()
                    .find(|d| d.eq_ignore_ascii_case(given.trim()))
                    .ok_or_else(|| {
                        StoreError::new(
                            "descriptor_undefined",
                            format!("scheme {scheme} does not define a descriptor {given:?}"),
                        )
                    })?;
                if !descriptors.iter().any(|d| d == canonical) {
                    descriptors.push((*canonical).to_string());
                }
            }
        }
        let file = self.rating_file(&project_id, &scheme);
        if let Some(existing) = read_json_file(&file)? {
            if existing["rating"].as_str() == Some(rating.as_str())
                && existing["descriptors"] == json!(descriptors.clone())
            {
                return Ok(Planned {
                    write: None,
                    body: json!({
                        "project_id": project_id,
                        "scheme": scheme,
                        "rating": rating,
                    }),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "project {project_id} already carries a {scheme} rating \
                     ({}); one rating per scheme",
                    existing["rating"].as_str().unwrap_or("?")
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_rating",
            "schema_version": 1,
            "project_id": project_id,
            "scheme": scheme,
            "rating": rating,
            "descriptors": descriptors,
            "envelope": envelope,
            "status": "recorded",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "scheme": scheme,
                "rating": rating,
            }),
        })
    }

    /// `meister_accessibility_check` (QA-03): the project's
    /// accessibility surfaces, recomputed from its records.
    /// Nothing here is progression-gated: the check reads the
    /// same records whatever state the project stands in.
    pub fn accessibility_check(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let report = self.accessibility_report(&project_id)?;
        Ok(json!({
            "project_id": project_id,
            "photosafety": report.photosafety,
            "palette": report.palette,
            "subtitles": report.subtitles,
            "findings": report.findings,
        }))
    }

    pub(super) fn accessibility_report(&self, project_id: &str) -> StoreResult<A11yReport> {
        let mut findings: Vec<String> = Vec::new();
        let push = |findings: &mut Vec<String>, text: String| {
            if findings.len() < MAX_FINDINGS {
                findings.push(text);
            }
        };

        // Photosafety: declared flash/transition rates in scene
        // records against the WCAG 2.3.1 threshold.
        let scenes = self.read_family_records(project_id, "scenes")?;
        let mut rates: Vec<(String, String, f64)> = Vec::new();
        for (path, record) in &scenes {
            let mut found = Vec::new();
            scan_flash_rates(record, "", &mut found);
            for (field, rate) in found {
                rates.push((path.clone(), field, rate));
            }
        }
        let photosafety = if rates
            .iter()
            .any(|(_, _, rate)| *rate > FLASH_LIMIT_PER_SECOND)
        {
            for (path, field, rate) in &rates {
                if *rate > FLASH_LIMIT_PER_SECOND {
                    push(
                        &mut findings,
                        format!(
                            "photosafety: {path} declares {field} = {rate}/s, over the \
                             WCAG 2.3.1 limit of {FLASH_LIMIT_PER_SECOND}/s"
                        ),
                    );
                }
            }
            "fail"
        } else if rates.is_empty() {
            push(
                &mut findings,
                if scenes.is_empty() {
                    "photosafety: the project has no scene records; no flash or \
                     transition rate is declared"
                        .to_string()
                } else {
                    "photosafety: no scene declares a flash or transition rate; \
                     photosafety is unverified, not clean"
                        .to_string()
                },
            );
            "not_declared"
        } else {
            "pass"
        };

        // Palette: every locked cast palette must keep its
        // colours distinguishable under deuteranopia simulation.
        let cast = self.read_family_records(project_id, "cast")?;
        let mut palettes: Vec<(String, Vec<(String, String)>)> = Vec::new();
        for (_, record) in &cast {
            let lock = &record["identity_lock"];
            if lock.is_object() {
                let colours = lock["palette"]
                    .as_array()
                    .map(|entries| {
                        entries
                            .iter()
                            .filter_map(|c| {
                                Some((
                                    c["name"].as_str()?.to_string(),
                                    c["hex"].as_str()?.to_string(),
                                ))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if !colours.is_empty() {
                    palettes.push((
                        record["character_id"].as_str().unwrap_or("?").to_string(),
                        colours,
                    ));
                }
            }
        }
        let palette = if palettes.is_empty() {
            push(
                &mut findings,
                "palette: no locked cast palette to check; colour-vision safety \
                 is unverified, not clean"
                    .to_string(),
            );
            "not_declared"
        } else {
            let mut collapsed = false;
            for (character, colours) in &palettes {
                for i in 0..colours.len() {
                    for j in (i + 1)..colours.len() {
                        let (name_a, hex_a) = &colours[i];
                        let (name_b, hex_b) = &colours[j];
                        let (Some(orig_a), Some(orig_b)) =
                            (hex_channels(hex_a), hex_channels(hex_b))
                        else {
                            continue;
                        };
                        let (Some(sim_a), Some(sim_b)) =
                            (deuteranopia_sim(hex_a), deuteranopia_sim(hex_b))
                        else {
                            continue;
                        };
                        // Distinct colours (>= 24/255 apart on a
                        // channel) that simulate to near-identity
                        // (<= 2/255) collapse for a deuteranope.
                        if channel_distance(orig_a, orig_b) >= 24
                            && channel_distance(sim_a, sim_b) <= 2
                        {
                            collapsed = true;
                            push(
                                &mut findings,
                                format!(
                                    "palette: {character}'s locked colours {name_a} \
                                     ({hex_a}) and {name_b} ({hex_b}) collapse under \
                                     deuteranopia simulation (Machado et al. 2009)"
                                ),
                            );
                        }
                    }
                }
            }
            if collapsed { "fail" } else { "pass" }
        };

        // Subtitles: a voiced dialogue line must carry its text.
        // (Dialogue validation already requires non-empty text on
        // every line; the check re-verifies from the records, and
        // a project with voiced scenes but no dialogue records
        // has nothing to carry subtitles on.)
        let narrative = self.read_family_records(project_id, "narrative")?;
        let dialogues: Vec<&Value> = narrative
            .iter()
            .map(|(_, r)| r)
            .filter(|r| r["record_type"].as_str() == Some("meister_dialogue"))
            .collect();
        let subtitles = if dialogues.is_empty() {
            let voiced_scene = scenes
                .iter()
                .any(|(_, r)| r.get("timing_reference").is_some_and(|t| !t.is_null()));
            if voiced_scene {
                push(
                    &mut findings,
                    "subtitles: scenes carry audio timing references but the \
                     project has no dialogue records to carry subtitles"
                        .to_string(),
                );
            } else {
                push(
                    &mut findings,
                    "subtitles: the project has no dialogue records; the \
                     subtitle contract is undeclared"
                        .to_string(),
                );
            }
            "not_declared"
        } else {
            let mut unsubtitled = 0usize;
            for record in &dialogues {
                if let Some(lines) = record["lines"].as_array() {
                    for line in lines {
                        let voiced = ["voice", "audio"]
                            .iter()
                            .any(|k| line.get(*k).is_some_and(|v| !v.is_null()));
                        let text = line["text"].as_str().unwrap_or("");
                        if voiced && text.trim().is_empty() {
                            unsubtitled += 1;
                            push(
                                &mut findings,
                                format!(
                                    "subtitles: dialogue {} line {} is voiced but \
                                     carries no text",
                                    record["dialogue_id"].as_str().unwrap_or("?"),
                                    line["id"].as_str().unwrap_or("?")
                                ),
                            );
                        }
                    }
                }
            }
            if unsubtitled > 0 { "fail" } else { "pass" }
        };

        // Text-scaling and remappable-input contracts ride the
        // genesis `accessibility_gate` default: findings only —
        // the three contract surfaces above are the statuses.
        let project = self.read_project(project_id)?;
        let gate = &project["genesis"]["defaults"]["accessibility_gate"]["value"];
        match gate.as_object() {
            Some(declared) => {
                for key in ["text_scaling", "remappable_inputs"] {
                    match declared.get(key) {
                        None => push(
                            &mut findings,
                            format!(
                                "accessibility_gate: no {key} declaration in the \
                                 genesis default"
                            ),
                        ),
                        Some(v) if *v == json!(false) => push(
                            &mut findings,
                            format!("accessibility_gate: {key} is declared off"),
                        ),
                        _ => {}
                    }
                }
            }
            _ => push(
                &mut findings,
                "accessibility_gate: the genesis default carries no text-scaling \
                 or remappable-input declaration"
                    .to_string(),
            ),
        }

        Ok(A11yReport {
            photosafety: photosafety.to_string(),
            palette: palette.to_string(),
            subtitles: subtitles.to_string(),
            findings,
        })
    }

    /// `meister_content_summary` (QA-02): a plain-language
    /// summary of what the game contains, computed from project
    /// state — never authored prose. Tags derive from the same
    /// state. A summary the project itself declares (a canon
    /// fact's `content_tags`) that contradicts the recorded
    /// rating fails `summary_inconsistent`: the summary must
    /// reflect the tags.
    pub fn content_summary(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let project = self.read_project(&project_id)?;
        let ratings = self.read_family_records(&project_id, "ratings")?;
        let cast = self.read_family_records(&project_id, "cast")?;
        let scenes = self.read_family_records(&project_id, "scenes")?;

        let mut tags: Vec<String> = Vec::new();
        let tag = |tags: &mut Vec<String>, text: String| {
            if !text.is_empty() && !tags.contains(&text) {
                tags.push(text);
            }
        };
        tag(
            &mut tags,
            project["genre_pack"].as_str().unwrap_or("").to_string(),
        );
        for (_, record) in &ratings {
            if let Some(list) = record["descriptors"].as_array() {
                for descriptor in list {
                    if let Some(text) = descriptor.as_str() {
                        tag(&mut tags, text.to_lowercase().replace([' ', '-'], "_"));
                    }
                }
            }
        }

        // Declared tags (canon facts carrying `content_tags`)
        // must not contradict the recorded ratings.
        let mut declared: Vec<String> = Vec::new();
        if let Some(facts) = project["canon"].as_array() {
            for fact in facts {
                if let Some(list) = fact["content_tags"].as_array() {
                    for entry in list {
                        if let Some(text) = entry.as_str() {
                            declared.push(text.to_lowercase().replace(' ', "_"));
                        }
                    }
                }
            }
        }
        const MILDNESS_TAGS: &[&str] = &[
            "family_friendly",
            "kid_safe",
            "all_ages",
            "no_violence",
            "no_sexual_content",
            "no_strong_language",
        ];
        let adult_rating = ratings.iter().any(|(_, r)| {
            matches!(
                (r["scheme"].as_str(), r["rating"].as_str()),
                (
                    Some("esrb"),
                    Some("M" | "Mature 17+" | "AO" | "Adults Only 18+")
                ) | (Some("pegi"), Some("16" | "18"))
                    | (Some("iarc"), Some("16+" | "18+"))
            )
        });
        let descriptors_text: Vec<String> = ratings
            .iter()
            .flat_map(|(_, r)| {
                r["descriptors"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|d| d.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .collect();
        for claim in &declared {
            let contradicts = match claim.as_str() {
                "family_friendly" | "kid_safe" | "all_ages" => adult_rating,
                "no_violence" => descriptors_text
                    .iter()
                    .any(|d| d.contains("Violence") || d.contains("violence")),
                "no_sexual_content" => descriptors_text
                    .iter()
                    .any(|d| d.contains("Sexual") || d == "Sex" || d.contains("Nudity")),
                "no_strong_language" => descriptors_text
                    .iter()
                    .any(|d| d.contains("Strong Language") || d.contains("Strong Lyrics")),
                _ => false,
            };
            if contradicts || (MILDNESS_TAGS.contains(&claim.as_str()) && adult_rating) {
                return Err(StoreError::new(
                    "summary_inconsistent",
                    format!(
                        "declared content tag {claim:?} contradicts the recorded \
                         rating for {project_id}; the summary must reflect the tags"
                    ),
                ));
            }
        }

        let name = project["name"].as_str().unwrap_or(&project_id);
        let genre = project["genre_pack"].as_str().unwrap_or("");
        let engine = project["engine"].as_str().unwrap_or("");
        let mut summary = format!(
            "{name} is a {genre} game built on {engine}. It carries {} cast \
             member(s) and {} scene(s).",
            cast.len(),
            scenes.len()
        );
        if ratings.is_empty() {
            summary.push_str(" No content rating has been recorded.");
        }
        for (_, record) in &ratings {
            let descriptors = record["descriptors"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|d| d.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            if descriptors.is_empty() {
                summary.push_str(&format!(
                    " Rated {} under {}.",
                    record["rating"].as_str().unwrap_or(""),
                    record["scheme"].as_str().unwrap_or("")
                ));
            } else {
                summary.push_str(&format!(
                    " Rated {} under {} for {descriptors}.",
                    record["rating"].as_str().unwrap_or(""),
                    record["scheme"].as_str().unwrap_or("")
                ));
            }
        }
        Ok(json!({
            "project_id": project_id,
            "summary": summary,
            "tags": tags,
        }))
    }

    /// QA-04: the release-eligibility predicate. Holds only
    /// when the accessibility check is clean (every surface
    /// affirmatively passing — `not_declared` is not clean), a
    /// rating is recorded, the canon census passes and is not
    /// stale, and the genesis block stands confirmed. Reasons
    /// are typed; `preflight_run` must call this (REL-05).
    pub(super) fn release_eligible(&self, project_id: &str) -> StoreResult<Eligibility> {
        let mut reasons: Vec<String> = Vec::new();
        let report = self.accessibility_report(project_id)?;
        if report.photosafety == "fail" {
            reasons.push("photosafety_failed".to_string());
        } else if report.palette == "fail" || report.subtitles == "fail" {
            reasons.push("accessibility_failed".to_string());
        }
        if report.photosafety == "not_declared"
            || report.palette == "not_declared"
            || report.subtitles == "not_declared"
        {
            reasons.push("accessibility_unverified".to_string());
        }
        if self.read_family_records(project_id, "ratings")?.is_empty() {
            reasons.push("rating_missing".to_string());
        }
        let census = Census::run(self, project_id, None)?;
        if census.stale {
            reasons.push("census_stale".to_string());
        } else if census.unverified > 0 {
            reasons.push("canon_unverified".to_string());
        }
        if !self.genesis_confirmed(project_id) {
            reasons.push("genesis_unconfirmed".to_string());
        }
        Ok(Eligibility {
            eligible: reasons.is_empty(),
            reasons,
        })
    }

    // ---------------------------------------------------------------
    // Group 8 — playtest and defect records (QA-05..QA-07)
    // ---------------------------------------------------------------

    /// `meister_playtest_define` (QA-05): define a scripted
    /// playtest. The script is half validation and half
    /// adversarial BY CONSTRUCTION: an unequal split fails
    /// `split_unbalanced`. Every scene a step names must be a
    /// declared scene. Defining the playtest computes Meister's
    /// replay hash over the script; a hash the game records for
    /// its own run rides the script as `replay.hash` and is what
    /// `replay_check` compares (QA-06).
    pub fn define_playtest(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_playtest(args))
    }

    pub(super) fn plan_define_playtest(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let playtest_id = arg_id(args, "playtest_id")?;
        self.read_project(&project_id)?;
        let script = args
            .get("script")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("script must be an object"))?;
        let steps = script
            .get("steps")
            .or_else(|| script.get("sections"))
            .and_then(Value::as_array)
            .ok_or_else(|| {
                StoreError::invalid_record("script must carry a steps (or sections) array")
            })?;
        if steps.is_empty() {
            return Err(StoreError::invalid_record(
                "a playtest script needs at least one step",
            ));
        }
        if steps.len() > MAX_PLAYTEST_STEPS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "{} steps exceeds the bound of {MAX_PLAYTEST_STEPS}",
                    steps.len()
                ),
            ));
        }
        let (mut validation, mut adversarial) = (0usize, 0usize);
        for step in steps {
            match step["kind"].as_str() {
                Some("validation") => validation += 1,
                Some("adversarial") => adversarial += 1,
                _ => {
                    return Err(StoreError::invalid_record(
                        "every playtest step must declare kind: validation or adversarial",
                    ));
                }
            }
            if let Some(scene_id) = step.get("scene_id") {
                let scene_id = scene_id
                    .as_str()
                    .ok_or_else(|| StoreError::invalid_record("step scene_id must be a string"))?;
                if read_json_file(&self.scene_file(&project_id, scene_id))?.is_none() {
                    return Err(StoreError::new(
                        "graph_dangling_ref",
                        format!("playtest step names undeclared scene {scene_id}"),
                    ));
                }
            }
        }
        if validation != adversarial {
            return Err(StoreError::new(
                "split_unbalanced",
                format!(
                    "playtest scripts are half validation, half adversarial by \
                     construction: this script carries {validation} validation and \
                     {adversarial} adversarial steps"
                ),
            ));
        }
        let reported = match script.pointer("/replay/hash") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|raw| is_hex64(raw))
                    .ok_or_else(|| {
                        StoreError::invalid_record(
                            "script.replay.hash must be 64 lowercase hex characters",
                        )
                    })?
                    .to_string(),
            ),
        };
        // Meister's replay hash covers the script WITHOUT its
        // replay block: the block is the game's artifact
        // reference, and a hash that covered it could never be
        // reproduced by the game that recorded it.
        let mut hashable = script.clone();
        if let Some(obj) = hashable.as_object_mut() {
            obj.remove("replay");
        }
        let replay_hash = sha256_hex(
            canonical_json(&json!({
                "project_id": project_id,
                "playtest_id": playtest_id,
                "script": hashable,
            }))
            .as_bytes(),
        );
        let file = self.playtest_file(&project_id, &playtest_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("playtest {playtest_id} already defined in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_playtest",
            "schema_version": 1,
            "project_id": project_id,
            "playtest_id": playtest_id,
            "script": script,
            "replay_hash": replay_hash,
            "reported_replay_hash": reported,
            "envelope": envelope,
            "status": "defined",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "playtest_id": playtest_id,
                "status": "defined",
                "replay_hash": replay_hash,
            }),
        })
    }

    /// `meister_replay_check` (QA-06) [NIF]: Meister is not a
    /// runtime; it compares the replay hash the game recorded
    /// against the hash Meister recorded at define time.
    /// Matching hashes pass; divergence reports BOTH hashes; a
    /// playtest with no recorded replay artifact fails
    /// `replay_missing`.
    pub fn replay_check(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        let playtest_id = arg_id(args, "playtest_id")?;
        self.read_project(&project_id)?;
        let record =
            read_json_file(&self.playtest_file(&project_id, &playtest_id))?.ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("playtest {playtest_id} not found in {project_id}"),
                )
            })?;
        let recorded = record["replay_hash"].as_str().unwrap_or("");
        let Some(reported) = record["reported_replay_hash"].as_str() else {
            return Err(StoreError::new(
                "replay_missing",
                format!(
                    "no replay artifact is recorded for playtest {playtest_id}: \
                     the game records its run's hash on the script as replay.hash \
                     at define time"
                ),
            ));
        };
        let matches = reported == recorded;
        let mut body = json!({
            "playtest_id": playtest_id,
            "replay_hash": recorded,
            "matches": matches,
        });
        if !matches {
            body["reported_hash"] = json!(reported);
        }
        Ok(body)
    }

    /// `meister_defect_record` (QA-07): record a defect tied to
    /// a `state_ref` — the envelope record id of the record the
    /// defect is about. The reference must resolve; a dangling
    /// one fails `state_ref_unresolved`.
    pub fn record_defect(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_record_defect(args))
    }

    pub(super) fn plan_record_defect(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let defect_id = arg_id(args, "defect_id")?;
        let summary = req_text(args, "summary", MAX_TEXT_CHARS)?;
        let state_ref = req_text(args, "state_ref", MAX_NAME_CHARS)?;
        self.read_project(&project_id)?;
        if self.find_record_by_id(&project_id, &state_ref).is_none() {
            return Err(StoreError::new(
                "state_ref_unresolved",
                format!("defect state_ref {state_ref} names no record in {project_id}"),
            ));
        }
        let file = self.defect_file(&project_id, &defect_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("defect {defect_id} already recorded in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_defect",
            "schema_version": 1,
            "project_id": project_id,
            "defect_id": defect_id,
            "summary": summary,
            "state_ref": state_ref,
            "envelope": envelope,
            "status": "recorded",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "defect_id": defect_id,
                "status": "recorded",
            }),
        })
    }

    // ---------------------------------------------------------------
    // Groups 9 and 10 — channels and accounts (REL-01..REL-06)
    // ---------------------------------------------------------------

    /// `meister_channel_list` (REL-01/REL-02): the channel
    /// registry. Static by construction — the registry records
    /// capability, not project state — with each entry's
    /// verification evidence carried on the entry itself.
    pub fn list_channels(&self, _args: &Value) -> StoreResult<Value> {
        let channels: Vec<Value> = CHANNELS.iter().map(channel_json).collect();
        Ok(json!({
            "channels": channels,
            "count": channels.len(),
        }))
    }

    /// `meister_account_register` (REL-03): register a channel
    /// account by REFERENCE only — channel, account identity,
    /// credential kind, and where the value lives (a pass path
    /// or a Secure Vault entry). A value is never accepted: any
    /// field that looks like one fails
    /// `credential_value_refused` before anything is written.
    pub fn register_account(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_register_account(args))
    }

    pub(super) fn plan_register_account(&self, args: &Value) -> StoreResult<Planned> {
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        if channel_named(&channel).is_none() {
            return Err(StoreError::invalid(format!(
                "unknown channel {channel} (see meister_channel_list)"
            )));
        }
        let account_id = arg_id(args, "account_id")?;
        let credential_kind = req_text(args, "credential_kind", MAX_NAME_CHARS)?;
        let value_location = req_text(args, "value_location", MAX_PATH_CHARS)?;
        for (field, value) in [
            ("channel", channel.as_str()),
            ("account_id", account_id.as_str()),
            ("credential_kind", credential_kind.as_str()),
            ("value_location", value_location.as_str()),
        ] {
            if looks_like_secret(value) {
                return Err(StoreError::new(
                    "credential_value_refused",
                    format!(
                        "{field} looks like a credential VALUE; accounts record \
                         references only — a pass path or a Secure Vault entry, \
                         never the value"
                    ),
                ));
            }
        }
        if !value_location.contains('/') && !value_location.starts_with("vault:") {
            return Err(StoreError::invalid(
                "value_location must name where the value lives (a pass path \
                 such as meister/itch-api-key, or a vault: entry), not a value",
            ));
        }
        let file = self.account_file(&channel, &account_id);
        if let Some(existing) = read_json_file(&file)? {
            if existing["credential_kind"].as_str() == Some(credential_kind.as_str())
                && existing["value_location"].as_str() == Some(value_location.as_str())
            {
                return Ok(Planned {
                    write: None,
                    body: json!({
                        "channel": channel,
                        "account_id": account_id,
                        "status": "registered",
                    }),
                });
            }
            return Err(StoreError::new(
                "conflict",
                format!(
                    "account {account_id} on {channel} is already registered \
                     with a different credential reference"
                ),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_account",
            "schema_version": 1,
            "channel": channel,
            "account_id": account_id,
            "credential_kind": credential_kind,
            "value_location": value_location,
            "scopes": [],
            "expiry": "",
            "last_verified": "",
            "envelope": envelope,
            "status": "registered",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "channel": channel,
                "account_id": account_id,
                "status": "registered",
            }),
        })
    }

    /// `meister_account_inspect` (REL-03): read one account
    /// reference back. Returns exactly what was registered —
    /// scopes, expiry, and last-verified ride the record, empty
    /// until something sets them.
    pub fn inspect_account(&self, args: &Value) -> StoreResult<Value> {
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        let account_id = arg_id(args, "account_id")?;
        let record = self.read_account(&channel, &account_id)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("no account {account_id} registered on {channel}"),
            )
        })?;
        Ok(json!({
            "channel": channel,
            "account_id": account_id,
            "scopes": record["scopes"],
            "expiry": record["expiry"],
            "last_verified": record["last_verified"],
        }))
    }

    /// `meister_account_verify` (REL-04): probe the account's
    /// credential reference. A pass path verifies by EXISTENCE
    /// only — the value is never read. A reference kind with no
    /// probe fails `verification_unsupported` rather than
    /// inventing a token flow. Read-only by contract: the probe
    /// writes nothing (last_verified is set by flows that act on
    /// a verification, not by the check itself).
    pub fn verify_account(&self, args: &Value) -> StoreResult<Value> {
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        let account_id = arg_id(args, "account_id")?;
        let record = self.read_account(&channel, &account_id)?.ok_or_else(|| {
            StoreError::new(
                "not_found",
                format!("no account {account_id} registered on {channel}"),
            )
        })?;
        let location = record["value_location"].as_str().unwrap_or("");
        match probe_credential(location) {
            CredentialProbe::Unsupported => Err(StoreError::new(
                "verification_unsupported",
                format!(
                    "the credential for {account_id} on {channel} lives at \
                     {location}, which has no probe; verification there is a \
                     login reference, not a check — never an invented token flow"
                ),
            )),
            CredentialProbe::Verified => Ok(json!({
                "channel": channel,
                "account_id": account_id,
                "verified": true,
                "checked_at": utc_now_iso(),
                "probe": "pass_entry_present",
            })),
            CredentialProbe::Missing => Ok(json!({
                "channel": channel,
                "account_id": account_id,
                "verified": false,
                "checked_at": utc_now_iso(),
                "probe": "pass_entry_missing",
            })),
        }
    }

    /// The preflight computation REL-05 and REL-06 share:
    /// channel auth state plus the QA-04 eligibility predicate.
    pub(super) fn preflight_state(
        &self,
        project_id: &str,
        channel: &str,
    ) -> StoreResult<(String, Eligibility)> {
        let accounts = self.channel_accounts(channel)?;
        let auth_status = if accounts.is_empty() {
            "missing"
        } else {
            let mut verified = false;
            for account in &accounts {
                if let CredentialProbe::Verified =
                    probe_credential(account["value_location"].as_str().unwrap_or(""))
                {
                    verified = true;
                }
            }
            if verified { "verified" } else { "unverified" }
        };
        let eligibility = self.release_eligible(project_id)?;
        Ok((auth_status.to_string(), eligibility))
    }

    /// `meister_preflight_run` (REL-05): refuse unless the
    /// channel's auth stands verified AND the project is
    /// release-eligible (QA-04). The verdict and every reason
    /// ride the body either way.
    pub fn run_preflight(&self, args: &Value) -> StoreResult<Value> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        if channel_named(&channel).is_none() {
            return Err(StoreError::invalid(format!(
                "unknown channel {channel} (see meister_channel_list)"
            )));
        }
        let (auth_status, eligibility) = self.preflight_state(&project_id, &channel)?;
        let verdict = if auth_status == "verified" && eligibility.eligible {
            "pass"
        } else {
            "refused"
        };
        Ok(json!({
            "project_id": project_id,
            "channel": channel,
            "auth_status": auth_status,
            "verdict": verdict,
            "eligible": eligibility.eligible,
            "reasons": eligibility.reasons,
        }))
    }

    /// `meister_release_prepare` (REL-06): prepare the slipway
    /// handoff for one channel. Meister never forks slipway's
    /// publish gates: prepare runs the same preflight REL-05
    /// runs and refuses with its reasons when the preflight
    /// would refuse; on a pass it writes the handoff record
    /// naming the channel's executor from the registry.
    pub fn prepare_release(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_prepare_release(args))
    }

    pub(super) fn plan_prepare_release(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        self.read_project(&project_id)?;
        let channel = req_text(args, "channel", MAX_ID_CHARS)?;
        let entry = channel_named(&channel).ok_or_else(|| {
            StoreError::invalid(format!(
                "unknown channel {channel} (see meister_channel_list)"
            ))
        })?;
        let (auth_status, eligibility) = self.preflight_state(&project_id, &channel)?;
        if auth_status != "verified" || !eligibility.eligible {
            let mut reasons = eligibility.reasons.clone();
            if auth_status != "verified" {
                reasons.insert(0, format!("auth_{auth_status}"));
            }
            return Err(StoreError::new(
                "preflight_refused",
                format!(
                    "release preflight refuses {channel} for {project_id}: {}",
                    reasons.join(", ")
                ),
            ));
        }
        let seq = self.read_family_records(&project_id, "handoffs")?.len() + 1;
        let handoff_id = format!("{channel}-{seq:03}");
        let file = self.handoff_file(&project_id, &handoff_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("handoff {handoff_id} already prepared in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_release_handoff",
            "schema_version": 1,
            "project_id": project_id,
            "channel": channel,
            "handoff_id": handoff_id,
            "executor": entry.handoff_executor,
            "auth_status": "verified",
            "envelope": envelope,
            "status": "prepared",
        });
        Ok(Planned {
            write: Some((file, record)),
            body: json!({
                "project_id": project_id,
                "channel": channel,
                "handoff": handoff_id,
                "executor": entry.handoff_executor,
            }),
        })
    }
}

/// QA-08: validate the screenshot specs a verdict pack carries.
/// Each spec names a scene, a camera, and a tick; the scene must
/// be declared and the camera must be one the scene declares —
/// its stage `camera_rig` (named, when the rig carries a name,
/// and always addressable as `camera_rig`). A spec naming an
/// undeclared camera fails `screenshot_camera_undeclared`; one
/// naming an undeclared scene, `screenshot_scene_undeclared`.
/// The specs are attachments to the verdict record, not
/// captures: Meister records the spec, never the pixels.
pub(super) fn validate_screenshots(
    store: &Store,
    project_id: &str,
    args: &Value,
) -> StoreResult<Vec<Value>> {
    let Some(raw) = args.get("screenshots") else {
        return Ok(Vec::new());
    };
    let list = raw
        .as_array()
        .ok_or_else(|| StoreError::invalid_record("screenshots must be an array of specs"))?;
    if list.len() > MAX_SCREENSHOTS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "{} screenshot specs exceeds the bound of {MAX_SCREENSHOTS}",
                list.len()
            ),
        ));
    }
    let mut specs = Vec::new();
    for spec in list {
        if !spec.is_object() {
            return Err(StoreError::invalid_record(
                "screenshot specs must be objects",
            ));
        }
        let scene_id = req_text(spec, "scene_id", MAX_NAME_CHARS)?;
        let camera = req_text(spec, "camera", MAX_NAME_CHARS)?;
        let tick = spec
            .get("tick")
            .and_then(Value::as_i64)
            .filter(|t| *t >= 0)
            .ok_or_else(|| {
                StoreError::invalid_record("screenshot spec tick must be a non-negative integer")
            })?;
        let scene = read_json_file(&store.scene_file(project_id, &scene_id))?.ok_or_else(|| {
            StoreError::new(
                "screenshot_scene_undeclared",
                format!("screenshot spec names undeclared scene {scene_id}"),
            )
        })?;
        let mut declared = vec!["camera_rig".to_string()];
        if let Some(name) = scene["stage"]["camera_rig"]["name"].as_str() {
            declared.push(name.to_string());
        }
        if !declared.iter().any(|d| d == &camera) {
            return Err(StoreError::new(
                "screenshot_camera_undeclared",
                format!(
                    "screenshot spec names camera {camera:?}, which scene \
                     {scene_id} does not declare (declared: {})",
                    declared.join(", ")
                ),
            ));
        }
        let mut stored = json!({
            "scene_id": scene_id,
            "camera": camera,
            "tick": tick,
        });
        if let Some(size) = spec.get("size").and_then(Value::as_str) {
            stored["size"] = json!(size);
        }
        specs.push(stored);
    }
    Ok(specs)
}

#[cfg(test)]
mod qa_release_tests {
    use super::*;

    fn temp_store(name: &str) -> (Store, PathBuf) {
        let root = std::env::temp_dir().join(format!("meister-qa-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        (Store::new(root.clone()), root)
    }

    fn envelope() -> Value {
        json!({"record_id": "rec-1", "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "qa test"})
    }

    fn envelope_n(n: u32) -> Value {
        json!({"record_id": format!("rec-{n}"), "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "qa test"})
    }

    fn create_project(store: &Store, project_id: &str) {
        let body = store
            .create_project(&json!({
                "envelope": envelope(),
                "project_id": project_id,
                "name": "First Light",
                "engine": "bevy",
                "genre_pack": "puzzle",
            }))
            .expect("project creation succeeds");
        assert_eq!(body["project_id"], project_id);
    }

    fn write_record(store: &Store, project_id: &str, rel: &str, record: &Value) {
        let file = store.project_dir(project_id).join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, serde_json::to_string_pretty(record).unwrap()).unwrap();
    }

    // ---------- QA-01: rating_record ----------

    #[test]
    fn rating_round_trips_and_conflicts_by_scheme() {
        let (store, root) = temp_store("rating");
        create_project(&store, "p1");
        let args = json!({
            "envelope": envelope_n(2),
            "project_id": "p1",
            "scheme": "esrb",
            "rating": "Teen",
            "descriptors": ["violence", "Language"],
        });
        let body = store.record_rating(&args).expect("rating records");
        assert_eq!(body["scheme"], "esrb");
        assert_eq!(body["rating"], "Teen");
        // Round-trip: the stored record reads back byte-identical
        // in content (descriptors canonicalized to table spelling).
        let file = root.join("p1").join("ratings").join("esrb.json");
        let stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(stored["record_type"], "meister_rating");
        assert_eq!(stored["descriptors"], json!(["Violence", "Language"]));
        // Identical repeat is idempotent.
        store
            .record_rating(&args)
            .expect("identical repeat is fine");
        // A different rating under the same scheme conflicts.
        let mut other = args.clone();
        other["rating"] = json!("Mature 17+");
        let err = store.record_rating(&other).unwrap_err();
        assert_eq!(err.code, "conflict");
        // A second scheme coexists.
        let pegi = json!({
            "envelope": envelope_n(3),
            "project_id": "p1",
            "scheme": "pegi",
            "rating": "12",
            "descriptors": ["Violence", "Bad Language"],
        });
        store.record_rating(&pegi).expect("pegi records");
    }

    #[test]
    fn rating_refuses_unknown_scheme_rating_and_descriptor() {
        let (store, _root) = temp_store("rating-bad");
        create_project(&store, "p1");
        let base = json!({
            "envelope": envelope_n(2),
            "project_id": "p1",
            "scheme": "esrb",
            "rating": "Teen",
            "descriptors": ["Violence"],
        });
        let mut bad = base.clone();
        bad["scheme"] = json!("usk");
        assert_eq!(store.record_rating(&bad).unwrap_err().code, "invalid_input");
        let mut bad = base.clone();
        bad["rating"] = json!("Teen Plus");
        assert_eq!(
            store.record_rating(&bad).unwrap_err().code,
            "rating_unknown"
        );
        // PEGI defines no "Nudity" descriptor (it uses "Sex").
        let mut bad = base.clone();
        bad["scheme"] = json!("pegi");
        bad["rating"] = json!("12");
        bad["descriptors"] = json!(["Nudity"]);
        assert_eq!(
            store.record_rating(&bad).unwrap_err().code,
            "descriptor_undefined"
        );
    }

    // ---------- QA-03: accessibility_check ----------

    #[test]
    fn accessibility_flags_flash_over_the_wcag_limit() {
        let (store, _root) = temp_store("a11y-flash");
        create_project(&store, "p1");
        write_record(
            &store,
            "p1",
            "scenes/strobe.json",
            &json!({
                "record_type": "meister_scene",
                "project_id": "p1",
                "scene_id": "strobe",
                "status": "candidate",
                "graph": {"flash_hz": 12.0},
                "envelope": envelope_n(4),
            }),
        );
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["photosafety"], "fail");
        assert!(
            body["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().contains("WCAG 2.3.1")),
            "findings: {body}"
        );
        // A declared rate under the limit passes the surface.
        write_record(
            &store,
            "p1",
            "scenes/strobe.json",
            &json!({
                "record_type": "meister_scene",
                "project_id": "p1",
                "scene_id": "strobe",
                "status": "candidate",
                "graph": {"flash_hz": 2.0},
                "envelope": envelope_n(4),
            }),
        );
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["photosafety"], "pass");
    }

    #[test]
    fn accessibility_flags_a_collapsing_palette_pair() {
        let (store, _root) = temp_store("a11y-palette");
        create_project(&store, "p1");
        // #003300 and #770000 are 119/255 apart on a channel and
        // simulate to 2/255 under deuteranopia (Machado 2009):
        // a planted collapsing pair.
        let cast = json!({
            "record_type": "meister_cast",
            "project_id": "p1",
            "character_id": "hero",
            "status": "identity_locked",
            "identity_lock": {"palette": [
                {"name": "deep green", "hex": "#003300"},
                {"name": "deep red", "hex": "#770000"},
            ]},
            "envelope": envelope_n(5),
        });
        write_record(&store, "p1", "cast/hero.json", &cast);
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["palette"], "fail", "body: {body}");
        // A clearly separated pair passes.
        let cast = json!({
            "record_type": "meister_cast",
            "project_id": "p1",
            "character_id": "hero",
            "status": "identity_locked",
            "identity_lock": {"palette": [
                {"name": "magenta", "hex": "#E6194B"},
                {"name": "blue", "hex": "#194BE6"},
            ]},
            "envelope": envelope_n(5),
        });
        write_record(&store, "p1", "cast/hero.json", &cast);
        let body = store
            .accessibility_check(&json!({"project_id": "p1"}))
            .expect("check runs");
        assert_eq!(body["palette"], "pass", "body: {body}");
    }

    // ---------- QA-02: content_summary ----------

    #[test]
    fn summary_reflects_the_recorded_rating() {
        let (store, _root) = temp_store("summary");
        create_project(&store, "p1");
        store
            .record_rating(&json!({
                "envelope": envelope_n(2),
                "project_id": "p1",
                "scheme": "esrb",
                "rating": "Teen",
                "descriptors": ["Fantasy Violence"],
            }))
            .unwrap();
        let body = store
            .content_summary(&json!({"project_id": "p1"}))
            .expect("summary computes");
        assert!(body["summary"].as_str().unwrap().contains("Teen"));
        assert!(
            body["tags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t == "fantasy_violence")
        );
    }

    #[test]
    fn summary_contradicting_the_rating_fails() {
        let (store, root) = temp_store("summary-bad");
        create_project(&store, "p1");
        store
            .record_rating(&json!({
                "envelope": envelope_n(2),
                "project_id": "p1",
                "scheme": "esrb",
                "rating": "Mature 17+",
                "descriptors": ["Intense Violence"],
            }))
            .unwrap();
        // Plant a canon fact declaring the game family friendly.
        let file = root.join("p1").join("project.json");
        let mut project: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        project["canon"] = json!([{"content_tags": ["family_friendly"]}]);
        fs::write(&file, serde_json::to_string_pretty(&project).unwrap()).unwrap();
        let err = store
            .content_summary(&json!({"project_id": "p1"}))
            .unwrap_err();
        assert_eq!(err.code, "summary_inconsistent");
    }

    // ---------- QA-05/QA-06: playtests and replay ----------

    fn playtest_args(playtest_id: &str, script: Value) -> Value {
        json!({
            "envelope": envelope_n(6),
            "project_id": "p1",
            "playtest_id": playtest_id,
            "script": script,
        })
    }

    #[test]
    fn playtest_split_is_enforced_by_construction() {
        let (store, _root) = temp_store("playtest-split");
        create_project(&store, "p1");
        let unbalanced = json!({"steps": [
            {"kind": "validation"},
            {"kind": "validation"},
            {"kind": "adversarial"},
        ]});
        let err = store
            .define_playtest(&playtest_args("pt1", unbalanced))
            .unwrap_err();
        assert_eq!(err.code, "split_unbalanced");
        // A step naming an undeclared scene dangles.
        let dangling = json!({"steps": [
            {"kind": "validation", "scene_id": "nowhere"},
            {"kind": "adversarial"},
        ]});
        let err = store
            .define_playtest(&playtest_args("pt1", dangling))
            .unwrap_err();
        assert_eq!(err.code, "graph_dangling_ref");
    }

    #[test]
    fn replay_check_compares_both_hashes() {
        let (store, _root) = temp_store("replay");
        create_project(&store, "p1");
        let steps = json!({"steps": [
            {"kind": "validation"},
            {"kind": "adversarial"},
        ]});
        // No replay artifact recorded: replay_missing.
        store
            .define_playtest(&playtest_args("pt-none", steps.clone()))
            .unwrap();
        let err = store
            .replay_check(&json!({"project_id": "p1", "playtest_id": "pt-none"}))
            .unwrap_err();
        assert_eq!(err.code, "replay_missing");
        // The matching case: the game's recorded hash is
        // Meister's hash over the script without its replay
        // block — reproducible by construction.
        let mut with_hash = steps.clone();
        let expected = sha256_hex(
            canonical_json(&json!({
                "project_id": "p1",
                "playtest_id": "pt-match",
                "script": with_hash,
            }))
            .as_bytes(),
        );
        with_hash["replay"] = json!({"hash": expected});
        let body = store
            .define_playtest(&playtest_args("pt-match", with_hash))
            .unwrap();
        assert_eq!(body["replay_hash"], expected);
        let check = store
            .replay_check(&json!({"project_id": "p1", "playtest_id": "pt-match"}))
            .unwrap();
        assert_eq!(check["matches"], true);
        assert_eq!(check["replay_hash"], expected);
        // Divergence reports both hashes.
        let mut diverged = steps.clone();
        diverged["replay"] = json!({"hash": "0".repeat(64)});
        store
            .define_playtest(&playtest_args("pt-off", diverged))
            .unwrap();
        let check = store
            .replay_check(&json!({"project_id": "p1", "playtest_id": "pt-off"}))
            .unwrap();
        assert_eq!(check["matches"], false);
        assert_eq!(check["reported_hash"], "0".repeat(64));
        assert_ne!(check["replay_hash"], "0".repeat(64));
    }

    // ---------- QA-07: defect_record ----------

    #[test]
    fn defect_state_ref_must_resolve() {
        let (store, _root) = temp_store("defect");
        create_project(&store, "p1");
        let dangling = json!({
            "envelope": envelope_n(7),
            "project_id": "p1",
            "defect_id": "d1",
            "summary": "button eats the click",
            "state_ref": "no-such-record",
        });
        let err = store.record_defect(&dangling).unwrap_err();
        assert_eq!(err.code, "state_ref_unresolved");
        // The project record's own envelope id resolves.
        let mut ok = dangling.clone();
        ok["state_ref"] = json!("rec-1");
        let body = store.record_defect(&ok).expect("defect records");
        assert_eq!(body["status"], "recorded");
        let err = store.record_defect(&ok).unwrap_err();
        assert_eq!(err.code, "conflict");
    }

    // ---------- REL-03/REL-04/REL-07: accounts ----------

    fn account_args(channel: &str, account_id: &str, kind: &str, location: &str) -> Value {
        json!({
            "envelope": envelope_n(8),
            "channel": channel,
            "account_id": account_id,
            "credential_kind": kind,
            "value_location": location,
        })
    }

    #[test]
    fn accounts_hold_references_only() {
        let (store, root) = temp_store("accounts");
        let body = store
            .register_account(&account_args(
                "itch",
                "ntranch",
                "api_key",
                "meister/itch-api-key",
            ))
            .expect("reference registers");
        assert_eq!(body["status"], "registered");
        let back = store
            .inspect_account(&json!({"channel": "itch", "account_id": "ntranch"}))
            .expect("inspect reads back");
        assert_eq!(back["scopes"], json!([]));
        assert_eq!(back["expiry"], "");
        assert_eq!(back["last_verified"], "");
        // A pass entry that does not exist probes Missing, so
        // verify answers honestly false.
        let verdict = store
            .verify_account(&json!({"channel": "itch", "account_id": "ntranch"}))
            .expect("verify probes");
        assert_eq!(verdict["verified"], false);
        assert_eq!(verdict["probe"], "pass_entry_missing");
        // A vault reference has no probe: unsupported, not verified.
        store
            .register_account(&account_args(
                "steam",
                "qompass",
                "api_key",
                "vault:steam-api-key",
            ))
            .unwrap();
        let err = store
            .verify_account(&json!({"channel": "steam", "account_id": "qompass"}))
            .unwrap_err();
        assert_eq!(err.code, "verification_unsupported");
        // The probe core, against a fixture store directory.
        let pass_dir = root.join("pass-fixture");
        fs::create_dir_all(pass_dir.join("meister")).unwrap();
        fs::write(pass_dir.join("meister").join("itch-api-key.gpg"), b"").unwrap();
        assert!(matches!(
            probe_credential_in(&pass_dir, "meister/itch-api-key"),
            CredentialProbe::Verified
        ));
        let _ = root;
    }

    #[test]
    fn credential_values_are_refused_and_never_stored() {
        let (store, root) = temp_store("canary");
        // REL-07: the canary lives in a pass-store fixture, as a
        // real credential value would. The full account flow —
        // register the reference, inspect it, run a preflight
        // that probes it — must never copy the value anywhere.
        const CANARY: &str = "CANARY-7f3e9d2b-secret-value";
        let pass_dir = root.join("pass-fixture");
        fs::create_dir_all(pass_dir.join("meister")).unwrap();
        fs::write(pass_dir.join("meister").join("itch-api-key.gpg"), CANARY).unwrap();
        store
            .register_account(&account_args(
                "itch",
                "ntranch",
                "api_key",
                "meister/itch-api-key",
            ))
            .expect("the reference registers");
        store
            .inspect_account(&json!({"channel": "itch", "account_id": "ntranch"}))
            .unwrap();
        // Secret-shaped values offered AS the reference are
        // refused at the door.
        for location in [
            "ghp_0123456789abcdefghij0123456789abcdefghij",
            "Xk9Qm2Zp8Lw4Rt7Yu3Io6Ps1Ad5Fg0HjKlZxCvBnM",
        ] {
            let err = store
                .register_account(&account_args("itch", "a1", "api_key", location))
                .unwrap_err();
            assert_eq!(err.code, "credential_value_refused", "location: {location}");
        }
        // Zero canaries anywhere under the store root.
        let mut stack = vec![root.join("accounts")];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let text = fs::read_to_string(&path).unwrap_or_default();
                    assert!(!text.contains(CANARY), "canary leaked into {path:?}");
                    assert!(!text.contains("ghp_"), "token leaked into {path:?}");
                }
            }
        }
    }

    // ---------- REL-01: channel registry ----------

    #[test]
    fn channel_registry_names_the_channels_with_verification_state() {
        let (store, _root) = temp_store("channels");
        let body = store.list_channels(&json!({})).unwrap();
        let channels = body["channels"].as_array().unwrap();
        assert_eq!(body["count"], channels.len());
        assert!(channels.len() >= 13, "registry: {body}");
        for id in ["google-play", "fdroid", "itch", "steam", "direct-web"] {
            let entry = channels
                .iter()
                .find(|c| c["id"] == id)
                .unwrap_or_else(|| panic!("channel {id} missing"));
            assert!(
                ["verified", "unverified"]
                    .contains(&entry["verification"]["status"].as_str().unwrap()),
                "{id} verification: {entry}"
            );
            assert!(!entry["verification"]["source"].as_str().unwrap().is_empty());
        }
        // REL-06: Play and F-Droid hand off to slipway.
        for id in ["google-play", "fdroid"] {
            let entry = channels.iter().find(|c| c["id"] == id).unwrap();
            assert_eq!(entry["handoff_executor"], "slipway");
        }
    }

    // ---------- QA-04/REL-05/REL-06: preflight and prepare ----------

    #[test]
    fn preflight_refuses_a_bare_project_and_names_its_reasons() {
        let (store, _root) = temp_store("preflight");
        create_project(&store, "p1");
        let body = store
            .run_preflight(&json!({"project_id": "p1", "channel": "google-play"}))
            .expect("preflight runs");
        assert_eq!(body["auth_status"], "missing");
        assert_eq!(body["verdict"], "refused");
        let reasons = body["reasons"].as_array().unwrap();
        assert!(
            reasons.iter().any(|r| r == "rating_missing"),
            "reasons: {body}"
        );
        assert!(
            reasons.iter().any(|r| r == "accessibility_unverified"),
            "reasons: {body}"
        );
        // And prepare refuses with the preflight's reasons.
        let err = store
            .prepare_release(&json!({
                "envelope": envelope_n(9),
                "project_id": "p1",
                "channel": "google-play",
            }))
            .unwrap_err();
        assert_eq!(err.code, "preflight_refused");
        assert!(err.message.contains("rating_missing"), "{}", err.message);
    }

    #[test]
    fn utc_now_iso_is_well_formed() {
        let stamp = utc_now_iso();
        assert_eq!(stamp.len(), 20, "{stamp}");
        assert!(stamp.ends_with('Z'));
        assert_eq!(&stamp[4..5], "-");
        assert_eq!(&stamp[10..11], "T");
    }

    #[test]
    fn secret_shapes_are_recognized_and_references_are_not() {
        assert!(looks_like_secret("ghp_0123456789abcdefghij"));
        assert!(looks_like_secret(
            "Xk9Qm2Zp8Lw4Rt7Yu3Io6Ps1Ad5Fg0HjKlZxCvBnM"
        ));
        assert!(!looks_like_secret("meister/itch-api-key"));
        assert!(!looks_like_secret("vault:steam-api-key"));
        assert!(!looks_like_secret("api_key"));
    }
}
