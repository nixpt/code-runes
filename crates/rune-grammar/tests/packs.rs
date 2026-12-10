//! Packs from files and the typed kinds they bring (date, time, money, code).

use rune_grammar::{
    load_pack, load_pack_value, pack_clashes, parse_line, reglyph, Clash, Fsm, Grammar, Kind,
};

const TRAVEL: &str = r#"{
  "name": "travel",
  "intents": [
    {"name": "FLIGHTS", "glyph": "✈️", "role": "read", "doc": "Find flights",
     "fields": [
       {"field": "one", "name": "from", "required": true, "kind": {"kind": "code", "min": 3, "max": 3}},
       {"field": "one", "name": "to", "required": true, "kind": {"kind": "code", "min": 3, "max": 3}},
       {"field": "one", "name": "depart", "kind": "date"},
       {"field": "one", "name": "leaves", "kind": "time"},
       {"field": "one", "name": "cabin", "kind": {"kind": "enum", "values": ["economy", "business"]}},
       {"field": "one", "name": "max_price", "kind": "money"},
       {"field": "list", "stem": "via", "kind": {"kind": "code", "min": 3, "max": 3}}
     ]}
  ]
}"#;

fn travel() -> Grammar {
    Grammar::core()
        .with_packs(&[load_pack(TRAVEL).unwrap()])
        .unwrap()
}

/// The FSM admits exactly what the parser accepts.
fn agree(g: &Grammar, line: &str) -> bool {
    let ok = parse_line(g, line).is_ok();
    assert_eq!(
        Fsm::accepts(g, line),
        ok,
        "FSM and parser disagree on {line}"
    );
    ok
}

#[test]
fn travel_pack_lines() {
    let g = travel();
    for good in [
        "[FLIGHTS:from=SAN:to=JFK]",
        "[FLIGHTS:from=SAN:to=JFK:depart=2028-02-29:leaves=0640:cabin=economy:max_price=USD129.50]",
        "[FLIGHTS:from=SAN:to=JFK:via0=DFW:via1=ORD]",
        "[FLIGHTS:from=SAN:to=JFK:max_price=EUR0.5]",
        "[SEARCH:target=coffee in Darjeeling]",
    ] {
        assert!(agree(&g, good), "should accept {good}");
    }
    for bad in [
        "[FLIGHTS:from=San Diego:to=JFK]",
        "[FLIGHTS:from=SANX:to=JFK]",
        "[FLIGHTS:from=san:to=JFK]",
        "[FLIGHTS:from=SAN:to=JFK:depart=2027-02-29]",
        "[FLIGHTS:from=SAN:to=JFK:depart=2027-04-31]",
        "[FLIGHTS:from=SAN:to=JFK:depart=2027-13-01]",
        "[FLIGHTS:from=SAN:to=JFK:depart=27-01-15]",
        "[FLIGHTS:from=SAN:to=JFK:leaves=2400]",
        "[FLIGHTS:from=SAN:to=JFK:leaves=0960]",
        "[FLIGHTS:from=SAN:to=JFK:cabin=first]",
        "[FLIGHTS:from=SAN:to=JFK:max_price=129]",
        "[FLIGHTS:from=SAN:to=JFK:max_price=USD012]",
        "[FLIGHTS:from=SAN:to=JFK:max_price=USD1.]",
        "[FLIGHTS:from=SAN:to=JFK:max_price=USD1.999]",
        "[FLIGHTS:from=SAN:to=JFK:max_price=usd1]",
        "[FLIGHTS:from=SAN:to=JFK:via1=DFW]",
    ] {
        assert!(!agree(&g, bad), "should refuse {bad}");
    }
}

#[test]
fn parse_errors_name_the_type() {
    let g = travel();
    let e = parse_line(&g, "[FLIGHTS:from=SAN:to=JFK:depart=2027-02-30]")
        .unwrap_err()
        .to_string();
    assert!(e.contains("YYYY-MM-DD"), "{e}");
    let e = parse_line(&g, "[FLIGHTS:from=SAN:to=JFK:max_price=129]")
        .unwrap_err()
        .to_string();
    assert!(e.contains("USD129.50"), "{e}");
}

/// Every prefix the kind admits can still be finished, and every prefix of
/// a valid value is admitted: checked over every string of the shape.
fn exhaustive(kind: Kind, valid: &[String], universe: &[String]) {
    let valid_set: std::collections::HashSet<&str> = valid.iter().map(String::as_str).collect();
    for u in universe {
        assert_eq!(
            kind.value_ok(u),
            valid_set.contains(u.as_str()),
            "value_ok({u})"
        );
        for n in 0..=u.len() {
            let p = &u[..n];
            let finishable = valid.iter().any(|v| v.starts_with(p));
            assert_eq!(
                kind.value_prefix_ok(p),
                finishable,
                "value_prefix_ok({p:?})"
            );
        }
    }
}

#[test]
fn time_prefixes_are_exact() {
    let universe: Vec<String> = (0..10_000).map(|n| format!("{n:04}")).collect();
    let valid: Vec<String> = (0..24)
        .flat_map(|h| (0..60).map(move |m| format!("{h:02}{m:02}")))
        .collect();
    exhaustive(Kind::Time, &valid, &universe);
}

#[test]
fn date_prefixes_are_exact() {
    for year in [2023u32, 2024] {
        let dim = |m: u32| match m {
            2 if year % 4 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let universe: Vec<String> = (0..10_000)
            .map(|n| format!("{year}-{:02}-{:02}", n / 100, n % 100))
            .collect();
        let valid: Vec<String> = (1..=12)
            .flat_map(|m| (1..=dim(m)).map(move |d| format!("{year}-{m:02}-{d:02}")))
            .collect();
        exhaustive(Kind::Date, &valid, &universe);
    }
}

#[test]
fn code_and_money_values() {
    let code = Kind::Code { min: 2, max: 4 };
    assert!(
        code.value_ok("AB")
            && code.value_ok("A1B2")
            && !code.value_ok("A")
            && !code.value_ok("ABCDE")
    );
    assert!(code.value_prefix_ok("") && code.value_prefix_ok("A") && !code.value_prefix_ok("a"));
    for ok in ["USD0", "USD0.5", "USD10.25", "NPR1500"] {
        assert!(Kind::Money.value_ok(ok), "{ok}");
    }
    for bad in ["USD", "US1", "USD01", "USD.5", "USD1.", "USD1.234", "USD-1"] {
        assert!(!Kind::Money.value_ok(bad), "{bad}");
    }
    assert!(
        Kind::Money.value_prefix_ok("US")
            && Kind::Money.value_prefix_ok("USD1.")
            && !Kind::Money.value_prefix_ok("USD01")
    );
}

#[test]
fn built_in_packs_round_trip_through_spec_json() {
    let spec = Grammar::core_and_code().to_json();
    let loaded: Vec<_> = spec["packs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| load_pack_value(p.clone()).unwrap())
        .collect();
    let again = Grammar::new(Box::leak(loaded.into_boxed_slice()));
    assert_eq!(again.to_json(), spec);
}

fn refuse(json: &str, want: &str) {
    match load_pack(json) {
        Ok(_) => panic!("loaded a bad pack; wanted an error with {want:?}"),
        Err(e) => assert!(e.to_string().contains(want), "{e} (wanted {want:?})"),
    }
}

fn one_intent(intent: &str) -> String {
    format!(r#"{{"name": "t", "intents": [{intent}]}}"#)
}

#[test]
fn bad_packs_are_refused_with_a_reason() {
    refuse(
        &one_intent(r#"{"name": "Find", "doc": "x"}"#),
        "capital letters",
    );
    refuse(&one_intent(r#"{"name": "FIND", "doc": ""}"#), "doc");
    refuse(
        &one_intent(
            r#"{"name": "FIND", "doc": "x", "fields": [{"field": "one", "name": "max2"}]}"#,
        ),
        "lowercase",
    );
    refuse(
        &one_intent(
            r#"{"name": "FIND", "doc": "x", "fields": [{"field": "one", "name": "a"}, {"field": "list", "stem": "a"}]}"#,
        ),
        "twice",
    );
    refuse(
        &one_intent(
            r#"{"name": "FIND", "doc": "x", "fields": [{"field": "one", "name": "a", "kind": "dates"}]}"#,
        ),
        "unknown",
    );
    refuse(
        &one_intent(
            r#"{"name": "FIND", "doc": "x", "fields": [{"field": "one", "name": "a", "kind": {"kind": "enum", "values": ["a:b"]}}]}"#,
        ),
        "not a valid value",
    );
    refuse(
        &one_intent(
            r#"{"name": "FIND", "doc": "x", "fields": [{"field": "one", "name": "a", "requried": true}]}"#,
        ),
        "requried",
    );
    refuse(
        r#"{"name": "t", "intents": [{"name": "FIND", "doc": "x"}, {"name": "FINDALL", "doc": "y"}]}"#,
        "prefix",
    );
    refuse(
        r#"{"name": "t", "intents": [{"name": "A", "glyph": "🛫", "doc": "x"}, {"name": "B", "glyph": "🛫️", "doc": "y"}]}"#,
        "glyph",
    );
}

#[test]
fn joining_checks_names_across_packs() {
    let clash = load_pack(&one_intent(r#"{"name": "SEARCHES", "doc": "x"}"#)).unwrap();
    let e = Grammar::core()
        .with_packs(&[clash])
        .unwrap_err()
        .to_string();
    assert!(e.contains("prefix"), "{e}");
    let same_glyph = load_pack(&one_intent(
        r#"{"name": "LOOK", "glyph": "🔍", "doc": "x"}"#,
    ))
    .unwrap();
    let e = Grammar::core()
        .with_packs(&[same_glyph])
        .unwrap_err()
        .to_string();
    assert!(e.contains("glyph"), "{e}");
    let named_core =
        load_pack(r#"{"name": "core", "intents": [{"name": "LOOK", "doc": "x"}]}"#).unwrap();
    assert!(Grammar::core().with_packs(&[named_core]).is_err());
}

/// `pack_clashes` lists every clash, not only the first one the loader stops at.
#[test]
fn pack_clashes_lists_every_clash() {
    let a = load_pack(
        r#"{"name": "a", "intents": [
          {"name": "TOTAL", "glyph": "🧮", "doc": "x"},
          {"name": "LOGS", "glyph": "📜", "doc": "x"}]}"#,
    )
    .unwrap();
    let b = load_pack(
        r#"{"name": "b", "intents": [
          {"name": "STOCK", "glyph": "🧮️", "doc": "x"},
          {"name": "LOGS", "doc": "x"},
          {"name": "TOTALS", "doc": "x"}]}"#,
    )
    .unwrap();
    let mut packs = Grammar::core().packs().to_vec();
    packs.extend([a, b]);
    let c = pack_clashes(&packs);
    assert!(c.contains(&Clash::Glyph("🧮️", "TOTAL", "STOCK")), "{c:?}");
    assert!(c.contains(&Clash::Name("LOGS", "a", "b")), "{c:?}");
    assert!(
        c.contains(&Clash::Prefix("TOTAL", "a", "TOTALS", "b")),
        "{c:?}"
    );
    assert_eq!(c.len(), 3, "{c:?}");
    // The loader refuses the same set with the first of them.
    let e = Grammar::core().with_packs(&[a, b]).unwrap_err().to_string();
    assert_eq!(e, c[0].to_string());
    // Each pack alone is fine.
    assert!(pack_clashes(&[a]).is_empty() && pack_clashes(&[b]).is_empty());
}

/// An agreement can give any intent, core included, another glyph; the
/// grammar built from it reads that glyph and refuses a clash.
#[test]
fn reglyph_moves_glyphs_and_keeps_them_unique() {
    let core = Grammar::core().packs().to_vec();
    let packs = reglyph(&core, &[("SEARCH".into(), "🌱".into())]).unwrap();
    let g = Grammar::from_packs(packs).unwrap();
    let (_, search) = g.intent("SEARCH").unwrap();
    assert_eq!(search.glyph, Some("🌱"));
    // The original core grammar is unchanged.
    assert_ne!(
        Grammar::core().intent("SEARCH").unwrap().1.glyph,
        Some("🌱")
    );
    // Taking PLAN's glyph for SEARCH leaves two intents on one glyph.
    let plan = Grammar::core().intent("PLAN").unwrap().1.glyph.unwrap();
    let clash = reglyph(&core, &[("SEARCH".into(), plan.into())]).unwrap();
    assert!(Grammar::from_packs(clash)
        .unwrap_err()
        .to_string()
        .contains("glyph"));
    // A glyph for an intent nobody loaded, or a bad glyph, is refused.
    assert!(reglyph(&core, &[("FLIGHTS".into(), "✈️".into())]).is_err());
    assert!(reglyph(&core, &[("SEARCH".into(), "a b".into())]).is_err());
}
