//! ShareX/Stohs filename and subfolder token expansion with path-traversal hardening.

use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Datelike, Local, Timelike};

use crate::config::FileExistAction;
use crate::{CoreError, CoreResult};

/// Context for expanding filename and subfolder patterns.
#[derive(Debug, Clone)]
pub struct NameContext {
    pub now: DateTime<Local>,
    pub window_title: Option<String>,
    pub process_name: Option<String>,
    pub image_width: u32,
    pub image_height: u32,
    pub auto_increment: u64,
    pub user_name: String,
    pub machine_name: String,
    pub max_title_length: usize,
    pub max_name_length: usize,
}

impl Default for NameContext {
    fn default() -> Self {
        Self {
            now: Local::now(),
            window_title: None,
            process_name: None,
            image_width: 0,
            image_height: 0,
            auto_increment: 0,
            user_name: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_else(|_| "user".to_string()),
            machine_name: std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "localhost".to_string()),
            max_title_length: 50,
            max_name_length: 100,
        }
    }
}

const ALPHANUMERIC: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE56: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz";
const HEX_LOWER: &[u8] = b"0123456789abcdef";
const HEX_UPPER: &[u8] = b"0123456789ABCDEF";
const DIGITS: &[u8] = b"0123456789";

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Expand legacy screen-pixel tokens, including negative virtual-screen coordinates.
pub fn format_pixel_info(pattern: &str, [r, g, b]: [u8; 3], x: i32, y: i32) -> String {
    let tokens = [
        "r255", "g255", "b255", "rhex", "ghex", "bhex", "hex", "r1", "g1", "b1", "c100", "m100",
        "y100", "k100", "name", "r", "g", "b", "x", "y", "n",
    ];
    let mut result = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some((plain, tail)) = rest.split_once('$') {
        result.push_str(plain);
        let Some((token, original)) = tokens.iter().find_map(|token| {
            let original = tail.get(..token.len())?;
            original
                .eq_ignore_ascii_case(token)
                .then_some((*token, original))
        }) else {
            result.push('$');
            rest = tail;
            continue;
        };
        rest = &tail[token.len()..];
        let channel = match token.as_bytes()[0] {
            b'r' => r,
            b'g' => g,
            _ => b,
        };
        let max = r.max(g).max(b);
        let cmyk = |channel| {
            if max == 0 {
                "0".into()
            } else {
                ((f64::from(max - channel) * 10000.0 / f64::from(max)).round() / 100.0).to_string()
            }
        };
        let value = match token {
            "r" | "g" | "b" | "r255" | "g255" | "b255" => channel.to_string(),
            "rhex" | "ghex" | "bhex" if matches!(original, "rHEX" | "gHEX" | "bHEX") => {
                format!("{channel:02X}")
            }
            "rhex" | "ghex" | "bhex" => format!("{channel:02x}"),
            "hex" if original == "HEX" => format!("{r:02X}{g:02X}{b:02X}"),
            "hex" => format!("{r:02x}{g:02x}{b:02x}"),
            "r1" | "g1" | "b1" => {
                let mut precision = 3;
                if let Some((digits, remaining)) =
                    rest.strip_prefix('{').and_then(|args| args.split_once('}'))
                {
                    precision = digits.trim().parse::<i32>().unwrap_or(0).clamp(0, 15);
                    rest = remaining;
                }
                let scale = 10_f64.powi(precision);
                ((f64::from(channel) / 255.0 * scale).round() / scale).to_string()
            }
            "c100" => cmyk(r),
            "m100" => cmyk(g),
            "y100" => cmyk(b),
            "k100" => ((f64::from(255 - max) * 10000.0 / 255.0).round() / 100.0).to_string(),
            "x" => x.to_string(),
            "y" => y.to_string(),
            "n" => "\r\n".into(),
            "name" => closest_color_name([r, g, b]),
            _ => unreachable!("unknown validated pixel token"),
        };
        result.push_str(&value);
    }
    result.push_str(rest);
    result
}

fn closest_color_name([r, g, b]: [u8; 3]) -> String {
    let closest = crate::named_colors::NAMED_COLORS
        .iter()
        .min_by_key(|(_, [cr, cg, cb])| {
            u16::from(cr.abs_diff(r)) + u16::from(cg.abs_diff(g)) + u16::from(cb.abs_diff(b))
        })
        .map_or("Black", |(name, _)| *name);
    let mut display = String::with_capacity(closest.len());
    for (index, c) in closest.char_indices() {
        if index != 0 && c.is_ascii_uppercase() {
            display.push(' ');
            display.push(c.to_ascii_lowercase());
        } else {
            display.push(c);
        }
    }
    display
}

/// Expand a filename pattern (single path segment, never allowing directory separators).
pub fn format_file_name(pattern: &str, ctx: &mut NameContext) -> String {
    let expanded = expand_tokens(pattern, ctx);
    normalize_stem(&expanded, ctx)
}

fn normalize_stem(name: &str, ctx: &NameContext) -> String {
    let sanitized = sanitize_file_component(name);
    let clamped = truncate_chars(&sanitized, ctx.max_name_length);
    let safe = neutralize_reserved_name(clamped);
    if safe.is_empty() {
        format!("stohs_{}", ctx.now.format("%Y%m%d_%H%M%S"))
    } else {
        safe
    }
}

/// Expand a relative subfolder pattern (e.g. `%y-%mo` or `%y/%mo`) into safe relative components.
pub fn format_subfolder_components(pattern: &str, ctx: &mut NameContext) -> Vec<String> {
    let expanded = expand_tokens(pattern, ctx);
    let mut parts = Vec::new();
    for raw_seg in expanded.split(['/', '\\']) {
        let trimmed = raw_seg.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            continue;
        }
        // Reject Windows drive letters like "C:" inside subfolder segments
        let seg_no_drive = trimmed.trim_end_matches(':');
        let sanitized = sanitize_file_component(seg_no_drive);
        let safe = neutralize_reserved_name(&sanitized);
        if !safe.is_empty() {
            parts.push(safe);
        }
    }
    parts
}

/// Build an output path strictly confined inside `screenshots_root` and apply `FileExistAction`.
pub fn resolve_safe_output_path(
    screenshots_root: &Path,
    subfolder_pattern: &str,
    file_name_pattern: &str,
    extension: &str,
    exist_action: FileExistAction,
    ctx: &mut NameContext,
) -> CoreResult<PathBuf> {
    let stem = format_file_name(file_name_pattern, ctx);
    resolve_output_path_for_stem(
        screenshots_root,
        subfolder_pattern,
        &stem,
        extension,
        exist_action,
        ctx,
    )
}

pub fn resolve_output_path_for_stem(
    screenshots_root: &Path,
    subfolder_pattern: &str,
    stem: &str,
    extension: &str,
    exist_action: FileExistAction,
    ctx: &mut NameContext,
) -> CoreResult<PathBuf> {
    let mut dir = screenshots_root.to_path_buf();
    for seg in format_subfolder_components(subfolder_pattern, ctx) {
        dir.push(seg);
    }

    let base_stem = normalize_stem(stem, ctx);
    let ext = sanitize_file_component(extension)
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let ext = if ext.is_empty() {
        "png".to_string()
    } else {
        ext
    };

    let make_candidate = |suffix: Option<u32>| -> PathBuf {
        let stem = match suffix {
            Some(n) => format!("{base_stem} ({n})"),
            None => base_stem.clone(),
        };
        dir.join(format!("{stem}.{ext}"))
    };

    let primary = make_candidate(None);
    verify_confined_relative(&primary, screenshots_root)?;

    if !primary.exists() {
        return Ok(primary);
    }

    match exist_action {
        FileExistAction::Overwrite => Ok(primary),
        FileExistAction::Cancel => Err(CoreError::FileAlreadyExists(primary.display().to_string())),
        FileExistAction::UniqueName | FileExistAction::Ask => {
            for idx in 1..=10_000 {
                let candidate = make_candidate(Some(idx));
                verify_confined_relative(&candidate, screenshots_root)?;
                if !candidate.exists() {
                    return Ok(candidate);
                }
            }
            Err(CoreError::UnsafePath(
                "exhausted unique filename attempts".to_string(),
            ))
        }
    }
}

fn verify_confined_relative(candidate: &Path, root: &Path) -> CoreResult<()> {
    let rel = candidate.strip_prefix(root).map_err(|_| {
        CoreError::UnsafePath(format!(
            "output '{}' escapes root '{}'",
            candidate.display(),
            root.display()
        ))
    })?;

    for comp in rel.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(CoreError::UnsafePath(format!(
                "non-normal path component in '{}'",
                candidate.display()
            )));
        }
    }
    Ok(())
}

/// Sanitize a single filename component against traversal, control bytes, and Windows-illegal chars.
pub fn sanitize_file_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_control()
            || matches!(
                ch,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'
            )
        {
            out.push('_');
        } else {
            out.push(ch);
        }
    }

    // Collapse traversal markers and strip trailing dots/spaces (Windows ignores trailing dots/spaces).
    let trimmed = out.trim().trim_end_matches(['.', ' ']);
    if trimmed == "." || trimmed == ".." {
        return "_".to_string();
    }
    trimmed.replace("..", "__")
}

fn neutralize_reserved_name(name: &str) -> String {
    let stem = name.split('.').next().unwrap_or(name);
    if WINDOWS_RESERVED
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        format!("_{name}")
    } else {
        name.to_string()
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> &str {
    if max_chars == 0 {
        return s;
    }
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

fn sanitize_context_input(raw: &str, max_len: usize) -> String {
    let replaced = raw.trim().replace(' ', "_");
    let clean = sanitize_file_component(&replaced);
    truncate_chars(&clean, max_len).to_string()
}

fn expand_tokens(pattern: &str, ctx: &mut NameContext) -> String {
    if pattern.is_empty() {
        return String::new();
    }

    let mut out = pattern.to_string();

    if let Some(title) = ctx.window_title.as_deref() {
        let safe = sanitize_context_input(title, ctx.max_title_length);
        out = out.replace("%t", &safe);
    }
    if let Some(proc_name) = ctx.process_name.as_deref() {
        let safe = sanitize_context_input(proc_name, 0);
        out = out.replace("%pn", &safe);
    }

    let w_str = if ctx.image_width > 0 {
        ctx.image_width.to_string()
    } else {
        String::new()
    };
    let h_str = if ctx.image_height > 0 {
        ctx.image_height.to_string()
    } else {
        String::new()
    };
    out = out.replace("%width", &w_str).replace("%height", &h_str);

    let dt = ctx.now;
    let month_idx = dt.month0() as usize;
    let month_name = MONTHS.get(month_idx).copied().unwrap_or("January");
    let weekday_idx = dt.weekday().num_days_from_monday() as usize;
    let weekday_name = WEEKDAYS.get(weekday_idx).copied().unwrap_or("Monday");

    let use_12h = out.contains("%pm");
    let hour_val = if use_12h {
        let h = dt.hour() % 12;
        if h == 0 { 12 } else { h }
    } else {
        dt.hour()
    };

    out = out
        .replace("%mon2", month_name)
        .replace("%mon", month_name)
        .replace("%yy", &format!("{:02}", dt.year().rem_euclid(100)))
        .replace("%y", &dt.year().to_string())
        .replace("%mo", &format!("{:02}", dt.month()))
        .replace("%d", &format!("{:02}", dt.day()))
        .replace("%h", &format!("{hour_val:02}"))
        .replace("%mi", &format!("{:02}", dt.minute()))
        .replace("%s", &format!("{:02}", dt.second()))
        .replace("%ms", &format!("{:03}", dt.timestamp_subsec_millis()))
        .replace("%wy", &format!("{:02}", dt.iso_week().week()))
        .replace("%w2", weekday_name)
        .replace("%w", weekday_name)
        .replace("%pm", if dt.hour() >= 12 { "PM" } else { "AM" })
        .replace("%unix", &dt.timestamp().to_string())
        .replace("%un", &sanitize_file_component(&ctx.user_name))
        .replace("%cn", &sanitize_file_component(&ctx.machine_name));

    if out.contains("%i") {
        ctx.auto_increment = ctx.auto_increment.saturating_add(1);
        let inc = ctx.auto_increment;
        out = replace_token_with_width(&out, "%ia", |pad| {
            pad_zeroes(to_base(inc, 36).to_ascii_lowercase(), pad)
        });
        out = replace_token_with_width(&out, "%iA", |pad| {
            pad_zeroes(to_base(inc, 36).to_ascii_uppercase(), pad)
        });
        out = replace_token_with_width(&out, "%ix", |pad| format!("{inc:0pad$x}"));
        out = replace_token_with_width(&out, "%iX", |pad| format!("{inc:0pad$X}"));
        out = replace_token_with_width(&out, "%i", |pad| format!("{inc:0pad$}"));
        out = out
            .replace("%ia", &to_base(inc, 36).to_ascii_lowercase())
            .replace("%iA", &to_base(inc, 36).to_ascii_uppercase())
            .replace("%ix", &format!("{inc:x}"))
            .replace("%iX", &format!("{inc:X}"))
            .replace("%i", &inc.to_string());
    }

    out = replace_token_with_width(&out, "%rna", |n| {
        random_from_charset(BASE56, n.clamp(1, 64))
    });
    out = replace_token_with_width(&out, "%rn", |n| random_from_charset(DIGITS, n.clamp(1, 64)));
    out = replace_token_with_width(&out, "%ra", |n| {
        random_from_charset(ALPHANUMERIC, n.clamp(1, 64))
    });
    out = replace_token_with_width(&out, "%rx", |n| {
        random_from_charset(HEX_LOWER, n.clamp(1, 64))
    });
    out = replace_token_with_width(&out, "%rX", |n| {
        random_from_charset(HEX_UPPER, n.clamp(1, 64))
    });

    out = replace_each(&out, "%rna", || random_from_charset(BASE56, 1));
    out = replace_each(&out, "%rn", || random_from_charset(DIGITS, 1));
    out = replace_each(&out, "%ra", || random_from_charset(ALPHANUMERIC, 1));
    out = replace_each(&out, "%rx", || random_from_charset(HEX_LOWER, 1));
    out = replace_each(&out, "%rX", || random_from_charset(HEX_UPPER, 1));
    out = replace_each(&out, "%guid", || random_uuid_v4(false));
    out = replace_each(&out, "%GUID", || random_uuid_v4(true));

    out
}

fn replace_token_with_width(
    input: &str,
    prefix: &str,
    mut make_val: impl FnMut(usize) -> String,
) -> String {
    let needle = format!("{prefix}{{");
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(&needle) {
        out.push_str(&rest[..pos]);
        let after_brace = &rest[pos + needle.len()..];
        if let Some(close) = after_brace.find('}')
            && let Ok(width) = after_brace[..close].trim().parse::<usize>()
        {
            out.push_str(&make_val(width));
            rest = &after_brace[close + 1..];
            continue;
        }
        out.push_str(&needle);
        rest = after_brace;
    }
    out.push_str(rest);
    out
}

fn replace_each(input: &str, token: &str, mut make_val: impl FnMut() -> String) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(token) {
        out.push_str(&rest[..pos]);
        out.push_str(&make_val());
        rest = &rest[pos + token.len()..];
    }
    out.push_str(rest);
    out
}

fn pad_zeroes(s: String, width: usize) -> String {
    if s.len() >= width {
        s
    } else {
        format!("{}{s}", "0".repeat(width - s.len()))
    }
}

fn to_base(mut val: u64, base: u64) -> String {
    if val == 0 {
        return "0".to_string();
    }
    let mut chars = Vec::new();
    while val > 0 {
        let rem = (val % base) as usize;
        chars.push(ALPHANUMERIC[rem] as char);
        val /= base;
    }
    chars.into_iter().rev().collect()
}

fn random_from_charset(charset: &[u8], count: usize) -> String {
    let mut buf = vec![0u8; count];
    if getrandom::fill(&mut buf).is_err() {
        // Fallback only if OS entropy is unavailable in a restricted sandbox.
        for (idx, b) in buf.iter_mut().enumerate() {
            *b = ((idx as u8).wrapping_mul(73)).wrapping_add(19);
        }
    }
    buf.into_iter()
        .map(|b| charset[(b as usize) % charset.len()] as char)
        .collect()
}

fn random_uuid_v4(upper: bool) -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let hex = format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    );
    if upper { hex.to_ascii_uppercase() } else { hex }
}
