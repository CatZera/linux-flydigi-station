//! 最小 JSON 值(daemon socket 协议用,M4-3)。
//!
//! socket 的请求/响应都是一行 JSON;crate 刻意不引 serde(依赖最小),
//! 这里提供够用的递归下降解析与紧凑输出。对象字段序即构造序
//! (响应金样本靠它稳定),重复键后者覆盖前者。数字统一 f64——协议里
//! 只有整数与小项,不需要整型保真。

/// 一个 JSON 值。
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// 解析一段完整 JSON 文档;尾随垃圾、未闭合、非法字面量都报错。
    pub fn parse(text: &str) -> Result<Json, String> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            pos: 0,
        };
        parser.skip_ws();
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(format!("JSON 尾随多余内容(偏移 {})", parser.pos));
        }
        Ok(value)
    }

    /// 字符串值。
    pub fn str(text: impl Into<String>) -> Json {
        Json::Str(text.into())
    }

    /// 对象(字段序即输出序)。
    pub fn obj(fields: Vec<(&str, Json)>) -> Json {
        Json::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    /// 取对象字段;非对象或键不存在返回 `None`。重复键取最后写入。
    pub fn get(&self, key: &str) -> Option<&Json> {
        let Json::Obj(fields) = self else {
            return None;
        };
        fields.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }

    /// 整数视角的数值(socket 协议的数字都是整数)。
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Json::Num(n) if n.fract() == 0.0 && n.is_finite() => Some(*n as i64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// 紧凑输出(无空白),字段序即构造序;字符串按 JSON 转义规则输出。
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Num(n) => write_num(*n, out),
            Json::Str(text) => write_str(text, out),
            Json::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Json::Obj(fields) => {
                out.push('{');
                for (i, (key, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_str(key, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

/// 数字输出:整数不带小数点,小数走 Rust 默认(协议里没有精度敏感值)。
fn write_num(n: f64, out: &mut String) {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        out.push_str(&format!("{}", n as i64));
    } else {
        out.push_str(&n.to_string());
    }
}

/// 字符串输出:引号、反斜杠与控制字符转义(含 \uXXXX);其余原样。
fn write_str(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// 递归下降解析器:输入为 UTF-8(调用方给的 &str),位置按字节推进。
struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "JSON 期望 {:?}(偏移 {},实际 {:?})",
                byte as char,
                self.pos,
                self.peek().map(|b| b as char)
            ))
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(format!("JSON 非法字面量(偏移 {})", self.pos))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(format!("JSON 意外字符(偏移 {})", self.pos)),
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            self.skip_ws();
            let value = self.value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(fields));
                }
                _ => return Err(format!("JSON 对象缺 , 或 }}(偏移 {})", self.pos)),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(format!("JSON 数组缺 , 或 ](偏移 {})", self.pos)),
            }
        }
    }

    /// 解析一个字符串字面量(已越过开头引号前的位置;含转义)。
    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let byte = self.peek().ok_or("JSON 字符串未闭合")?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.peek().ok_or("JSON 转义未闭合")?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            let hex = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or("JSON \\u 转义不完整")?;
                            let text = std::str::from_utf8(hex)
                                .map_err(|_| "JSON \\u 转义不是 UTF-8".to_string())?;
                            let code = u32::from_str_radix(text, 16)
                                .map_err(|_| "JSON \\u 转义不是十六进制".to_string())?;
                            self.pos += 4;
                            // 代理对:合成一个码点
                            let ch = if (0xD800..0xDC00).contains(&code)
                                && self.bytes.get(self.pos) == Some(&b'\\')
                                && self.bytes.get(self.pos + 1) == Some(&b'u')
                            {
                                let hex2 = self
                                    .bytes
                                    .get(self.pos + 2..self.pos + 6)
                                    .ok_or("JSON 代理对不完整")?;
                                let text2 = std::str::from_utf8(hex2)
                                    .map_err(|_| "JSON \\u 转义不是 UTF-8".to_string())?;
                                let low = u32::from_str_radix(text2, 16)
                                    .map_err(|_| "JSON \\u 转义不是十六进制".to_string())?;
                                self.pos += 6;
                                let combined = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                char::from_u32(combined).ok_or("JSON 代理对非法")?
                            } else {
                                char::from_u32(code).ok_or("JSON \\u 转义非法")?
                            };
                            out.push(ch);
                        }
                        other => {
                            return Err(format!("JSON 未知转义 \\{}", other as char));
                        }
                    }
                }
                // 非法控制字符直通拒绝;多字节 UTF-8 由原始字节搬运
                byte if byte < 0x20 => return Err("JSON 字符串含控制字符".to_string()),
                byte if byte < 0x80 => out.push(byte as char),
                byte => {
                    // 多字节序列:逐字节搬进 String(输入本身是 &str,合法 UTF-8)
                    let start = self.pos - 1;
                    let len = utf8_len(byte);
                    let end = start + len;
                    let slice = self.bytes.get(start..end).ok_or("JSON 多字节字符截断")?;
                    out.push_str(
                        std::str::from_utf8(slice)
                            .map_err(|_| "JSON 多字节字符非法".to_string())?,
                    );
                    self.pos = end;
                }
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while matches!(
            self.peek(),
            Some(b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
        ) {
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "JSON 数字非法".to_string())?;
        text.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| format!("JSON 数字非法:{text:?}"))
    }
}

/// UTF-8 首字节给出的序列长度。
fn utf8_len(first: u8) -> usize {
    match first {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}
