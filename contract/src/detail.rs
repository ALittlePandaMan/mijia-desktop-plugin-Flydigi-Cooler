use crate::package::{identifier, Model};
use crate::{invalid, Result};
use cssparser::{Parser, ParserInput, Token as CssToken};
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use serde::{Deserialize, Serialize};
use std::{cell::Cell, collections::BTreeSet};

pub const MIN_HOST: &str = "0.1.5";
pub const MAX_FILES: usize = 64;
pub const MAX_FILE: usize = 1024 * 1024;
pub const MAX_TOTAL: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetailPage {
    pub bridge_version: u16,
    pub entry: String,
    pub files: Vec<String>,
    pub read: Vec<String>,
    #[serde(default)]
    pub write: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub tasks: Vec<String>,
}

pub fn content_type(path: &str) -> Option<&'static str> {
    Some(match path.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

fn detail_path(path: &str) -> bool {
    path.len() <= 200 && content_type(path).is_some()
        && path.strip_prefix("detail/").is_some_and(|parts|
            parts.split('/').all(|part| identifier(part) && !part.contains("..")))
}

impl DetailPage {
    pub fn validate(&self, model: &Model, artwork: &BTreeSet<&str>, host: &str) -> Result<()> {
        use crate::package::Kind;
        let host = semver::VersionReq::parse(host).map_err(|_| invalid("宿主版本范围无效。"))?;
        let minimum = semver::Version::parse(MIN_HOST).unwrap();
        // Require an explicit lower bound at or above the bridge's first version.
        let minimum_declared = host.comparators.iter().any(|cmp|
            matches!(cmp.op, semver::Op::Greater | semver::Op::GreaterEq | semver::Op::Exact | semver::Op::Caret | semver::Op::Tilde)
            && semver::Version::new(cmp.major, cmp.minor.unwrap_or(0), cmp.patch.unwrap_or(0)) >= minimum
            && cmp.pre.is_empty());
        if !minimum_declared {
            return Err(invalid(&format!("独立详情页要求客户端 {MIN_HOST} 或更高版本。")));
        }
        let unique = |list: &[String], max| list.len() <= max
            && list.iter().collect::<BTreeSet<_>>().len() == list.len();
        let find = |id: &str| model.controls.iter().find(|control| control.id == id);
        if self.bridge_version != 1
            || !self.entry.starts_with("detail/") || !self.entry.ends_with(".html")
            || !self.files.contains(&self.entry) || !unique(&self.files, MAX_FILES)
            || self.files.iter().any(|file| !(detail_path(file) || artwork.contains(file.as_str()))
                || file.ends_with(".html") && *file != self.entry)
            || !unique(&self.read, 128) || !unique(&self.write, 128)
            || !unique(&self.actions, 128) || !unique(&self.tasks, 16)
            || self.read.iter().any(|id| model.reply_only(id) || find(id).is_none_or(|c| c.kind == Kind::Action))
            || self.write.iter().any(|id| !self.read.contains(id)
                || find(id).is_none_or(|c| matches!(c.kind, Kind::Reading | Kind::Action)))
            || self.actions.iter().any(|id| model.reply_only(id) || find(id).is_none_or(|c| c.kind != Kind::Action))
            || self.tasks.iter().any(|id| !model.tasks().any(|(task, _)| task == id))
        {
            return Err(invalid("入口、资源路径、桥接版本或控件授权无效。"));
        }
        Ok(())
    }
}

fn local_reference(file: &str, value: &str, allowed: &[String]) -> bool {
    let path = value.strip_prefix("./").unwrap_or(value);
    if let Some(artwork) = path.strip_prefix("../") {
        return file.rsplit_once('/').unwrap().0 == "detail"
            && crate::extensions::asset_path(artwork) && allowed.iter().any(|s| s == artwork);
    }
    if path.starts_with("../") || path.contains("..") || path.starts_with('/') || path.contains([':', '\\', '?', '#', '%']) {
        return false;
    }
    let resolved = format!("{}/{}", file.rsplit_once('/').unwrap().0, path);
    allowed.contains(&resolved)
}

struct Html<'a> {
    file: &'a str,
    allowed: &'a [String],
    invalid: Cell<bool>,
}

impl TokenSink for Html<'_> {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        if let Token::TagToken(tag) = token {
            if tag.kind != TagKind::StartTag { return TokenSinkResult::Continue; }
            let name = tag.name.as_ref();
            let attr = |name: &str| tag.attrs.iter().find(|a| a.name.local.as_ref() == name)
                .map(|a| a.value.as_ref());
            let bad = matches!(name, "base" | "iframe" | "frame" | "object" | "embed" | "form" | "style" | "applet")
                || name == "meta" && attr("http-equiv").is_some()
                || name == "link" && attr("rel") != Some("stylesheet")
                || name == "script" && attr("src").is_none()
                || tag.attrs.iter().any(|a| {
                    let key = a.name.local.as_ref();
                    let v = a.value.as_ref();
                    key.starts_with("on") || matches!(key, "style" | "srcdoc" | "action" | "formaction" | "ping" | "srcset" | "background" | "attributionsrc" | "download" | "target")
                        || key == "href" && name != "link" && !v.starts_with('#')
                        || matches!(key, "src" | "poster") && !local_reference(self.file, v, self.allowed)
                        || key == "href" && name == "link" && !local_reference(self.file, v, self.allowed)
                });
            self.invalid.set(self.invalid.get() || bad);
        }
        TokenSinkResult::Continue
    }
}

fn css(file: &str, text: &str, allowed: &[String]) -> bool {
    fn check<'i>(parser: &mut Parser<'i, '_>, file: &str, allowed: &[String], depth: usize)
        -> std::result::Result<(), cssparser::ParseError<'i, ()>> {
        if depth > 32 { return Err(parser.new_custom_error(())); }
        while !parser.is_exhausted() {
            let token = parser.next()?.clone();
            match token {
                CssToken::UnquotedUrl(url) if !local_reference(file, &url, allowed) =>
                    return Err(parser.new_custom_error(())),
                CssToken::AtKeyword(name) if name.eq_ignore_ascii_case("import") =>
                    return Err(parser.new_custom_error(())),
                CssToken::Function(name) if name.eq_ignore_ascii_case("url") => {
                    parser.parse_nested_block(|nested| {
                        if local_reference(file, &nested.expect_string()?, allowed) { Ok(()) }
                        else { Err(nested.new_custom_error(())) }
                    })?;
                }
                CssToken::Function(_) | CssToken::ParenthesisBlock | CssToken::SquareBracketBlock | CssToken::CurlyBracketBlock =>
                    parser.parse_nested_block(|nested| check(nested, file, allowed, depth+1))?,
                token if token.is_parse_error() => return Err(parser.new_custom_error(())),
                _ => {}
            }
        }
        Ok(())
    }
    check(&mut Parser::new(&mut ParserInput::new(text)), file, allowed, 0).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> Vec<String> {
        ["detail/index.html","detail/page.js","detail/main.css","detail/logo.svg","assets/product.webp"]
            .into_iter().map(String::from).collect()
    }

    #[test]
    fn permits_local_script_styles_and_existing_artwork() {
        let html = br#"<!doctype html><link rel="stylesheet" href="main.css"><img src="../assets/product.webp"><script src="page.js"></script>"#;
        assert!(validate_file("detail/index.html", html, &allowed()).is_ok());
        assert!(validate_file("detail/main.css", b".card { background:url(logo.svg) }", &allowed()).is_ok());
        assert!(validate_file("detail/logo.svg", br#"<svg xmlns="http://www.w3.org/2000/svg"><circle r="4"/></svg>"#, &allowed()).is_ok());
    }

    #[test]
    fn rejects_unlisted_and_external_resources_and_active_svg() {
        for html in [
            r#"<script src="https://example.invalid/app.js"></script>"#,
            r#"<script src="&#47;&#47;example.invalid/app.js"></script>"#,
            r#"<img src="../assets/unlisted.webp">"#,
            r#"<img srcset="logo.svg, //example.invalid/2x 2x">"#,
            r#"<meta http-equiv="refresh" content="1;url=other">"#,
        ] {
            assert!(validate_file("detail/index.html", html.as_bytes(), &allowed()).is_err());
        }
        for css in [
            r#".card{background:url(https://example.invalid/asset)}"#,
            r#".card{background:url("unlisted.svg")}"#,
            r#"@import "main.css";"#,
        ] {
            assert!(validate_file("detail/main.css", css.as_bytes(), &allowed()).is_err());
        }
        assert!(validate_file("detail/logo.svg", br#"<svg><script>x</script></svg>"#, &allowed()).is_err());
        for path in ["detail/../escaped.js","detail/dir//page.js","detail/dir\\page.js","detail/remote:page.js","detail/%2fpage.js"] {
            assert!(!detail_path(path));
        }
    }
}

fn svg(text: &str) -> bool {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut depth = 0usize;
    let mut root = false;
    loop {
        let Ok(event) = reader.read_event() else { return false };
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.name();
                if depth == 0 {
                    if root || name.as_ref() != "svg" { return false; }
                    root = true;
                }
                if !matches!(name.as_ref(), "svg" | "g" | "path" | "circle" | "ellipse"
                    | "rect" | "line" | "polygon" | "polyline" | "title" | "desc"
                    | "defs" | "stop" | "linearGradient" | "radialGradient" | "clipPath") {
                    return false;
                }
                if !tag.attributes().all(|item| item.is_ok_and(|a| {
                    let key = a.key.as_ref();
                    if key == "xmlns" { return a.value.as_ref() == "http://www.w3.org/2000/svg"; }
                    !key.starts_with("on") && !key.contains(':') && !matches!(key, "style" | "href")
                        && !a.value.contains(['&', '\\'])
                        && !a.value.as_bytes().windows(4).any(|b| b.eq_ignore_ascii_case(b"url("))
                })) { return false; }
                if matches!(event, Event::Start(_)) { depth += 1; }
            }
            Event::End(_) => { if depth == 0 { return false; } depth -= 1; }
            Event::Text(_) | Event::Decl(_) | Event::Comment(_) => {}
            Event::Eof => return root && depth == 0,
            _ => return false,
        }
    }
}

pub(crate) fn validate_file(file: &str, bytes: &[u8], allowed: &[String]) -> Result<()> {
    let text = || std::str::from_utf8(bytes).ok().filter(|s| !s.contains('\0'));
    let valid = match file.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => text().is_some_and(|text| {
            let tokenizer = Tokenizer::new(Html { file, allowed, invalid: Cell::new(false) }, TokenizerOpts::default());
            let input = BufferQueue::default();
            input.push_back(text.into());
            let _ = tokenizer.feed(&input);
            tokenizer.end();
            !tokenizer.sink.invalid.get()
        }),
        Some("css") => text().is_some_and(|text| css(file, text, allowed)),
        Some("svg") => text().is_some_and(svg),
        Some("js") => text().is_some(),
        Some("woff2") => bytes.starts_with(b"wOF2"),
        Some("png" | "webp") => crate::assets::valid_image(file, bytes),
        _ => false,
    };
    if !valid { return Err(invalid(&format!("独立详情页资源 {file} 格式无效或引用未声明资源。"))); }
    Ok(())
}
