// SPDX-License-Identifier: GPL-3.0-only

//! The subset of adblock-rust rules that Ladybird can apply.

use adblock::filters::network::{NetworkFilter, NetworkFilterMask};
use adblock::lists::{ParsedLine, parse_filter};

#[cfg(test)]
mod benchmark;
mod cosmetic;
#[cfg(test)]
mod tests;

pub const PRIVACY_RULES: &str = concat!(
    include_str!("shields/privacy.txt"),
    include_str!("shields/payments.txt"),
);
pub const AGGRESSIVE_PRIVACY_RULES: &str = include_str!("shields/privacy.txt");

#[derive(Debug, PartialEq, Eq)]
pub struct PreparedList {
    /// Trimmed, LF-terminated rules suitable for concatenation with other lists.
    pub rules: String,
    /// Unsupported lines omitted, not counting comments, headers or blank lines.
    pub skipped: usize,
}

pub(crate) fn validate_rules(input: &str) -> Result<(), String> {
    for (number, line) in lines(input) {
        check_rule(line).map_err(|error| format!("Line {number}: {error}"))?;
    }
    Ok(())
}

/// Prepare an external list without enabling parts of unsupported rules. A failed
/// refresh must not replace a previously usable list with an empty one.
pub fn prepare_list(input: &str) -> Result<PreparedList, String> {
    if input.len() as u64 > crate::settings::MAX_CONTENT_BLOCKER_LIST_BYTES {
        return Err("Filter list exceeds 64 MiB".into());
    }
    let list = prepare_rules(input)?;
    if !list
        .rules
        .contains(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
    {
        return Err(format!(
            "No supported filter rules ({} skipped)",
            list.skipped
        ));
    }
    Ok(list)
}

pub fn prepare_rules(input: &str) -> Result<PreparedList, String> {
    let mut rules = String::new();
    let mut skipped = 0;
    let mut depth = 0usize;
    let mut continuation = false;
    for (index, raw) in input.lines().enumerate() {
        let number = index + 1;
        let line = clean_line(raw);
        if line.contains('\0') {
            return Err(format!("Line {number}: expected a text filter list"));
        }
        if is_ignored(line) {
            continuation = false;
            continue;
        }
        if line.starts_with(['<', '{'])
            || (line.starts_with('[') && !line.starts_with("[$") && !line.contains("]#"))
        {
            return Err(format!("Line {number}: expected a text filter list"));
        }
        if let Some(directive) = line.strip_prefix("!#") {
            continuation = false;
            let name = directive
                .trim_start()
                .split([' ', '\t', '('])
                .next()
                .unwrap_or("");
            match name.to_ascii_lowercase().as_str() {
                "if" => depth += 1,
                "else" | "endif" if depth == 0 => {
                    return Err(format!("Line {number}: unmatched conditional directive"));
                }
                "endif" => depth -= 1,
                _ => {}
            }
            skipped += 1;
            continue;
        }
        let continued = continuation;
        continuation = line.ends_with('\\');
        if depth != 0 || continued || line.starts_with("[$") || check_rule(line).is_err() {
            skipped += 1;
            continue;
        }
        rules.push_str(line);
        rules.push('\n');
    }
    if depth != 0 {
        return Err("Unterminated conditional directive".into());
    }
    Ok(PreparedList { rules, skipped })
}

fn clean_line(raw: &str) -> &str {
    raw.trim().trim_start_matches('\u{feff}').trim()
}

fn is_ignored(line: &str) -> bool {
    line.is_empty()
        || (line.starts_with('!') && !line.starts_with("!#"))
        || line == "#"
        || line.starts_with("# ")
        || line.starts_with("#\t")
        || (line.ends_with(']') && (line.starts_with("[Adblock") || line.starts_with("[uBlock")))
}

fn lines(input: &str) -> impl Iterator<Item = (usize, &str)> {
    input.lines().enumerate().filter_map(|(index, line)| {
        let line = clean_line(line);
        if line.contains('\0') {
            return Some((index + 1, line));
        }
        (!is_ignored(line)).then_some((index + 1, line))
    })
}

fn check_rule(line: &str) -> Result<(), String> {
    if line.starts_with("!#") || line.ends_with('\\') {
        return Err("List directives and continued lines are not supported".into());
    }
    if line.len() > 64 * 1024 || line.contains(|c: char| c.is_control() && c != '\t') {
        return Err("A rule must be one text line of at most 64 KiB".into());
    }
    if line.chars().nth(2).is_none() && line.chars().all(char::is_alphanumeric) {
        return Err("Use at least 3 characters for bare text or add $domain=example.org.".into());
    }
    match parse_filter(line, false, Default::default()).map_err(|e| e.to_string())? {
        ParsedLine::Cosmetic(filter) => cosmetic::check(line, &filter),
        ParsedLine::Network(filter) => check_network(line, &filter),
    }
    .map_err(str::to_owned)
}

fn valid_domain(value: &str) -> bool {
    let domain = value.strip_prefix('~').unwrap_or(value);
    domain.split('.').all(|label| {
        !label.is_empty()
            && label
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    })
}

fn skip_regex(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'/' {
            return i + 1;
        } else {
            i += 1;
        }
    }
    i
}

fn split_options(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = if line.starts_with("@@") { 2 } else { 0 };
    if bytes.get(i) == Some(&b'/') {
        i = skip_regex(bytes, i + 1);
        return if bytes.get(i) == Some(&b'$') {
            (&line[..i], &line[i + 1..])
        } else {
            (line, "")
        };
    }
    let mut dollar = None;
    while i < bytes.len() {
        if bytes[i] == b'=' && bytes.get(i + 1) == Some(&b'/') {
            i = skip_regex(bytes, i + 2);
            continue;
        }
        if bytes[i] == b'$' {
            dollar = Some(i);
        }
        i += 1;
    }
    dollar.map_or((line, ""), |at| (&line[..at], &line[at + 1..]))
}

fn check_network(line: &str, filter: &NetworkFilter<'_>) -> Result<(), &'static str> {
    let (pattern, options) = split_options(line);
    let pattern = pattern.strip_prefix("@@").unwrap_or(pattern);
    if pattern.contains(char::is_whitespace)
        || pattern.starts_with(['<', '{', '[', '#', '!'])
        || pattern.starts_with("||^")
        || pattern.contains("##")
        || pattern.contains("#@#")
        || pattern.ends_with("||")
        || (pattern.trim_matches(['|', '^', '*']).is_empty() && options.is_empty())
    {
        return Err("Expected an Adblock network pattern");
    }
    if filter.has_to_option() {
        return Err("Destination domain filters ($to) are not supported");
    }
    if filter.is_redirect() && !filter.modifier_option.is_some_and(builtin_redirect) {
        return Err("Only Ladybird’s built-in replacement resources are supported");
    }
    for option in options.split(',') {
        let (key, value) = option.split_once('=').unwrap_or((option, ""));
        match key {
            "tag" => return Err("Tagged rules are not enabled"),
            "domain" | "from" if !value.split('|').all(valid_domain) => {
                return Err("Expected a list of source hostnames");
            }
            "method" => {
                if !filter.mask.intersects(NetworkFilterMask::FROM_ANY_METHODS) {
                    return Err("Method filters must match at least one supported method");
                }
                for method in value.split('|') {
                    let method = method.strip_prefix('~').unwrap_or(method);
                    if !["get", "head", "post"]
                        .iter()
                        .any(|m| method.eq_ignore_ascii_case(m))
                    {
                        return Err("Only GET, HEAD and POST method filters are supported");
                    }
                }
            }
            "csp" if value.is_empty() && !line.starts_with("@@") => {
                return Err("Expected a content security policy");
            }
            "csp"
                if value.split(';').any(|policy| {
                    policy.split_whitespace().next().is_some_and(|name| {
                        name.eq_ignore_ascii_case("report-uri")
                            || name.eq_ignore_ascii_case("report-to")
                    })
                }) =>
            {
                return Err("CSP reporting is not supported");
            }
            "csp" | "domain" | "from" | "redirect" | "rewrite" | "redirect-rule"
            | "removeparam" => {}
            _ if option.contains('=') || matches!(key, "~domain" | "~from" | "~csp") => {
                return Err("Unsupported option value or negation");
            }
            _ => {}
        }
    }
    Ok(())
}

fn builtin_redirect(resource: &str) -> bool {
    let name = match resource.rsplit_once(':') {
        Some((name, priority)) if priority.parse::<i32>().is_ok() => name,
        _ => resource,
    };
    matches!(
        name,
        "noop.js"
            | "noopjs"
            | "abp-resource:blank-js"
            | "noop.txt"
            | "nooptext"
            | "noop.html"
            | "noopframe"
            | "noop.css"
            | "empty"
            | "1x1.gif"
            | "1x1-transparent.gif"
    )
}
