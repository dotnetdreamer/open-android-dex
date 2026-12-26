//! As much of JSON as the app's own small settings files need. Read only:
//! what this program writes is a line it can put together itself.

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    /// `None` for anything that is not JSON from its first letter to its last.
    pub fn parse(text: &str) -> Option<Json> {
        let mut r = Reader { b: text.trim_start_matches('\u{feff}').as_bytes(), at: 0 };
        let v = r.value(0)?;
        r.space();
        (r.at == r.b.len()).then_some(v)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Json] {
        match self {
            Json::List(l) => l,
            _ => &[],
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.b.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    /// The next letter that is not a space, taken when it is `c`.
    fn take(&mut self, c: u8) -> bool {
        self.space();
        let is = self.b.get(self.at) == Some(&c);
        self.at += is as usize;
        is
    }

    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.b[self.at..].starts_with(w.as_bytes()).then(|| {
            self.at += w.len();
            v
        })
    }

    fn value(&mut self, deep: u8) -> Option<Json> {
        // A file of ours is three deep. One made to be deeper is not ours.
        if deep > 32 {
            return None;
        }
        self.space();
        match self.b.get(self.at)? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => self.string().map(Json::Text),
            b'[' => {
                self.at += 1;
                let mut l = Vec::new();
                if self.take(b']') {
                    return Some(Json::List(l));
                }
                loop {
                    l.push(self.value(deep + 1)?);
                    if self.take(b']') {
                        return Some(Json::List(l));
                    }
                    if !self.take(b',') {
                        return None;
                    }
                }
            }
            b'{' => {
                self.at += 1;
                let mut m = Vec::new();
                if self.take(b'}') {
                    return Some(Json::Map(m));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    if !self.take(b':') {
                        return None;
                    }
                    m.push((k, self.value(deep + 1)?));
                    if self.take(b'}') {
                        return Some(Json::Map(m));
                    }
                    if !self.take(b',') {
                        return None;
                    }
                }
            }
            _ => {
                let from = self.at;
                while self.b.get(self.at).is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c)) {
                    self.at += 1;
                }
                std::str::from_utf8(&self.b[from..self.at]).ok()?.parse().ok().map(Json::Number)
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if self.b.get(self.at) != Some(&b'"') {
            return None;
        }
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.at)?;
                    self.at += 1;
                    let c = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let first = self.four()?;
                            // Two halves of one letter, as UTF-16 writes an emoji.
                            if (0xD800..0xDC00).contains(&first) && self.b[self.at..].starts_with(b"\\u") {
                                self.at += 2;
                                let second = self.four()?;
                                char::decode_utf16([first as u16, second as u16]).next()?.ok()?
                            } else {
                                char::from_u32(first)?
                            }
                        }
                        c => c as char,
                    };
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                c => out.push(c),
            }
        }
    }

    fn four(&mut self) -> Option<u32> {
        let h = self.b.get(self.at..self.at + 4)?;
        self.at += 4;
        u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_list_of_phones() {
        let j = Json::parse(
            "[\r\n  {\r\n    \"label\": \"Samsung \\u00e9 \\ud83d\\ude00\",\r\n    \"address\": \"192.168.1.5:5555\",\r\n    \"guid\": null,\r\n    \"hardwareSerial\": \"R5\"\r\n  }\r\n]",
        )
        .unwrap();
        let p = &j.list()[0];
        assert_eq!(p.get("label").unwrap().text(), Some("Samsung é 😀"));
        assert_eq!(p.get("address").unwrap().text(), Some("192.168.1.5:5555"));
        assert_eq!(p.get("guid"), Some(&Json::Null));
        assert!(p.get("guid").unwrap().text().is_none());
        assert!(p.get("other").is_none());
    }

    #[test]
    fn what_is_no_json_is_nothing() {
        for t in ["", "[", "{\"a\"}", "[1,]", "[1] x", "\"open", "\"\\u12", "nul", "{\"a\":1,}"] {
            assert_eq!(Json::parse(t), None, "{t}");
        }
        assert_eq!(Json::parse("[]"), Some(Json::List(vec![])));
        assert_eq!(Json::parse(" { \"a\" : -1.5 , \"b\" : [ true , false ] } ").unwrap().get("a"), Some(&Json::Number(-1.5)));
        assert_eq!(Json::parse(&"[".repeat(100_000)), None, "deeper than any file of ours");
    }
}
