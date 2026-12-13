//! The Rust the Slint compiler writes, cut into several crates' files.
//!
//! Slint writes one module a component, each before the ones that use
//! it, and the shared types, the globals and the window at the root.
//! That makes layers: `base` (shared types and globals), `kit` (the
//! components other components use, and the popup menu), the parts
//! (components only the window uses, spread by size), and `app` (the
//! window). What was private to one crate is made public.

use std::collections::{BTreeMap, BTreeSet};

/// How many crates the components only the window uses are spread over.
pub const PARTS: usize = 4;

pub struct Split {
    pub base: String,
    pub kit: String,
    pub parts: Vec<String>,
    pub app: String,
}

/// The index just past the token that starts at `i`.
fn token(s: &[u8], i: usize) -> usize {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let c = s[i];
    // r"..", r#".."#, br#".."#, but not the raw identifier r#name.
    let r = if c == b'b' && s.get(i + 1) == Some(&b'r') {
        i + 1
    } else {
        i
    };
    if s[r] == b'r' {
        let hashes = s[r + 1..].iter().take_while(|&&c| c == b'#').count();
        if s.get(r + 1 + hashes) == Some(&b'"') {
            let mut j = r + 2 + hashes;
            loop {
                if s[j] == b'"'
                    && s[j + 1..]
                        .iter()
                        .take(hashes)
                        .filter(|&&c| c == b'#')
                        .count()
                        == hashes
                {
                    return j + 1 + hashes;
                }
                j += 1;
            }
        }
        if hashes == 1 && s.get(r + 2).is_some_and(|&c| word(c)) {
            return r + 2 + s[r + 2..].iter().take_while(|&&c| word(c)).count();
        }
    }
    if c == b'"' || (c == b'b' && s.get(i + 1) == Some(&b'"')) {
        let mut j = if c == b'b' { i + 2 } else { i + 1 };
        while s[j] != b'"' {
            j += if s[j] == b'\\' { 2 } else { 1 };
        }
        return j + 1;
    }
    if c == b'\'' {
        if s[i + 1] == b'\\' {
            let mut j = i + 3;
            while s[j] != b'\'' {
                j += 1;
            }
            return j + 1;
        }
        let len = match s[i + 1] {
            0..=0x7f => 1,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 4,
        };
        if s.get(i + 1 + len) == Some(&b'\'') {
            return i + 2 + len;
        }
        // A lifetime.
        return i + 1 + s[i + 1..].iter().take_while(|&&c| word(c)).count();
    }
    if word(c) {
        return i + s[i..].iter().take_while(|&&c| word(c)).count();
    }
    i + 1
}

/// The items of `s`, each with the attributes before it.
fn items(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut out, mut depth, mut start, mut i) = (Vec::new(), 0usize, 0, 0);
    while i < b.len() {
        let end = token(b, i);
        match b[i] {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                depth -= 1;
                let next = b[end..].iter().find(|c| !c.is_ascii_whitespace());
                if depth == 0 && b[i] == b'}' && next != Some(&b';') {
                    out.push(&s[start..end]);
                    start = end;
                }
            }
            b';' if depth == 0 => {
                out.push(&s[start..end]);
                start = end;
            }
            _ => {}
        }
        i = end;
    }
    assert!(
        depth == 0 && s[start..].trim().is_empty(),
        "the generated code ends inside an item"
    );
    out
}

/// The identifiers in `s`, and none of the words in its strings.
fn words(s: &str) -> impl Iterator<Item = &str> {
    let b = s.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let start = i;
            i = token(b, i);
            let t = &s[start..i];
            let t = t.strip_prefix("r#").unwrap_or(t);
            if !t.ends_with(['"', '#']) && t.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                return Some(t);
            }
        }
        None
    })
}

/// An item's tokens, without its attributes.
fn head(item: &str) -> Vec<&str> {
    let b = item.as_bytes();
    let (mut out, mut i, mut depth) = (Vec::new(), 0, 0);
    let mut attribute = false;
    while i < b.len() && out.len() < 60 {
        let end = token(b, i);
        let t = &item[i..end];
        i = end;
        if t.trim().is_empty() {
            continue;
        }
        if depth == 0 && out.is_empty() && t == "#" {
            attribute = true;
        } else if attribute {
            match t {
                "[" => depth += 1,
                "]" => {
                    depth -= 1;
                    attribute = depth > 0;
                }
                _ => {}
            }
        } else {
            out.push(t);
        }
    }
    out
}

/// `item` with every private part of it public: what another crate
/// must reach once the module is cut.
fn public(item: &str) -> String {
    let h = head(item);
    let kind = h.iter().find(|t| **t != "pub").copied().unwrap_or("");
    let inherent = kind == "impl" && !h.iter().take_while(|t| **t != "{").any(|t| *t == "for");
    let fields = kind == "struct";
    let b = item.as_bytes();
    let mut out = String::with_capacity(item.len() + 256);
    let (mut i, mut depth, mut angle, mut attribute) = (0, 0usize, 0i32, None::<usize>);
    let mut last = "";
    // True where a struct's field or an impl's item may begin.
    let mut begin = false;
    let mut opened = false;
    while i < b.len() {
        let end = token(b, i);
        let t = &item[i..end];
        i = end;
        if t.trim().is_empty() {
            out.push_str(t);
            continue;
        }
        if attribute.is_some() || t == "#" {
            match t {
                "#" if attribute.is_none() => attribute = Some(0),
                "[" => attribute = attribute.map(|d| d + 1),
                "]" => attribute = attribute.map(|d| d - 1).filter(|d| *d > 0),
                _ => {}
            }
            out.push_str(t);
            continue;
        }
        if depth == 0
            && matches!(t, "const" | "static" | "struct" | "fn" | "enum" | "type")
            && last.is_empty()
            && kind == t
        {
            out.push_str("pub ");
        }
        if begin && depth == 1 {
            let field = fields && !matches!(t, "pub" | "}" | ")" | ",");
            let method = inherent && matches!(t, "fn" | "const") && last != "pub";
            if field || method {
                out.push_str("pub ");
            }
            begin = inherent && t == "pub";
        }
        match t {
            "{" | "(" | "[" => {
                depth += 1;
                if depth == 1 && !opened && (t == "{" || (fields && t == "(")) {
                    opened = true;
                    begin = true;
                }
            }
            "}" | ")" | "]" => {
                depth -= 1;
                if depth == 1 && inherent && t == "}" {
                    begin = true;
                }
            }
            "<" => angle += 1,
            ">" if last != "-" => angle -= 1,
            "," if depth == 1 && fields && angle == 0 => begin = true,
            ";" if depth == 1 && inherent => begin = true,
            _ => {}
        }
        out.push_str(t);
        last = t;
    }
    out
}

/// `pub (super)` as `pub`, wherever a line breaks inside it.
fn unscoped(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut pieces = code.split("(super)");
    out.push_str(pieces.next().unwrap_or(""));
    for piece in pieces {
        if !out.trim_end().ends_with("pub") {
            out.push_str("(super)");
        }
        out.push_str(piece);
    }
    out
}

pub fn split(code: &str) -> Split {
    let top = items(code);
    let module = top[0];
    assert_eq!(
        head(module)[..2],
        ["mod", "slint_generatedApp"],
        "the generated code's first item"
    );
    let exports = &code[module.len()..];
    let mut body = &module[module.find('{').unwrap() + 1..module.rfind('}').unwrap()];
    // `# ! [..]`, the module's own attributes, with the imports after.
    let mut header = String::new();
    while body.trim_start().starts_with("# !") {
        let end = body.find(')').unwrap();
        let end = end + body[end..].find(']').unwrap() + 1;
        header.push_str(&body[..end]);
        body = &body[end..];
    }
    let mut root = Vec::new();
    let mut modules: Vec<(String, &str)> = Vec::new();
    for item in items(body) {
        let h = head(item);
        match h.first().copied() {
            Some("mod") => modules.push((h[1].to_string(), item)),
            // Each module's own `use sc_X :: *`, written again below.
            Some("use") if h[1].starts_with("sc_") => {}
            Some("use") => header.push_str(item),
            _ => root.push(item),
        }
    }
    let mut owner = BTreeMap::new();
    for (i, (_, text)) in modules.iter().enumerate() {
        let w: Vec<&str> = words(text).collect();
        for pair in w.windows(2) {
            if pair[0] == "struct" && pair[1].starts_with("Inner") {
                owner.insert(pair[1], i);
            }
        }
    }
    let uses = |text: &str| {
        words(text)
            .filter_map(|w| owner.get(w).copied())
            .collect::<BTreeSet<usize>>()
    };
    let names =
        |item: &str, n: &str| words(item).any(|w| w == n || w.starts_with(&format!("{n}_")));

    let (mut base, mut popup, mut app) = (String::new(), String::new(), String::new());
    let mut kit = BTreeSet::new();
    for item in root {
        if names(item, "InnerApp") || words(item).any(|w| w == "App") {
            app.push_str(&public(item));
        } else if names(item, "InnerPopupMenuImpl") {
            kit.extend(uses(item));
            popup.push_str(&public(item));
        } else {
            assert!(
                uses(item).is_empty(),
                "a shared item names a component: {:?}",
                head(item)
            );
            base.push_str(&public(item));
        }
    }
    for (i, (_, text)) in modules.iter().enumerate() {
        kit.extend(uses(text).into_iter().filter(|&u| u != i));
    }
    let wrap = |inner: &str, needs: &[&str]| {
        let uses: String = needs
            .iter()
            .map(|c| format!("pub use {c}::generated::*;\n"))
            .collect();
        format!("pub mod generated {{\n{header}\n{uses}{inner}\n}}\n")
    };
    let component = |i: usize| {
        let (name, text) = &modules[i];
        let text = unscoped(text);
        format!("pub {}\npub use {name}::*;\n", text.trim_start())
    };
    let kit_code: String = kit.iter().map(|&i| component(i)).collect();
    let mut rest: Vec<usize> = (0..modules.len()).filter(|i| !kit.contains(i)).collect();
    rest.sort_by_key(|&i| (std::cmp::Reverse(modules[i].1.len()), i));
    let mut bins = vec![(0usize, BTreeSet::new()); PARTS];
    for i in rest {
        let bin = bins.iter_mut().min_by_key(|b| b.0).unwrap();
        bin.0 += modules[i].1.len();
        bin.1.insert(i);
    }
    let part_names: Vec<String> = (1..=PARTS)
        .map(|n| format!("greycard_slint_part{n}"))
        .collect();
    let mut all = vec!["greycard_slint_base", "greycard_slint_kit"];
    let lower = all.clone();
    all.extend(part_names.iter().map(String::as_str));
    Split {
        base: wrap(&base, &[]),
        kit: wrap(&(kit_code + &unscoped(&popup)), &lower[..1]),
        parts: bins
            .iter()
            .map(|(_, b)| wrap(&b.iter().map(|&i| component(i)).collect::<String>(), &lower))
            .collect(),
        app: wrap(&unscoped(&app), &all) + &exports.replace("slint_generatedApp", "generated"),
    }
}
