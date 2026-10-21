//! json 接缝(M4-3):daemon socket 协议用的最小 JSON 解析与输出。
//!
//! socket 一行请求一行响应都是 JSON;crate 不引 serde(依赖最小),
//! 这里钉住行为:解析全值种类、dump 紧凑且字段序即构造序、访问器
//! 类型不符给 None。恶意/病态输入只要求"报错不 panic"。

use lfd_stationd::json::Json;

#[test]
fn parses_an_object_with_every_value_kind_and_keeps_accessors_typed() {
    let value = Json::parse(
        r##"{"type":"status","count":3,"enabled":true,"quiet":false,"extra":null,"colors":["#ff0000","#00ff00"]}"##,
    )
    .expect("合法对象必须可解析");

    assert_eq!(value.get("type").and_then(Json::as_str), Some("status"));
    assert_eq!(value.get("count").and_then(Json::as_num), Some(3.0));
    assert_eq!(value.get("enabled").and_then(Json::as_bool), Some(true));
    assert_eq!(value.get("quiet").and_then(Json::as_bool), Some(false));
    assert!(matches!(value.get("extra"), Some(Json::Null)));
    let colors = value.get("colors").and_then(Json::as_arr).expect("数组");
    assert_eq!(
        colors.iter().filter_map(Json::as_str).collect::<Vec<_>>(),
        vec!["#ff0000", "#00ff00"]
    );
    assert_eq!(value.get("absent"), None, "不存在的键是 None");
    // 类型不符的访问器都给 None,不 panic
    assert_eq!(value.get("type").and_then(Json::as_num), None);
    assert_eq!(value.get("count").and_then(Json::as_str), None);
    assert_eq!(value.get("count").and_then(Json::as_bool), None);
    assert_eq!(value.get("colors").and_then(Json::as_str), None);
}

#[test]
fn dump_is_compact_and_preserves_construction_order() {
    let value = Json::obj(vec![
        ("schema".into(), Json::Num(1.0)),
        ("name".into(), Json::str("lfd-stationd")),
        ("on".into(), Json::Bool(true)),
        (
            "tags".into(),
            Json::Arr(vec![Json::str("a"), Json::Num(2.0)]),
        ),
    ]);
    assert_eq!(
        value.dump(),
        r#"{"schema":1,"name":"lfd-stationd","on":true,"tags":["a",2]}"#
    );
}

#[test]
fn string_escapes_survive_a_dump_parse_round_trip() {
    let raw = r#"{"line":"a\"b\\c\n\t末端","unit":"µs"}"#;
    let value = Json::parse(raw).expect("转义必须可解析");
    assert_eq!(
        value.get("line").and_then(Json::as_str),
        Some("a\"b\\c\n\t末端")
    );
    assert_eq!(value.get("unit").and_then(Json::as_str), Some("µs"));
    // dump 出来的形态再解析回来,值不变(自洽)
    let reparsed = Json::parse(&value.dump()).expect("dump 产物必须可再解析");
    assert_eq!(reparsed, value);
    // dump 对控制字符输出 \uXXXX 转义
    let control = Json::obj(vec![("c".into(), Json::str("\u{1}"))]);
    assert_eq!(control.dump(), "{\"c\":\"\\u0001\"}");
}

#[test]
fn malformed_documents_are_rejected_with_errors_not_panics() {
    let bad: &[&str] = &[
        "",
        "   ",
        "{",
        "{\"a\":}",
        "{\"a\" 1}",
        "{\"a\":1,}",
        "[1,2",
        "\"未闭合",
        "tru",
        "01x",
        "{\"a\":1} 垃圾",
        "{}[",
        "{\"a\":\"\u{1}\"}",
    ];
    for text in bad {
        assert!(
            Json::parse(text).is_err(),
            "病态输入 {text:?} 必须报错,不能当合法文档"
        );
    }
}
