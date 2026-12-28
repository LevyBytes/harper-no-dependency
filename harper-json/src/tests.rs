use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use crate::{
    Deserialize, Serialize, Value, from_slice, from_str, from_value, json, to_string,
    to_string_pretty, to_value,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Shape {
    Point,
    Circle(f64),
    Rect { w: u32, h: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[json(tag = "type")]
enum Tagged {
    One { a: u8 },
    Two,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record<'a> {
    name: String,
    borrowed: Cow<'a, str>,
    count: u64,
    delta: i64,
    ratio: f64,
    flag: bool,
    missing: Option<u8>,
    #[json(default)]
    defaulted: Vec<u8>,
    shapes: Vec<Shape>,
    by_letter: BTreeMap<char, String>,
    tagged: Vec<Tagged>,
}

fn sample() -> Record<'static> {
    Record {
        name: "quote \" backslash \\ tab \t newline \n bell \u{7} é 😀".to_owned(),
        borrowed: "plain".into(),
        count: u64::MAX,
        delta: i64::MIN,
        ratio: 0.1,
        flag: true,
        missing: None,
        defaulted: vec![],
        shapes: vec![
            Shape::Point,
            Shape::Circle(1.5),
            Shape::Circle(-2.0),
            Shape::Rect { w: 3, h: 4 },
        ],
        by_letter: [('a', "one".to_owned()), ('"', "two".to_owned())].into(),
        tagged: vec![Tagged::One { a: 7 }, Tagged::Two],
    }
}

#[test]
fn typed_round_trip_compact_and_pretty() {
    let record = sample();
    let compact = to_string(&record);
    let pretty = to_string_pretty(&record);
    assert_eq!(from_str::<Record>(&compact).unwrap(), record);
    assert_eq!(from_str::<Record>(&pretty).unwrap(), record);
    assert!(pretty.contains("\n  \"count\": 18446744073709551615,\n"));
}

#[test]
fn round_trip_through_value() {
    let record = sample();
    let value = to_value(&record);
    let text = to_string(&record);
    assert_eq!(from_str::<Value>(&text).unwrap(), value);
    let owned: Shape = from_value(value["shapes"][3].clone()).unwrap();
    assert_eq!(owned, Shape::Rect { w: 3, h: 4 });
}

#[test]
fn exact_compact_output() {
    let value = json!({"b": [1, -2, 3.5, true, null, "x"], "a": {}, "c": []});
    assert_eq!(
        to_string(&value),
        r#"{"a":{},"b":[1,-2,3.5,true,null,"x"],"c":[]}"#
    );
}

#[test]
fn exact_pretty_output() {
    let value = json!({"a": [1, {"b": null}], "c": {}});
    assert_eq!(
        to_string_pretty(&value),
        "{\n  \"a\": [\n    1,\n    {\n      \"b\": null\n    }\n  ],\n  \"c\": {}\n}"
    );
}

#[test]
fn enum_forms() {
    assert_eq!(to_string(&Shape::Point), r#""Point""#);
    assert_eq!(to_string(&Shape::Circle(2.0)), r#"{"Circle":2.0}"#);
    assert_eq!(
        to_string(&Shape::Rect { w: 1, h: 2 }),
        r#"{"Rect":{"w":1,"h":2}}"#
    );
    assert_eq!(to_string(&Tagged::One { a: 1 }), r#"{"type":"One","a":1}"#);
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
        let text = to_string(&value);
        assert_eq!(
            from_str::<f64>(&text).unwrap().to_bits(),
            value.to_bits(),
            "{text}"
        );
    }
    assert_eq!(to_string(&f64::NAN), "null");
    assert_eq!(to_string(&1.0f64), "1.0");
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
    let strings: Vec<Cow<str>> = from_str(&input).unwrap();
    assert!(matches!(strings[0], Cow::Borrowed("plain")));
    assert!(matches!(&strings[1], Cow::Owned(text) if text == "esc\naped"));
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
    assert_eq!(to_string(&value), r#"[{},{"m":{},"n":null}]"#);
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
    for wrong in [
        json!({}),
        json!({"Circle": 1.5, "Point": null}),
        json!({"Point": 1}),
        json!({"Circle": null}),
        json!("Circle"),
        json!("Square"),
        json!(["Point"]),
    ] {
        assert!(from_value::<Shape>(wrong.clone()).is_err(), "{wrong}");
        assert!(from_str::<Shape>(&wrong.to_string()).is_err(), "{wrong}");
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
    let error = from_str::<HashMap<char, bool>>("{\n  \"ab\": true}").unwrap_err();
    assert_eq!((error.line(), error.column()), (2, 3));
}

#[test]
fn numbers_must_fit() {
    assert_eq!(from_str::<u8>("255").unwrap(), 255);
    assert_eq!(from_value::<i8>(json!(-128)).unwrap(), -128);
    for wrong in ["256", "-1", "1.0", "1e2", "99999999999999999999", "\"1\""] {
        assert!(from_str::<u8>(wrong).is_err(), "{wrong}");
        let value: Value = from_str(wrong).unwrap();
        assert!(from_value::<u8>(value).is_err(), "{wrong}");
    }
}

#[test]
fn objects_must_fit_the_struct() {
    #[derive(Debug, Deserialize)]
    struct Point {
        x: u8,
        y: Option<u8>,
    }

    let point: Point = from_str(r#"{"z": [1, {"x": 2}], "x": 3}"#).unwrap();
    assert_eq!((point.x, point.y), (3, None));
    for (wrong, message) in [
        (r#"{"y": 1}"#, "missing field `x` at line 1 column 9"),
        (
            r#"{"x": 1, "x": 2}"#,
            "duplicate field `x` at line 1 column 10",
        ),
        (
            r#"{"x": "1"}"#,
            "expected a number, found a string at line 1 column 7",
        ),
        (
            "[3, 4]",
            "expected an object, found an array at line 1 column 1",
        ),
    ] {
        assert_eq!(from_str::<Point>(wrong).unwrap_err().to_string(), message);
    }
}

/// Every option of the derives, with what is written.
#[test]
fn options_of_the_derives() {
    #[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
    #[json(rename_all = "camelCase", skip_none)]
    struct Page<T> {
        line_count: u8,
        #[json(rename = "type")]
        kind: String,
        r#final: Option<bool>,
        #[json(skip)]
        cached: Option<Vec<T>>,
        #[json(default)]
        words: Vec<T>,
    }

    let page = Page {
        line_count: 2,
        kind: "a".into(),
        r#final: None,
        cached: Some(vec!['c']),
        words: vec!['d'],
    };
    let text = r#"{"lineCount":2,"type":"a","words":["d"]}"#;
    assert_eq!(to_string(&page), text);
    let read: Page<char> = from_str(text).unwrap();
    assert_eq!(
        read,
        Page {
            cached: None,
            ..page
        }
    );
    let read: Page<char> = from_str(r#"{"lineCount":0,"type":"","final":true}"#).unwrap();
    assert_eq!((read.r#final, read.words), (Some(true), vec![]));

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    #[json(rename_all = "snake_case", tag = "kind", content = "value")]
    enum Token {
        ParagraphBreak,
        Word(Option<u8>),
        #[json(rename = "marks")]
        Punctuation(Mark),
        TextBox {
            #[json(skip_none)]
            max_width: Option<u8>,
        },
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    #[json(tag = "kind")]
    enum Mark {
        Comma,
        Quote { twin: Option<u8> },
        Currency(Currency),
    }

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    enum Currency {
        Euro,
    }

    for (token, text) in [
        (Token::ParagraphBreak, r#"{"kind":"paragraph_break"}"#),
        (Token::Word(None), r#"{"kind":"word","value":null}"#),
        (Token::Word(Some(1)), r#"{"kind":"word","value":1}"#),
        (
            Token::Punctuation(Mark::Comma),
            r#"{"kind":"marks","value":{"kind":"Comma"}}"#,
        ),
        (
            Token::Punctuation(Mark::Quote { twin: Some(3) }),
            r#"{"kind":"marks","value":{"kind":"Quote","twin":3}}"#,
        ),
        (
            Token::Punctuation(Mark::Currency(Currency::Euro)),
            r#"{"kind":"marks","value":{"kind":"Currency","Euro":null}}"#,
        ),
        (
            Token::TextBox { max_width: None },
            r#"{"kind":"text_box","value":{}}"#,
        ),
    ] {
        assert_eq!(to_string(&token), text);
        assert_eq!(
            to_value(&token).to_string(),
            from_str::<Value>(text).unwrap().to_string()
        );
        assert_eq!(from_str::<Token>(text).unwrap(), token);
    }
    assert_eq!(
        from_str::<Token>(r#"{"kind":"word"}"#).unwrap(),
        Token::Word(None)
    );
    let reversed = r#"{"value":{"twin":3,"kind":"Quote"},"kind":"marks"}"#;
    assert_eq!(
        from_str::<Token>(reversed).unwrap(),
        Token::Punctuation(Mark::Quote { twin: Some(3) })
    );
    assert_eq!(
        from_str::<Token>(r#"{"kind":"Word"}"#)
            .unwrap_err()
            .to_string(),
        "unknown variant `Word`, expected `paragraph_break`, `word`, `marks`, `text_box` \
         at line 1 column 16"
    );
    assert!(from_str::<Token>(r#"{"kind":"paragraph_break","value":1}"#).is_err());
    assert!(from_str::<Token>(r#"{"value":1}"#).is_err());

    #[derive(Serialize)]
    #[json(untagged)]
    enum Number {
        Whole(i32),
        Text(String),
        Range { from: u8 },
    }

    let numbers = [
        Number::Whole(-1),
        Number::Text("a".into()),
        Number::Range { from: 1 },
    ];
    assert_eq!(to_string(&numbers), r#"[-1,"a",{"from":1}]"#);
}
