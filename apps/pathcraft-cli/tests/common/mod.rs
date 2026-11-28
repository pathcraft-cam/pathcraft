//! Matching a JSON answer against an abbreviated one, as the agent tutorial and the user guide
//! show answers to their readers: an object shows some of its fields, `"…"` is any value, `…` in
//! a string or among an array's elements stands for any run, numbers compare by value.
#![allow(dead_code)]

use serde_json::Value;

/// What stands for "anything here" in an expected answer.
pub const ANY: &str = "…";

/// Whether `s` matches the string pattern `p`, whose `…` stand for any run of characters.
pub fn glob_str(p: &str, s: &str) -> bool {
    let parts: Vec<&str> = p.split(ANY).collect();
    let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
        return p == s;
    };
    if parts.len() == 1 {
        return p == s;
    }
    if s.len() < first.len() + last.len() || !s.starts_with(first) || !s.ends_with(last) {
        return false;
    }
    let mut rest = &s[first.len()..s.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(at) => rest = &rest[at + mid.len()..],
            None => return false,
        }
    }
    true
}

pub fn is_any(v: &Value) -> bool {
    v.as_str() == Some(ANY)
}

/// Why `actual` does not match `pattern` (at JSON pointer `at`); `None` when it matches.
pub fn mismatch(pattern: &Value, actual: &Value, at: &str) -> Option<String> {
    let show = |v: &Value| {
        let s = v.to_string();
        if s.chars().count() > 300 {
            format!("{}…", s.chars().take(300).collect::<String>())
        } else {
            s
        }
    };
    let differ = || {
        Some(format!(
            "at `{at}`: expected {}, got {}",
            show(pattern),
            show(actual)
        ))
    };
    match (pattern, actual) {
        (p, _) if is_any(p) => None,
        (Value::String(p), Value::String(a)) => (!glob_str(p, a)).then(differ).flatten(),
        (Value::Number(p), Value::Number(a)) => (p.as_f64() != a.as_f64()).then(differ).flatten(),
        (Value::Object(p), Value::Object(a)) => p.iter().find_map(|(k, v)| match a.get(k) {
            None => Some(format!("at `{at}`: no field `{k}` in {}", show(actual))),
            Some(x) => mismatch(v, x, &format!("{at}/{k}")),
        }),
        (Value::Array(p), Value::Array(a)) if !p.iter().any(is_any) => {
            if p.len() != a.len() {
                return Some(format!(
                    "at `{at}`: expected {} elements, got {}: {}",
                    p.len(),
                    a.len(),
                    show(actual)
                ));
            }
            p.iter()
                .zip(a)
                .enumerate()
                .find_map(|(i, (p, a))| mismatch(p, a, &format!("{at}/{i}")))
        }
        (Value::Array(p), Value::Array(a)) => (!glob_array(p, a)).then(differ).flatten(),
        (p, a) => (p != a).then(differ).flatten(),
    }
}

/// Whether array `a` matches pattern `p`, whose `"…"` elements stand for any run of elements.
pub fn glob_array(p: &[Value], a: &[Value]) -> bool {
    // ok[i][j]: p[i..] matches a[j..].
    let mut ok = vec![vec![false; a.len() + 1]; p.len() + 1];
    ok[p.len()][a.len()] = true;
    for i in (0..p.len()).rev() {
        for j in (0..=a.len()).rev() {
            ok[i][j] = if is_any(&p[i]) {
                ok[i + 1][j] || (j < a.len() && ok[i][j + 1])
            } else {
                j < a.len() && ok[i + 1][j + 1] && mismatch(&p[i], &a[j], "").is_none()
            };
        }
    }
    ok[0][0]
}
