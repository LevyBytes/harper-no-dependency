use std::collections::{BTreeMap, HashMap};

use serde::de::{EnumAccess, MapAccess, VariantAccess, Visitor};
use serde::{Deserialize, Deserializer as _, Serialize};

use crate::{
    Deserializer, Value, from_slice, from_str, from_value, json, to_string, to_string_pretty,
    to_value,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Shape {
    Point,
    Circle(f64),
    Pair(i32, i32),
    Rect { w: u32, h: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
enum Tagged {
    One { a: u8 },
    Two,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record<'a> {
    name: String,
    #[serde(borrow)]
    borrowed: &'a str,
    count: u64,
    delta: i64,
    ratio: f64,
    flag: bool,
    missing: Option<u8>,
    #[serde(default)]
    defaulted: Vec<u8>,
    shapes: Vec<Shape>,
    by_number: BTreeMap<u32, String>,
    tagged: Vec<Tagged>,
    unit: (),
    tuple: (u8, String),
}

fn sample() -> Record<'static> {
    Record {
        name: "quote \" backslash \\ tab \t newline \n bell \u{7} é 😀".to_owned(),
        borrowed: "plain",
        count: u64::MAX,
        delta: i64::MIN,
        ratio: 0.1,
        flag: true,
        missing: None,
        defaulted: vec![],
        shapes: vec![
            Shape::Point,
            Shape::Circle(1.5),
            Shape::Pair(-1, 2),
            Shape::Rect { w: 3, h: 4 },
        ],
        by_number: [(1, "one".to_owned()), (20, "twenty".to_owned())].into(),
        tagged: vec![Tagged::One { a: 7 }, Tagged::Two],
        unit: (),
        tuple: (9, "nine".to_owned()),
    }
}

#[test]
fn typed_round_trip_compact_and_pretty() {
    let record = sample();
    let compact = to_string(&record).unwrap();
    let pretty = to_string_pretty(&record).unwrap();
    assert_eq!(from_str::<Record>(&compact).unwrap(), record);
    assert_eq!(from_str::<Record>(&pretty).unwrap(), record);
    assert!(pretty.contains("\n  \"count\": 18446744073709551615,\n"));
}

#[test]
fn round_trip_through_value() {
    let record = sample();
    let value = to_value(&record).unwrap();
    let text = to_string(&record).unwrap();
    assert_eq!(from_str::<Value>(&text).unwrap(), value);
    let owned: Shape = from_value(value["shapes"][3].clone()).unwrap();
    assert_eq!(owned, Shape::Rect { w: 3, h: 4 });
}

#[test]
fn exact_compact_output() {
    let value = json!({"b": [1, -2, 3.5, true, null, "x"], "a": {}, "c": []});
    assert_eq!(
        to_string(&value).unwrap(),
        r#"{"a":{},"b":[1,-2,3.5,true,null,"x"],"c":[]}"#
    );
}

#[test]
fn exact_pretty_output() {
    let value = json!({"a": [1, {"b": null}], "c": {}});
    assert_eq!(
        to_string_pretty(&value).unwrap(),
        "{\n  \"a\": [\n    1,\n    {\n      \"b\": null\n    }\n  ],\n  \"c\": {}\n}"
    );
}

#[test]
fn enum_forms() {
    assert_eq!(to_string(&Shape::Point).unwrap(), r#""Point""#);
    assert_eq!(to_string(&Shape::Circle(2.0)).unwrap(), r#"{"Circle":2.0}"#);
    assert_eq!(to_string(&Shape::Pair(1, 2)).unwrap(), r#"{"Pair":[1,2]}"#);
    assert_eq!(
        to_string(&Shape::Rect { w: 1, h: 2 }).unwrap(),
        r#"{"Rect":{"w":1,"h":2}}"#
    );
    assert_eq!(
        to_string(&Tagged::One { a: 1 }).unwrap(),
        r#"{"type":"One","a":1}"#
    );
}

#[test]
fn floats_read_back_exactly() {
    for value in [
        0.1,
        1.0,
        -0.0,
        1e-7,
        1e300,
        123_456_789.123_456_78,
        f64::MIN_POSITIVE,
    ] {
        let text = to_string(&value).unwrap();
        assert_eq!(
            from_str::<f64>(&text).unwrap().to_bits(),
            value.to_bits(),
            "{text}"
        );
    }
    assert_eq!(to_string(&f64::NAN).unwrap(), "null");
    assert_eq!(to_string(&1.0f64).unwrap(), "1.0");
}

#[test]
fn numbers_pick_their_kind() {
    let value: Value =
        from_str("[0, 18446744073709551615, -9223372036854775808, 1e2, 2.5, 18446744073709551616]")
            .unwrap();
    assert!(value[0].is_u64());
    assert_eq!(value[1].as_u64(), Some(u64::MAX));
    assert_eq!(value[2].as_i64(), Some(i64::MIN));
    assert!(value[3].is_f64());
    assert_eq!(value[4].as_f64(), Some(2.5));
    assert!(value[5].is_f64());
}

#[test]
fn escapes_decode() {
    let text: String = from_str(r#""a\"b\\c\/d\b\f\n\r\t\u00e9\ud83d\ude00""#).unwrap();
    assert_eq!(text, "a\"b\\c/d\u{8}\u{c}\n\r\té😀");
}

#[test]
fn strings_borrow_without_escapes() {
    let input = String::from(r#"["plain", "esc\naped"]"#);
    let borrowed: Vec<std::borrow::Cow<str>> = from_str(&input).unwrap();
    assert_eq!(borrowed[0], "plain");
    assert_eq!(borrowed[1], "esc\naped");
    let direct: &str = from_str(r#""plain""#).unwrap();
    assert_eq!(direct, "plain");
}

#[test]
fn integer_and_bool_keys() {
    let map: HashMap<u32, bool> = from_str(r#"{"1": true, "22": false}"#).unwrap();
    assert!(!map[&22]);
    let text = to_string(&BTreeMap::from([(true, 1), (false, 0)])).unwrap();
    assert_eq!(text, r#"{"false":0,"true":1}"#);
    let back: BTreeMap<bool, u8> = from_str(&text).unwrap();
    assert_eq!(back[&true], 1);
}

#[test]
fn optional_keys_are_written_as_what_they_hold() {
    let map = BTreeMap::from([(Some(7), "seven".to_owned())]);
    let text = to_string(&map).unwrap();
    assert_eq!(text, r#"{"7":"seven"}"#);
    assert_eq!(to_value(&map).unwrap(), json!({"7": "seven"}));
    let back: BTreeMap<Option<u8>, String> = from_str(&text).unwrap();
    assert_eq!(back, map);
    assert!(to_string(&BTreeMap::from([(None::<u8>, 1)])).is_err());
    assert!(to_string(&BTreeMap::from([(Some([1, 2]), 1)])).is_err());
}

#[test]
fn invalid_json_is_rejected() {
    for bad in [
        "",
        " ",
        "[",
        "[1,]",
        "{\"a\":1,}",
        "{a:1}",
        "01",
        "1.",
        ".5",
        "1e",
        "-",
        "+1",
        "tru",
        "\"unterminated",
        "\"\\x\"",
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"tab\there\"",
        "[1 2]",
        "{\"a\" 1}",
        "1 2",
        "nan",
        "1e999",
        "\"\u{0}\"",
    ] {
        assert!(from_str::<Value>(bad).is_err(), "accepted {bad:?}");
    }
    assert!(from_slice::<Value>(b"\"\xff\"").is_err());
}

#[test]
fn deep_nesting_stops() {
    let deep = "[".repeat(129) + &"]".repeat(129);
    assert!(from_str::<Value>(&deep).is_err());
    let fine = "[".repeat(100) + &"]".repeat(100);
    assert!(from_str::<Value>(&fine).is_ok());
}

#[test]
fn errors_carry_positions() {
    let error = from_str::<Value>("{\n  \"a\": tru\n}").unwrap_err();
    assert_eq!(error.line(), 2);
    let error = from_str::<Record>("{\"name\": 5}").unwrap_err();
    assert_eq!(error.line(), 1);
    assert!(error.column() > 0);
}

#[test]
fn value_access() {
    let mut value = json!({"list": [1, 2], "name": "x", "nested": {"deep": true}});
    assert_eq!(value["list"][1], 2);
    assert_eq!(value["name"], "x");
    assert!(value["absent"].is_null());
    assert!(value.get("nested").and_then(|n| n.get("deep")).is_some());
    value["new"] = json!(5);
    assert_eq!(value["new"].as_u64(), Some(5));
    assert_eq!(
        value.to_string(),
        r#"{"list":[1,2],"name":"x","nested":{"deep":true},"new":5}"#
    );
    let parsed: Value = value.to_string().parse().unwrap();
    assert_eq!(parsed, value);
}

#[test]
fn macro_takes_expressions() {
    let n = 3;
    let name = "key".to_string();
    let value = json!({
        "sum": n + 1,
        (name.clone()): [n, n * 2, "s"],
        "neg": -1,
        "opt": Option::<u8>::None,
        "trailing": [1, 2,],
    });
    assert_eq!(value["sum"], 4);
    assert_eq!(value["key"][1], 6);
    assert_eq!(value["neg"], -1);
    assert!(value["opt"].is_null());
    assert_eq!(value["trailing"].as_array().unwrap().len(), 2);
}

#[test]
fn whitespace_and_surrounding_space() {
    let value: Value = from_str(" \r\n\t{ \"a\" : [ 1 , 2 ] } \n").unwrap();
    assert_eq!(value["a"][0], 1);
}

#[test]
fn macro_values_may_hold_commas() {
    let value =
        json!([HashMap::<String, u8>::new(), {"m": HashMap::<String, u8>::new(), "n": null}]);
    assert_eq!(to_string(&value).unwrap(), r#"[{},{"m":{},"n":null}]"#);
}

#[test]
fn integers_of_128_bits() {
    let big = u128::from(u64::MAX) + 1;
    assert_eq!(from_str::<u128>(&big.to_string()).unwrap(), big);
    assert_eq!(
        from_str::<i128>("-170141183460469231731687303715884105728").unwrap(),
        i128::MIN
    );
    assert!(from_str::<u128>("1.5").is_err());
    assert!(from_str::<u128>("-1").is_err());
    assert!(from_str::<i128>("170141183460469231731687303715884105728").is_err());

    let keys: HashMap<u128, bool> = from_str(&format!(r#"{{"{big}": true}}"#)).unwrap();
    assert!(keys[&big]);
    let keys: HashMap<i128, bool> = from_value(json!({"-5": true})).unwrap();
    assert!(keys[&-5]);

    assert_eq!(to_value(&5u128).unwrap(), 5);
    assert_eq!(to_value(&-5i128).unwrap(), -5);
    assert!(to_value(&big).is_err());
}

#[test]
fn negative_zero_reads_as_a_float() {
    assert!(from_str::<f64>("-0").unwrap().is_sign_negative());
    assert_eq!(from_str::<i64>("-0").unwrap(), 0);
    assert!(from_str::<f64>("-0.0").unwrap().is_sign_negative());
}

#[test]
fn value_shapes_must_match() {
    let rect: Shape = from_value(json!({"Rect": {"w": 3, "h": 4}})).unwrap();
    assert_eq!(rect, Shape::Rect { w: 3, h: 4 });
    assert!(from_value::<Shape>(json!({"Rect": [3, 4]})).is_err());
    assert!(from_value::<(u8, u8)>(json!([1, 2, 3])).is_err());
    assert!(from_value::<Shape>(json!({"Pair": [1, 2, 3]})).is_err());
    assert_eq!(from_value::<(u8, u8)>(json!([1, 2])).unwrap(), (1, 2));
}

/// Reads an object in the given steps, `k` for a key and `v` for a value, and then stops.
struct Steps(&'static str);

impl<'de> Visitor<'de> for Steps {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        for step in self.0.chars() {
            if step == 'k' {
                map.next_key::<String>()?;
            } else {
                map.next_value::<u8>()?;
            }
        }
        Ok(())
    }

    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<(), A::Error> {
        let (_, content) = data.variant::<String>()?;
        content.struct_variant(&[], self)
    }
}

#[test]
fn objects_must_be_read_to_their_end() {
    for (object, steps, fits) in [
        ("{}", "", true),
        ("{}", "k", true),
        (r#"{"a":1}"#, "kv", true),
        (r#"{"a":1,"b":2}"#, "kvkv", true),
        (r#"{"a":1}"#, "", false),
        (r#"{"a":1}"#, "k", false),
        (r#"{"a":1,"b":2}"#, "kv", false),
        (r#"{"a":1,"b":2}"#, "kvk", false),
        (r#"{"a":1,"b":2}"#, "kkv", false),
    ] {
        let value: Value = from_str(object).unwrap();
        let variant = format!(r#"{{"V":{object}}}"#);
        let results = [
            Deserializer::from_slice(object.as_bytes()).deserialize_map(Steps(steps)),
            Deserializer::from_slice(variant.as_bytes()).deserialize_enum("", &[], Steps(steps)),
            json!({"V": value.clone()}).deserialize_enum("", &[], Steps(steps)),
            value.deserialize_map(Steps(steps)),
        ];
        for result in results {
            assert_eq!(result.is_ok(), fits, "{object} read as {steps:?}");
        }
    }
}

#[test]
fn io_errors_keep_their_kind() {
    let source = std::io::Error::new(std::io::ErrorKind::TimedOut, "slow");
    let back: std::io::Error = crate::Error::io(&source).into();
    assert_eq!(back.kind(), std::io::ErrorKind::TimedOut);
    let syntax: std::io::Error = from_str::<Value>("{").unwrap_err().into();
    assert_eq!(syntax.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn f32_is_parsed_directly() {
    // Just above the midpoint between 1 and the next f32: rounded to f64 first, it lands on
    // the midpoint and then ties to 1, while the nearest f32 is the one above.
    let text = "1.000000059604644776257986737988403547205962240695953369140625";
    assert_eq!(from_str::<f32>(text).unwrap(), f32::from_bits(0x3f80_0001));
    assert!(from_str::<f32>("1e39").is_err());
}

#[test]
fn invalid_keys_report_where_they_start() {
    let error = from_str::<HashMap<u8, bool>>("{\n  \"300\": true}").unwrap_err();
    assert_eq!((error.line(), error.column()), (2, 3));
}
