//! A JSON Schema (2020-12, as `schemars` writes the repository's schemas) as HTML: the fields of
//! the root and of every definition in `$defs`, each with its type, whether it is required, its
//! default, its constraints and its description.
//!
//! - Anchors: a definition is `#<prefix><Name>`, a field `#<prefix><Name>.<field>` (`#<prefix><field>`
//!   at the root), a field of an inline object `…<field>.<inner>`. A `$ref` is a link to its
//!   definition's anchor, so the site's link check finds a reference to a missing definition.
//! - Variants (`oneOf`, `anyOf`) are listed one by one; an inline object is shown below the table
//!   that names it.
//! - A keyword the renderer does not know is shown as it is, never dropped.

use super::esc;
use std::fmt::Write as _;

use serde_json::Value;

/// How deep inline schemas nest before the renderer stops (golden rule 3: bounded recursion).
const MAX_DEPTH: usize = 12;

/// Keywords the renderer shows in its own way.
const KNOWN: &[&str] = &[
    "$schema",
    "$id",
    "$comment",
    "$defs",
    "$ref",
    "title",
    "description",
    "type",
    "format",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "const",
    "enum",
    "oneOf",
    "anyOf",
    "default",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minItems",
    "maxItems",
    "minLength",
    "maxLength",
    "pattern",
];

/// Renders schema descriptions (Markdown, inline) for the page being built.
pub trait Describe {
    fn describe(&mut self, md: &str) -> String;
    fn problem(&mut self, what: String);
}

pub struct Renderer<'a, D: Describe> {
    /// Prepended to every anchor, so two schemas can share a page (a command's parameters and
    /// output).
    pub prefix: &'a str,
    pub d: &'a mut D,
}

impl<D: Describe> Renderer<'_, D> {
    /// The root's fields and variants, then each definition under a heading of `level`.
    pub fn document(&mut self, schema: &Value, level: u8) -> String {
        let mut out = self.block(schema, "", 0);
        if let Some(defs) = schema.get("$defs").and_then(Value::as_object) {
            for (name, def) in defs {
                let id = format!("{}{name}", self.prefix);
                let _ = write!(
                    out,
                    "<h{level} id=\"{}\"><code>{}</code></h{level}>\n{}",
                    esc(&id),
                    esc(name),
                    self.block(def, name, 0)
                );
            }
        }
        out
    }

    /// The anchor of a field: `base.field`, or `field` at the root.
    fn anchor(&self, base: &str, field: &str) -> String {
        if base.is_empty() {
            format!("{}{field}", self.prefix)
        } else {
            format!("{}{base}.{field}", self.prefix)
        }
    }

    /// A schema's description, fields, variants and allowed values. `base` names it for anchors.
    fn block(&mut self, s: &Value, base: &str, depth: usize) -> String {
        let mut out = String::new();
        if depth > MAX_DEPTH {
            self.d.problem(format!(
                "schema `{base}` nests deeper than {MAX_DEPTH} levels"
            ));
            return out;
        }
        let Some(obj) = s.as_object() else {
            return out;
        };
        if let Some(desc) = obj.get("description").and_then(Value::as_str) {
            let _ = writeln!(out, "<p>{}</p>", self.d.describe(desc));
        }
        if let Some(props) = obj.get("properties").and_then(Value::as_object) {
            let required: Vec<&str> = obj
                .get("required")
                .and_then(Value::as_array)
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let mut below = String::new();
            out.push_str(
                "<table class=\"fields\">\n<thead><tr><th>Field</th><th>Type</th><th>Default</th>\
                 <th>Description</th></tr></thead>\n<tbody>\n",
            );
            for (name, p) in props {
                let id = self.anchor(base, name);
                let sub = format!("{id}-detail");
                let complex = is_complex(p);
                let ty = if complex {
                    format!(
                        "<a href=\"#{}\">{}</a>",
                        esc(&sub),
                        self.type_label(p, depth)
                    )
                } else {
                    self.type_label(p, depth)
                };
                let req = if required.contains(&name.as_str()) {
                    " <span class=\"req\">required</span>"
                } else {
                    ""
                };
                let default = p.get("default").map_or(String::new(), |v| {
                    format!("<code>{}</code>", esc(&v.to_string()))
                });
                let mut desc = p
                    .get("description")
                    .and_then(Value::as_str)
                    .map_or(String::new(), |d| self.d.describe(d));
                let cons = constraints(p);
                if !cons.is_empty() {
                    let _ = write!(desc, " <span class=\"cons\">{}</span>", esc(&cons));
                }
                let _ = writeln!(
                    out,
                    "<tr id=\"{}\"><td><code>{}</code>{req}</td><td>{ty}</td><td>{default}</td>\
                     <td>{desc}</td></tr>",
                    esc(&id),
                    esc(name)
                );
                if complex {
                    let nested = self.block_without_description(p, &id_base(base, name), depth + 1);
                    let _ = writeln!(
                        below,
                        "<div class=\"sub\" id=\"{}\"><p class=\"sub-title\"><code>{}</code></p>\n{nested}</div>",
                        esc(&sub),
                        esc(&id_base(base, name))
                    );
                }
            }
            out.push_str("</tbody>\n</table>\n");
            out.push_str(&below);
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(variants) = obj.get(key).and_then(Value::as_array) {
                let _ = writeln!(
                    out,
                    "<p>{}</p>\n<ol class=\"variants\">",
                    if key == "oneOf" {
                        "Exactly one of:"
                    } else {
                        "Any of:"
                    }
                );
                for (i, v) in variants.iter().enumerate() {
                    let desc = v
                        .get("description")
                        .and_then(Value::as_str)
                        .map_or(String::new(), |d| {
                            format!("<p>{}</p>\n", self.d.describe(d))
                        });
                    let vbase =
                        id_base(base, &variant_name(v).unwrap_or(format!("{key}{}", i + 1)));
                    let (label, inner) = match single_field(v) {
                        // `{"box": {…}}`: the tag, then the inline object's fields.
                        Some((tag, p)) if is_complex(p) => (
                            format!("<code>{}</code>", esc(tag)),
                            format!(
                                "{desc}{}",
                                self.block_without_description(p, &vbase, depth + 1)
                            ),
                        ),
                        _ if is_complex_variant(v) => (
                            self.variant_label(v, depth),
                            self.block(v, &vbase, depth + 1),
                        ),
                        _ => (self.variant_label(v, depth), desc),
                    };
                    let _ = writeln!(out, "<li>{label}\n{inner}</li>");
                }
                out.push_str("</ol>\n");
            }
        }
        if obj.get("properties").is_none()
            && obj.get("oneOf").is_none()
            && obj.get("anyOf").is_none()
        {
            let label = self.type_label(s, depth);
            let cons = constraints(s);
            let _ = write!(out, "<p class=\"type\">Type: {label}");
            if !cons.is_empty() {
                let _ = write!(out, " <span class=\"cons\">{}</span>", esc(&cons));
            }
            out.push_str("</p>\n");
            if let Some(items) = obj.get("items").filter(|i| is_complex(i)) {
                let _ = writeln!(out, "<p>Each item:</p>");
                out.push_str(&self.block(items, &id_base(base, "items"), depth + 1));
            }
        }
        out
    }

    fn block_without_description(&mut self, s: &Value, base: &str, depth: usize) -> String {
        match s.as_object() {
            Some(obj) if obj.contains_key("description") => {
                let mut stripped = obj.clone();
                stripped.remove("description");
                self.block(&Value::Object(stripped), base, depth)
            }
            _ => self.block(s, base, depth),
        }
    }

    /// The variant's tag: its single property (`{"facing": …}`), its `const` fields
    /// (`kind = "flat"`), or its type.
    fn variant_label(&mut self, v: &Value, depth: usize) -> String {
        if let Some(props) = v.get("properties").and_then(Value::as_object) {
            let consts: Vec<String> = props
                .iter()
                .filter_map(|(k, p)| {
                    p.get("const")
                        .map(|c| format!("<code>{}: {}</code>", esc(k), esc(&c.to_string())))
                })
                .collect();
            if !consts.is_empty() {
                return consts.join(", ");
            }
            if props.len() == 1
                && let Some((k, p)) = props.iter().next()
            {
                return format!("<code>{}</code>: {}", esc(k), self.type_label(p, depth + 1));
            }
            return "object".to_owned();
        }
        self.type_label(v, depth + 1)
    }

    /// A one-line type: `number`, `string or null`, `array of Tool`, a link to a definition.
    fn type_label(&mut self, s: &Value, depth: usize) -> String {
        if depth > MAX_DEPTH {
            return "…".to_owned();
        }
        let Some(obj) = s.as_object() else {
            return match s {
                Value::Bool(true) => "any".to_owned(),
                Value::Bool(false) => "nothing".to_owned(),
                _ => esc(&s.to_string()),
            };
        };
        if let Some(r) = obj.get("$ref").and_then(Value::as_str) {
            return match r.strip_prefix("#/$defs/") {
                Some(name) => format!(
                    "<a href=\"#{}\"><code>{}</code></a>",
                    esc(&format!("{}{name}", self.prefix)),
                    esc(name)
                ),
                None => {
                    self.d.problem(format!("unsupported `$ref` `{r}`"));
                    format!("<code>{}</code>", esc(r))
                }
            };
        }
        if let Some(c) = obj.get("const") {
            return format!("<code>{}</code>", esc(&c.to_string()));
        }
        if let Some(e) = obj.get("enum").and_then(Value::as_array) {
            let vals: Vec<String> = e
                .iter()
                .map(|v| format!("<code>{}</code>", esc(&v.to_string())))
                .collect();
            return format!("one of {}", vals.join(", "));
        }
        for key in ["anyOf", "oneOf"] {
            if let Some(vs) = obj.get(key).and_then(Value::as_array) {
                if vs.iter().all(|v| !is_complex_variant(v)) {
                    let labels: Vec<String> =
                        vs.iter().map(|v| self.type_label(v, depth + 1)).collect();
                    return labels.join(" or ");
                }
                return "one of the variants".to_owned();
            }
        }
        let types: Vec<&str> = match obj.get("type") {
            Some(Value::String(t)) => vec![t.as_str()],
            Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if types.is_empty() {
            return if obj.contains_key("properties") {
                "object".to_owned()
            } else {
                "any".to_owned()
            };
        }
        let labels: Vec<String> = types
            .iter()
            .map(|t| match *t {
                "array" => match obj.get("items") {
                    Some(items) if is_complex(items) => "array of objects".to_owned(),
                    Some(items) => format!("array of {}", self.type_label(items, depth + 1)),
                    None => "array".to_owned(),
                },
                "integer" | "number" => match obj.get("format").and_then(Value::as_str) {
                    Some(f) if !matches!(f, "double" | "float") => format!("{t} ({})", esc(f)),
                    _ => (*t).to_owned(),
                },
                t => esc(t),
            })
            .collect();
        labels.join(" or ")
    }
}

/// The single field of an externally tagged variant (`{"facing": …}`) without a `const`.
fn single_field(v: &Value) -> Option<(&String, &Value)> {
    let props = v.get("properties")?.as_object()?;
    let mut it = props.iter();
    match (it.next(), it.next()) {
        (Some((k, p)), None) if p.get("const").is_none() => Some((k, p)),
        _ => None,
    }
}

/// A variant's name for anchors: its single field, or the string value of its first `const`
/// field (`kind: "flat"` → `flat`).
fn variant_name(v: &Value) -> Option<String> {
    if let Some((k, _)) = single_field(v) {
        return Some(k.clone());
    }
    v.get("properties")?
        .as_object()?
        .values()
        .find_map(|p| p.get("const")?.as_str().map(str::to_owned))
}

fn id_base(base: &str, field: &str) -> String {
    if base.is_empty() {
        field.to_owned()
    } else {
        format!("{base}.{field}")
    }
}

/// An inline object with fields, or variants among which one is: shown below its table.
fn is_complex(s: &Value) -> bool {
    let Some(obj) = s.as_object() else {
        return false;
    };
    if obj.contains_key("$ref") {
        return false;
    }
    if obj.contains_key("properties") {
        return true;
    }
    if let Some(items) = obj.get("items") {
        return is_complex(items);
    }
    ["oneOf", "anyOf"].iter().any(|k| {
        obj.get(*k)
            .and_then(Value::as_array)
            .is_some_and(|vs| vs.iter().any(is_complex_variant))
    })
}

/// A variant shown with its own fields: not a bare `{"tag": <simple>}`.
fn is_complex_variant(v: &Value) -> bool {
    if let Some(props) = v.get("properties").and_then(Value::as_object)
        && props.len() == 1
        && props
            .values()
            .all(|p| !is_complex(p) && p.get("const").is_none())
    {
        return false;
    }
    v.as_object().is_some_and(|o| {
        !o.contains_key("$ref")
            && (o.contains_key("properties")
                || o.contains_key("oneOf")
                || o.contains_key("anyOf")
                || o.get("items").is_some_and(is_complex))
    })
}

/// Ranges, item counts, patterns and any keyword the renderer does not know, as plain text.
pub fn constraints(s: &Value) -> String {
    let Some(obj) = s.as_object() else {
        return String::new();
    };
    let mut c = Vec::new();
    let num = |k: &str| obj.get(k).map(Value::to_string);
    if let Some(v) = num("minimum") {
        c.push(format!("≥ {v}"));
    }
    if let Some(v) = num("exclusiveMinimum") {
        c.push(format!("> {v}"));
    }
    if let Some(v) = num("maximum") {
        c.push(format!("≤ {v}"));
    }
    if let Some(v) = num("exclusiveMaximum") {
        c.push(format!("< {v}"));
    }
    for (min, max, what) in [
        ("minItems", "maxItems", "items"),
        ("minLength", "maxLength", "characters"),
    ] {
        match (num(min), num(max)) {
            (Some(a), Some(b)) if a == b => c.push(format!("{a} {what}")),
            (a, b) => {
                if let Some(a) = a {
                    c.push(format!("at least {a} {what}"));
                }
                if let Some(b) = b {
                    c.push(format!("at most {b} {what}"));
                }
            }
        }
    }
    if let Some(p) = obj.get("pattern").and_then(Value::as_str) {
        c.push(format!("pattern {p}"));
    }
    for (k, v) in obj {
        if !KNOWN.contains(&k.as_str()) {
            c.push(format!("{k}: {v}"));
        }
    }
    if c.is_empty() {
        String::new()
    } else {
        format!("({})", c.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Default)]
    struct Plain(Vec<String>);
    impl Describe for Plain {
        fn describe(&mut self, md: &str) -> String {
            esc(md)
        }
        fn problem(&mut self, what: String) {
            self.0.push(what);
        }
    }

    #[test]
    fn fields_types_defaults_and_definitions() {
        let s = json!({
            "type": "object",
            "properties": {
                "d": { "type": "number", "format": "double", "minimum": 0, "description": "Diameter." },
                "unit": { "anyOf": [{ "$ref": "#/$defs/Units" }, { "type": "null" }], "default": null },
                "box": { "type": "object", "properties": { "min": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 } } },
                "x": { "type": "string", "x-odd": 1 }
            },
            "required": ["d"],
            "$defs": { "Units": { "type": "string", "enum": ["mm", "inch"] } }
        });
        let mut d = Plain::default();
        let html = Renderer {
            prefix: "p-",
            d: &mut d,
        }
        .document(&s, 2);
        assert!(
            html.contains(r#"<tr id="p-d"><td><code>d</code> <span class="req">required</span>"#),
            "{html}"
        );
        assert!(html.contains("(≥ 0)"), "{html}");
        assert!(
            html.contains(r##"<a href="#p-Units"><code>Units</code></a> or null"##),
            "{html}"
        );
        assert!(html.contains("<code>null</code>"), "{html}");
        assert!(
            html.contains(r#"<div class="sub" id="p-box-detail">"#),
            "{html}"
        );
        assert!(html.contains(r#"<tr id="p-box.min">"#), "{html}");
        assert!(html.contains("(3 items)"), "{html}");
        assert!(
            html.contains("x-odd: 1"),
            "an unknown keyword is shown: {html}"
        );
        assert!(
            html.contains(r#"<h2 id="p-Units"><code>Units</code></h2>"#),
            "{html}"
        );
        assert!(
            html.contains(r#"one of <code>&quot;mm&quot;</code>, <code>&quot;inch&quot;</code>"#),
            "{html}"
        );
        assert!(d.0.is_empty());
    }

    #[test]
    fn tagged_variants_are_listed() {
        let s = json!({ "oneOf": [
            { "type": "object", "properties": { "facing": { "$ref": "#/$defs/Facing" } }, "required": ["facing"] },
            { "type": "object", "properties": { "kind": { "const": "flat" }, "d": { "type": "number" } } }
        ]});
        let mut d = Plain::default();
        let html = Renderer {
            prefix: "",
            d: &mut d,
        }
        .document(&s, 2);
        assert!(
            html.contains(r##"<code>facing</code>: <a href="#Facing">"##),
            "{html}"
        );
        assert!(
            html.contains(r#"<code>kind: &quot;flat&quot;</code>"#),
            "{html}"
        );
        assert!(html.contains(r#"<tr id="flat.d">"#), "{html}");
    }

    #[test]
    fn deep_nesting_stops_with_a_problem() {
        let mut s = json!({ "type": "string" });
        for _ in 0..20 {
            s = json!({ "type": "object", "properties": { "a": s } });
        }
        let mut d = Plain::default();
        let _ = Renderer {
            prefix: "",
            d: &mut d,
        }
        .document(&s, 2);
        assert!(!d.0.is_empty());
    }
}
