//! Gates for persona-core: the ITEM5-SPEC oracles as tests.
//! At least half are adversarial — named refusals, never panics.

use persona_core::{
    BakeToken, Frame, PersonaSpec, Segment, Token, arkit_to_frame, bake, closed_tags,
    emotion_events, extract_emotions, load_spec, phoneme_pose, resolve_markers, sha256_hex,
    split_phonemes,
};
use serde_json::{Value, json};

const TOL: f32 = 1e-4;

fn close(frame: &Frame, id: &str, want: f32) {
    let got = frame.values[id];
    assert!((got - want).abs() <= TOL, "{id}: got {got}, want {want}");
}

fn spec() -> PersonaSpec {
    load_spec(&PersonaSpec::default_document().to_string()).unwrap()
}

// ---------- validation: A1 mapper oracles ----------

#[test]
fn arkit_all_zeros_oracle() {
    let f = arkit_to_frame(&[0.0; 52]).unwrap();
    close(&f, "ParamMouthOpenY", 0.0);
    close(&f, "ParamJawOpen", 0.0);
    close(&f, "ParamMouthForm", 0.5);
    close(&f, "ParamMouthShrug", 0.0);
    close(&f, "ParamMouthFunnel", 0.0);
    close(&f, "ParamMouthPuckerWiden", 0.0);
    close(&f, "ParamMouthPressLipOpen", 0.0);
    close(&f, "ParamMouthX", 0.0);
    close(&f, "ParamCheekPuffC", 0.0);
    close(&f, "ParamEyeLOpen", 1.0);
    close(&f, "ParamEyeROpen", 1.0);
    close(&f, "ParamBrowLY", 0.0);
    close(&f, "ParamBrowRY", 0.0);
}

#[test]
fn arkit_planted_weights_oracle() {
    let mut w = [0.0f32; 52];
    w[17] = 0.5;
    let f = arkit_to_frame(&w).unwrap();
    close(&f, "ParamJawOpen", 0.75);
    close(&f, "ParamMouthOpenY", 0.75);

    let mut w = [0.0f32; 52];
    w[17] = 1.0;
    w[18] = 1.0;
    close(&arkit_to_frame(&w).unwrap(), "ParamMouthOpenY", 0.0);

    let mut w = [0.0f32; 52];
    w[23] = 0.8;
    w[24] = 0.8;
    close(&arkit_to_frame(&w).unwrap(), "ParamMouthForm", 0.9);

    let mut w = [0.0f32; 52];
    w[25] = 0.8;
    w[26] = 0.8;
    close(&arkit_to_frame(&w).unwrap(), "ParamMouthForm", 0.1);

    let mut w = [0.0f32; 52];
    w[20] = 0.7;
    close(&arkit_to_frame(&w).unwrap(), "ParamMouthPuckerWiden", -0.7);

    let mut w = [0.0f32; 52];
    w[0] = 1.0;
    close(&arkit_to_frame(&w).unwrap(), "ParamEyeLOpen", 0.0);

    let mut w = [0.0f32; 52];
    w[6] = 1.0;
    close(&arkit_to_frame(&w).unwrap(), "ParamEyeLOpen", 2.0);

    let mut w = [0.0f32; 52];
    w[44] = 0.6;
    close(&arkit_to_frame(&w).unwrap(), "ParamBrowLY", 0.6);
}

#[test]
fn arkit_all_ones_stay_in_declared_ranges() {
    let f = arkit_to_frame(&[1.0; 52]).unwrap();
    for decl in persona_core::PARAMS {
        let v = f.values[decl.id];
        assert!(
            (decl.min - TOL..=decl.max + TOL).contains(&v),
            "{} = {v} outside [{}, {}]",
            decl.id,
            decl.min,
            decl.max
        );
    }
}

#[test]
fn frame_jsonl_is_c4_shaped() {
    let f = arkit_to_frame(&[0.0; 52]).unwrap();
    let line: Value = serde_json::from_str(&f.to_jsonl(3, 1.25)).unwrap();
    assert_eq!(line["i"], json!(3));
    assert_eq!(line["t"], json!(1.25));
    assert_eq!(line["face"], json!("estate-faceparams/1"));
    assert_eq!(line["p"]["ParamEyeLOpen"], json!(1.0));
    assert_eq!(line["p"].as_object().unwrap().len(), 17);
}

#[test]
fn frame_lerp_keeps_absent_fields_absent() {
    let a = phoneme_pose("b");
    let b = phoneme_pose("ɑ");
    let mid = a.lerp(&b, 0.5);
    assert_eq!(mid.values.len(), 9);
    close(&mid, "ParamMouthOpenY", 0.45);
}

// ---------- validation: phoneme table + bake ----------

#[test]
fn phoneme_table_is_the_spec_table() {
    // Spot values from ITEM5-SPEC.json, consumed — not retyped —
    // by the crate; the counts pin the whole table's shape.
    assert_eq!(closed_tags().len(), 17);
    close(&phoneme_pose("p"), "ParamCheekPuffC", 0.8);
    close(&phoneme_pose("ɑ"), "ParamMouthOpenY", 0.9);
    close(&phoneme_pose("ɑ"), "ParamJawOpen", 1.0);
    close(&phoneme_pose("s"), "ParamMouthPressLipOpen", 0.9);
    close(&phoneme_pose("w"), "ParamMouthFunnel", 1.0);
}

#[test]
fn split_skips_marks_whitespace_and_non_keys() {
    assert_eq!(split_phonemes("ˈhəˌloː"), vec!["h", "ə", "l"]);
    assert_eq!(split_phonemes("SIL ə"), vec!["SIL", "ə"]);
    assert_eq!(split_phonemes(""), Vec::<String>::new());
}

#[test]
fn bake_stamps_phonemes_evenly_across_the_token() {
    let tokens = [BakeToken {
        text: "ha".into(),
        whitespace: String::new(),
        phonemes: "hə".into(),
        start_seconds: 2.0,
        duration_seconds: 0.4,
    }];
    let baked = bake(&spec(), "ha", &tokens).unwrap();
    assert_eq!(baked.frames.len(), 2);
    assert!((baked.frames[0].t_seconds - 2.0).abs() < 1e-9);
    assert!((baked.frames[1].t_seconds - 2.2).abs() < 1e-9);
    close(&baked.frames[0].frame, "ParamMouthPressLipOpen", 0.5);
    close(&baked.frames[1].frame, "ParamMouthOpenY", 0.3);
}

// ---------- validation: emotion round-trip ----------

#[test]
fn emotion_round_trip_offset_zero() {
    let ex = extract_emotions("[EMOTION:😊]hello").unwrap();
    assert_eq!(ex.clean_text, "hello");
    assert_eq!(ex.markers.len(), 1);
    assert_eq!(ex.markers[0].offset, 0);
    let segments = [Segment {
        tokens: vec![Token {
            text: "hello".into(),
            whitespace: String::new(),
            start_seconds: 1.5,
        }],
    }];
    let timed = resolve_markers(&ex.markers, &segments).unwrap();
    assert_eq!(timed[0].fire_seconds, 1.5);
    let events = emotion_events(&spec(), &timed).unwrap();
    assert_eq!(events[0].expression, "happy");
    assert_eq!(events[0].motion_group, "Happy");
    assert_eq!(events[0].revert_seconds, Some(4.5));
}

#[test]
fn emotion_round_trip_adjacent_tags_override() {
    let ex = extract_emotions("[EMOTION:😊][EMOTION:😢]hey").unwrap();
    assert_eq!(ex.clean_text, "hey");
    assert_eq!(ex.markers.len(), 2);
    assert!(ex.markers.iter().all(|m| m.offset == 0));
    let segments = [Segment {
        tokens: vec![Token {
            text: "hey".into(),
            whitespace: String::new(),
            start_seconds: 0.0,
        }],
    }];
    let timed = resolve_markers(&ex.markers, &segments).unwrap();
    let events = emotion_events(&spec(), &timed).unwrap();
    assert_eq!(events.len(), 2);
    // The second tag fires inside the first's hold: the first
    // event is overridden, the second reverts at +3.0 s.
    assert_eq!(events[0].revert_seconds, None);
    assert_eq!(events[1].expression, "sad");
    assert_eq!(events[1].revert_seconds, Some(3.0));
}

#[test]
fn emotion_round_trip_late_segment_cursor() {
    let ex = extract_emotions("one two [EMOTION:🔥]three").unwrap();
    assert_eq!(ex.clean_text, "one two three");
    assert_eq!(ex.markers[0].offset, 8);
    let segments = [
        Segment {
            tokens: vec![
                Token {
                    text: "one".into(),
                    whitespace: " ".into(),
                    start_seconds: 0.0,
                },
                Token {
                    text: "two".into(),
                    whitespace: " ".into(),
                    start_seconds: 0.4,
                },
            ],
        },
        Segment {
            tokens: vec![Token {
                text: "three".into(),
                whitespace: String::new(),
                start_seconds: 0.9,
            }],
        },
    ];
    let timed = resolve_markers(&ex.markers, &segments).unwrap();
    assert_eq!(timed.len(), 1);
    assert_eq!(timed[0].fire_seconds, 0.9);
    let events = emotion_events(&spec(), &timed).unwrap();
    assert_eq!(events[0].expression, "passionate");
    assert_eq!(events[0].motion_group, "Excited");
}

#[test]
fn bake_combines_lipsync_and_emotion() {
    let tokens = [BakeToken {
        text: "hi".into(),
        whitespace: String::new(),
        phonemes: "hA".into(),
        start_seconds: 0.0,
        duration_seconds: 0.2,
    }];
    let baked = bake(&spec(), "[EMOTION:😊]hi", &tokens).unwrap();
    assert_eq!(baked.clean_text, "hi");
    assert_eq!(baked.frames.len(), 2);
    assert_eq!(baked.events.len(), 1);
    assert_eq!(baked.events[0].expression, "happy");
    let doc = persona_core::bake_document(&spec(), &baked);
    assert_eq!(doc["format"], json!("persona-bake/1"));
    assert_eq!(doc["spec_sha256"], json!(spec().sha256));
    assert_eq!(doc["frames"][0]["face"], json!("estate-faceparams/1"));
}

#[test]
fn default_spec_loads_and_hashes_canonically() {
    let a = spec();
    assert_eq!(a.tags.len(), 17);
    assert_eq!(a.hold_seconds, 3.0);
    assert_eq!(a.neutral_expression, "neutral");
    assert_eq!(a.neutral_motion_group, "Talking");
    // Key order in the source text does not change the identity.
    let mut doc = PersonaSpec::default_document();
    let tags = doc["tags"].take();
    let mut reordered = json!({"tags": tags, "neutral": doc["neutral"].clone(),
                               "hold_seconds": 3.0, "format": "persona-emotion/1"});
    let b = load_spec(&reordered.to_string()).unwrap();
    assert_eq!(a.sha256, b.sha256);
    let _ = &mut reordered;
    // SHA-256 known answer (FIPS 180-4 example).
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

// ---------- adversarial ----------

#[test]
fn adv_arkit_wrong_length_is_named_refusal() {
    for len in [0usize, 51, 53] {
        let err = arkit_to_frame(&vec![0.0; len]).unwrap_err();
        assert_eq!(err.code, "arkit_len", "len {len}");
    }
}

#[test]
fn adv_arkit_nonfinite_is_named_refusal() {
    let mut w = [0.0f32; 52];
    w[17] = f32::NAN;
    assert_eq!(arkit_to_frame(&w).unwrap_err().code, "arkit_nonfinite");
    w[17] = f32::INFINITY;
    assert_eq!(arkit_to_frame(&w).unwrap_err().code, "arkit_nonfinite");
}

#[test]
fn adv_unknown_phoneme_falls_back_to_neutral() {
    // 'x' is part of no key: split drops it; a direct lookup of
    // an unknown key is the Neutral pose, never an error.
    assert_eq!(split_phonemes("x"), Vec::<String>::new());
    let f = phoneme_pose("x");
    assert!(f.values.values().all(|v| *v == 0.0));
}

#[test]
fn adv_unknown_tag_in_runtime_text_is_named_error() {
    let ex = extract_emotions("[EMOTION:🚀]go").unwrap();
    let segments = [Segment {
        tokens: vec![Token {
            text: "go".into(),
            whitespace: String::new(),
            start_seconds: 0.0,
        }],
    }];
    let timed = resolve_markers(&ex.markers, &segments).unwrap();
    let err = emotion_events(&spec(), &timed).unwrap_err();
    assert_eq!(err.code, "unknown_tag");
}

#[test]
fn adv_empty_tag_is_skipped_not_recorded() {
    let ex = extract_emotions("a[EMOTION:]b").unwrap();
    assert_eq!(ex.clean_text, "ab");
    assert!(ex.markers.is_empty());
    assert_eq!(ex.empty_tags_skipped, 1);
}

#[test]
fn adv_unterminated_tag_is_named_refusal() {
    let err = extract_emotions("a[EMOTION:😊").unwrap_err();
    assert_eq!(err.code, "emotion_unterminated");
}

#[test]
fn adv_marker_beyond_tokens_is_named_refusal() {
    let ex = extract_emotions("go [EMOTION:😊]").unwrap();
    let segments = [Segment {
        tokens: vec![Token {
            text: "go".into(),
            whitespace: String::new(),
            start_seconds: 0.0,
        }],
    }];
    let err = resolve_markers(&ex.markers, &segments).unwrap_err();
    assert_eq!(err.code, "marker_uncovered");
}

#[test]
fn adv_spec_bad_json_and_wrong_format_refuse() {
    assert_eq!(load_spec("{not json").unwrap_err().code, "spec_json");
    let mut doc = PersonaSpec::default_document();
    doc["format"] = json!("persona-emotion/2");
    assert_eq!(load_spec(&doc.to_string()).unwrap_err().code, "spec_format");
}

#[test]
fn adv_spec_missing_fields_and_bad_hold_refuse() {
    let mut doc = PersonaSpec::default_document();
    doc.as_object_mut().unwrap().remove("tags");
    assert_eq!(load_spec(&doc.to_string()).unwrap_err().code, "spec_field");
    let mut doc = PersonaSpec::default_document();
    doc["hold_seconds"] = json!(0);
    assert_eq!(load_spec(&doc.to_string()).unwrap_err().code, "spec_hold");
    let mut doc = PersonaSpec::default_document();
    doc["hold_seconds"] = json!(-1.5);
    assert_eq!(load_spec(&doc.to_string()).unwrap_err().code, "spec_hold");
}

#[test]
fn adv_spec_unknown_and_duplicate_tags_refuse() {
    let mut doc = PersonaSpec::default_document();
    doc["tags"] = json!([{"tag": "🚀", "expression": "rocket", "motion_group": "Excited"}]);
    assert_eq!(
        load_spec(&doc.to_string()).unwrap_err().code,
        "spec_unknown_tag"
    );
    let mut doc = PersonaSpec::default_document();
    let first = doc["tags"][0].clone();
    doc["tags"].as_array_mut().unwrap().push(first);
    assert_eq!(
        load_spec(&doc.to_string()).unwrap_err().code,
        "spec_duplicate_tag"
    );
}

#[test]
fn adv_spec_tag_mapping_mismatch_refuses() {
    let mut doc = PersonaSpec::default_document();
    doc["tags"][0]["expression"] = json!("not_happy");
    assert_eq!(
        load_spec(&doc.to_string()).unwrap_err().code,
        "spec_tag_mismatch"
    );
}

#[test]
fn adv_bake_negative_timing_refuses() {
    let tokens = [BakeToken {
        text: "ha".into(),
        whitespace: String::new(),
        phonemes: "h".into(),
        start_seconds: -0.1,
        duration_seconds: 0.2,
    }];
    let err = bake(&spec(), "ha", &tokens).unwrap_err();
    assert_eq!(err.code, "token_time");
    let tokens = [BakeToken {
        text: "ha".into(),
        whitespace: String::new(),
        phonemes: "h".into(),
        start_seconds: 0.0,
        duration_seconds: f64::NAN,
    }];
    let err = bake(&spec(), "ha", &tokens).unwrap_err();
    assert_eq!(err.code, "token_time");
}

// ---------- item 10: aituber crosswalk ----------

use persona_core::{
    AituberTag, NEUTRAL_STATE_TAG, aituber_text_to_emotion, emotion_text_to_aituber,
    emotion_to_aituber, parse_aituber,
};

#[test]
fn crosswalk_pairs_match_the_closed_set_rows() {
    // Each paired emoji's (expression, motion_group) in the
    // item-5 tables is the design of record's stated row.
    let spec = spec();
    let row = |tag: &str| {
        let entry = spec.tags.iter().find(|t| t.tag == tag).unwrap();
        (entry.expression.as_str(), entry.motion_group.as_str())
    };
    assert_eq!(row("😊"), ("happy", "Happy"));
    assert_eq!(row("😢"), ("sad", "Sad"));
    assert_eq!(row("😤"), ("frustrated", "Angry"));
    assert_eq!(row("😲"), ("shocked", "Surprised"));
    assert_eq!(row("😎"), ("cool", "Confident"));
    assert_eq!(spec.neutral_expression, "neutral");
    assert_eq!(spec.neutral_motion_group, "Talking");
}

#[test]
fn crosswalk_round_trip_identity_on_aituber_six() {
    for tag in [
        AituberTag::Neutral,
        AituberTag::Happy,
        AituberTag::Sad,
        AituberTag::Angry,
        AituberTag::Relaxed,
        AituberTag::Surprised,
    ] {
        let emotion = tag.emotion_tag().unwrap_or(NEUTRAL_STATE_TAG);
        assert_eq!(emotion_to_aituber(emotion).unwrap(), tag);
    }
}

#[test]
fn crosswalk_round_trip_identity_on_paired_emotion_subset() {
    for emoji in ["😊", "😢", "😤", "😎", "😲"] {
        let back = emotion_to_aituber(emoji).unwrap().emotion_tag().unwrap();
        assert_eq!(back, emoji);
    }
}

#[test]
fn crosswalk_text_round_trip_preserves_offsets() {
    let text = "[neutral]Good morning![happy]Thank you for your hard work today!";
    let emotion_side = aituber_text_to_emotion(text).unwrap();
    assert_eq!(
        emotion_side.clean_text,
        "Good morning!Thank you for your hard work today!"
    );
    assert_eq!(emotion_side.markers.len(), 2);
    assert_eq!(emotion_side.markers[0].tag, NEUTRAL_STATE_TAG);
    assert_eq!(emotion_side.markers[0].offset, 0);
    assert_eq!(emotion_side.markers[1].tag, "😊");
    assert_eq!(emotion_side.markers[1].offset, 13);

    let back = emotion_text_to_aituber(
        "[EMOTION:neutral]Good morning![EMOTION:😊]Thank you for your hard work today!",
    )
    .unwrap();
    assert_eq!(back.clean_text, emotion_side.clean_text);
    assert_eq!(back.markers.len(), 2);
    assert_eq!(back.markers[0].tag, AituberTag::Neutral);
    assert_eq!(back.markers[0].offset, 0);
    assert_eq!(back.markers[1].tag, AituberTag::Happy);
    assert_eq!(back.markers[1].offset, 13);
}

#[test]
fn crosswalk_aituber_parse_offsets_and_literal_brackets() {
    let parsed = parse_aituber("hi [sad]there [Note] and [1] stay").unwrap();
    assert_eq!(parsed.clean_text, "hi there [Note] and [1] stay");
    assert_eq!(parsed.markers.len(), 1);
    assert_eq!(parsed.markers[0].tag, AituberTag::Sad);
    assert_eq!(parsed.markers[0].offset, 3);
}

// ---------- item 10 crosswalk: adversarial ----------

#[test]
fn crosswalk_no_counterpart_for_the_twelve_unpaired() {
    let unpaired = [
        "🤩", "😏", "💪", "😳", "🤔", "👀", "😅", "🙄", "💕", "😂", "🔥", "✨",
    ];
    assert_eq!(unpaired.len(), 12);
    for emoji in unpaired {
        let err = emotion_to_aituber(emoji).unwrap_err();
        assert_eq!(err.code, "crosswalk_no_counterpart", "tag {emoji}");
    }
    // And at text level the refusal names itself, mid-text.
    let err = emotion_text_to_aituber("great [EMOTION:🔥] play").unwrap_err();
    assert_eq!(err.code, "crosswalk_no_counterpart");
}

#[test]
fn crosswalk_unknown_tag_named_in_both_dialects() {
    let err = emotion_to_aituber("🚀").unwrap_err();
    assert_eq!(err.code, "crosswalk_unknown_tag");
    let err = emotion_text_to_aituber("hm [EMOTION:🚀] ok").unwrap_err();
    assert_eq!(err.code, "crosswalk_unknown_tag");
    let err = parse_aituber("hm [bored] ok").unwrap_err();
    assert_eq!(err.code, "crosswalk_unknown_tag");
    let err = AituberTag::parse("Bored").unwrap_err();
    assert_eq!(err.code, "crosswalk_unknown_tag");
}

#[test]
fn crosswalk_malformed_aituber_text_refused_by_name() {
    let err = parse_aituber("trailing [happy").unwrap_err();
    assert_eq!(err.code, "aituber_unterminated");
    // A bracketed non-tag tail is literal, not a refusal.
    let parsed = parse_aituber("see [the appendix").unwrap();
    assert_eq!(parsed.clean_text, "see [the appendix");
    assert!(parsed.markers.is_empty());
}
