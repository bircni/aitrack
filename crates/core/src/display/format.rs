//! Numbers as people read them: fixed decimals, en-US thousands and the K/M/B token scale.

/// Rounded from the exact binary value, an exact tie going away from zero.
#[must_use]
pub fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return x.to_string();
    }
    let exact = format!("{:.1100}", x.abs());
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let frac = format!("{frac:0<width$}", width = digits + 1);
    let mut kept = format!("{int}{}", &frac[..digits]).into_bytes();
    if frac.as_bytes()[digits] >= b'5' {
        increment(&mut kept);
    }
    let sign = if x < 0.0 { "-" } else { "" };
    with_point(sign, &kept, digits)
}

/// Two decimals and grouped thousands. Rounds the shortest decimal rather than the binary value, half
/// away from zero, so $1.005 reads $1.01.
#[must_use]
pub fn en_us_2dp(x: f64) -> String {
    if x == 0.0 {
        return "0.00".to_owned();
    }
    let (digits, point) = shortest_digits(x.abs());
    let (int, frac) = match usize::try_from(point) {
        Ok(point) if point >= digits.len() => (format!("{digits}{}", "0".repeat(point - digits.len())), String::new()),
        Ok(point) => (digits[..point].to_owned(), digits[point..].to_owned()),
        Err(_) => ("0".to_owned(), format!("{}{digits}", "0".repeat(point.unsigned_abs() as usize))),
    };
    let frac = format!("{frac}000");
    let mut kept = format!("{int}{}", &frac[..2]).into_bytes();
    if frac.as_bytes()[2] >= b'5' {
        increment(&mut kept);
    }
    let kept = format!("{:0>3}", String::from_utf8_lossy(&kept));
    let (int, cents) = kept.split_at(kept.len() - 2);
    let int = int.trim_start_matches('0');
    let sign = if x < 0.0 { "-" } else { "" };
    format!("{sign}{}.{cents}", group_thousands(if int.is_empty() { "0" } else { int }))
}

/// The significant digits of `x` and the position of the decimal point relative to them.
fn shortest_digits(x: f64) -> (String, i32) {
    let mut buffer = ryu::Buffer::new();
    let text = buffer.format_finite(x);
    let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let trimmed = all.trim_start_matches('0');
    let leading_zeros = count(&all) - count(trimmed);
    let point = count(int) + exponent_value(exponent) - leading_zeros;
    (trimmed.trim_end_matches('0').to_owned(), point)
}

/// The length of one of ryu's at most 17-digit strings.
fn count(digits: &str) -> i32 {
    digits.bytes().fold(0, |n, _| n + 1)
}

/// ryu's exponent: an optional minus and decimal digits.
fn exponent_value(text: &str) -> i32 {
    let (sign, digits) = text.strip_prefix('-').map_or((1, text), |digits| (-1, digits));
    sign * digits.bytes().fold(0, |n, b| n * 10 + i32::from(b.wrapping_sub(b'0')))
}

/// Adds one to a decimal digit string, growing it on a carry out of the top digit.
fn increment(digits: &mut Vec<u8>) {
    for digit in digits.iter_mut().rev() {
        if *digit == b'9' {
            *digit = b'0';
        } else {
            *digit += 1;
            return;
        }
    }
    digits.insert(0, b'1');
}

fn with_point(sign: &str, digits: &[u8], decimals: usize) -> String {
    let text = String::from_utf8_lossy(digits).into_owned();
    let padded = if text.len() <= decimals { format!("{}{text}", "0".repeat(decimals + 1 - text.len())) } else { text };
    let (int, frac) = padded.split_at(padded.len() - decimals);
    if decimals == 0 { format!("{sign}{int}") } else { format!("{sign}{int}.{frac}") }
}

/// `1234567` as `1,234,567`.
#[must_use]
pub fn group_thousands(int: &str) -> String {
    let mut out = String::with_capacity(int.len() + int.len() / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Whether rounding at `divisor` lands on 1000, past what the unit holds: 999 999 is "1.0M", not "1000.0K".
fn rounds_past_unit(n: f64, divisor: f64) -> bool {
    to_fixed(n / divisor, 1).parse::<f64>().is_ok_and(|x| x >= 1000.0)
}

/// Tokens on the K/M/B scale.
#[must_use]
pub fn fmt(n: f64) -> String {
    if n >= 1e9 || rounds_past_unit(n, 1e6) {
        format!("{}B", to_fixed(n / 1e9, 2))
    } else if n >= 1e6 || rounds_past_unit(n, 1e3) {
        format!("{}M", to_fixed(n / 1e6, 1))
    } else if n >= 1e3 {
        format!("{}K", to_fixed(n / 1e3, 1))
    } else {
        n.to_string()
    }
}

/// A token count on the K/M/B scale.
#[expect(clippy::cast_precision_loss, reason = "counts and millisecond times stay far below 2^53")]
#[must_use]
pub fn fmt_count(n: u64) -> String {
    fmt(n as f64)
}

/// A USD amount; missing or non-positive shows as an em dash.
#[must_use]
pub fn fmt_usd(n: Option<f64>) -> String {
    match n {
        Some(n) if n > 0.0 => fmt_usd_cost(n),
        _ => "—".to_owned(),
    }
}

/// A USD amount known to exist; zero shows as $0.00.
#[must_use]
pub fn fmt_usd_cost(n: f64) -> String {
    if n > 0.0 && n < 0.01 { "<$0.01".to_owned() } else { format!("${}", en_us_2dp(n)) }
}

/// Pads to `width` UTF-16 units.
#[must_use]
pub fn pad(value: &str, width: usize, left: bool) -> String {
    let len = value.encode_utf16().count();
    if len >= width {
        return value.to_owned();
    }
    let padding = " ".repeat(width - len);
    if left { format!("{value}{padding}") } else { format!("{padding}{value}") }
}

/// The footnote naming models left out of a cost, or `None` when every model was priced.
#[must_use]
pub fn unpriced_footnote(models: &[String]) -> Option<String> {
    (!models.is_empty()).then(|| format!("Unpriced models: {}", models.join(", ")))
}
