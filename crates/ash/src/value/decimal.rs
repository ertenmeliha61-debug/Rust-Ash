//! Decimal arithmetic with the default context of Elixir's `Decimal`, the one of IEEE decimal128:
//! 34 significant digits, rounding half up.
//!
//! There are no infinite decimals and no negative zero. The exponent of results is not limited.

use super::{Value, display};
use bigdecimal::num_bigint::{BigInt, Sign};
use bigdecimal::{BigDecimal, Zero};

/// The significant digits of a result, and the most digits that input can have.
const PRECISION: i64 = 34;
/// The largest exponent of input, positive or negative.
const MAX_EXPONENT: i64 = 6_144;
/// The digits that are kept to round a sum correctly.
const WORKING_DIGITS: i64 = PRECISION + 2;

/// A signed coefficient, and the power of ten that it is multiplied with.
struct Parts {
    coefficient: BigInt,
    exponent: i64,
}
impl Parts {
    fn of(value: &BigDecimal) -> Self {
        let (coefficient, scale) = value.as_bigint_and_exponent();
        Parts { coefficient, exponent: -scale }
    }
    /// The exponent of the first digit.
    fn magnitude(&self) -> i64 {
        self.exponent + digit_count(&self.coefficient) - 1
    }
    /// The coefficient for a smaller exponent, or a greater one. Digits that do not fit are cut off,
    /// and the second result tells whether one of them was not zero.
    fn at_exponent(&self, exponent: i64) -> (BigInt, bool) {
        let shift = self.exponent - exponent;
        if shift >= 0 {
            return (&self.coefficient * power_of_ten(shift), false);
        }
        if -shift >= digit_count(&self.coefficient) {
            return (BigInt::zero(), !self.coefficient.is_zero());
        }
        let divisor = power_of_ten(-shift);
        (&self.coefficient / &divisor, !(&self.coefficient % &divisor).is_zero())
    }
}
fn power_of_ten(exponent: i64) -> BigInt {
    BigInt::from(10).pow(exponent as u32)
}
fn digit_count(coefficient: &BigInt) -> i64 {
    if coefficient.is_zero() { 1 } else { BigDecimal::new(coefficient.clone(), 0).digits() as i64 }
}
fn signum(value: &BigInt) -> i8 {
    match value.sign() {
        Sign::Minus => -1,
        Sign::NoSign => 0,
        Sign::Plus => 1,
    }
}

/// Rounds to 34 significant digits when there are more.
fn rounded(coefficient: BigInt, exponent: i64) -> BigDecimal {
    let excess = digit_count(&coefficient) - PRECISION;
    if excess <= 0 {
        return BigDecimal::new(coefficient, -exponent);
    }
    let kept = coefficient / power_of_ten(excess - 1);
    let last = &kept % 10;
    let mut result = &kept / 10;
    if last >= BigInt::from(5) {
        result += 1;
    } else if last <= BigInt::from(-5) {
        result -= 1;
    }
    let mut exponent = exponent + excess;
    if digit_count(&result) > PRECISION {
        result /= 10;
        exponent += 1;
    }
    BigDecimal::new(result, -exponent)
}
/// Rounds to 34 significant digits when there are more.
pub fn round_to_context(value: BigDecimal) -> BigDecimal {
    let Parts { coefficient, exponent } = Parts::of(&value);
    rounded(coefficient, exponent)
}

pub fn add(left: &BigDecimal, right: &BigDecimal) -> BigDecimal {
    let (left, right) = (Parts::of(left), Parts::of(right));
    let lowest = left.exponent.min(right.exponent);
    let (left_zero, right_zero) = (left.coefficient.is_zero(), right.coefficient.is_zero());
    let (greater, lesser) = match (left_zero, right_zero) {
        (true, true) => return BigDecimal::new(BigInt::zero(), -lowest),
        (true, false) => (right, left),
        (false, true) => (left, right),
        _ if left.magnitude() >= right.magnitude() => (left, right),
        _ => (right, left),
    };
    let distance = if lesser.coefficient.is_zero() {
        greater.exponent - lesser.exponent
    } else {
        greater.magnitude() - lesser.magnitude()
    };
    if distance <= WORKING_DIGITS {
        return rounded(greater.at_exponent(lowest).0 + lesser.at_exponent(lowest).0, lowest);
    }
    // The lesser number can only affect how the sum is rounded. Adding all digits could take
    // billions of them.
    let base = greater.exponent.min(greater.magnitude() - WORKING_DIGITS + 1);
    let (rest, inexact) = lesser.at_exponent(base);
    let mut sum = greater.at_exponent(base).0 + rest;
    if inexact && signum(&sum) != signum(&lesser.coefficient) {
        sum -= signum(&sum);
    }
    rounded(sum, base)
}
pub fn subtract(left: &BigDecimal, right: &BigDecimal) -> BigDecimal {
    add(left, &-right)
}
pub fn multiply(left: &BigDecimal, right: &BigDecimal) -> BigDecimal {
    let (left, right) = (Parts::of(left), Parts::of(right));
    rounded(left.coefficient * right.coefficient, left.exponent + right.exponent)
}
/// `None` when dividing by zero. Exact quotients have no more trailing zeros than necessary.
pub fn divide(left: &BigDecimal, right: &BigDecimal) -> Option<BigDecimal> {
    let (left, right) = (Parts::of(left), Parts::of(right));
    if right.coefficient.is_zero() {
        return None;
    }
    let exponent = left.exponent - right.exponent;
    if left.coefficient.is_zero() {
        return Some(BigDecimal::new(BigInt::zero(), -exponent));
    }
    // Enough digits for the quotient to have at least one more than the precision.
    let shift = PRECISION + 1 + digit_count(&right.coefficient) - digit_count(&left.coefficient);
    let (dividend, divisor) = if shift >= 0 {
        (left.coefficient * power_of_ten(shift), right.coefficient)
    } else {
        (left.coefficient, right.coefficient * power_of_ten(-shift))
    };
    let mut quotient = &dividend / &divisor;
    let mut exponent = exponent - shift;
    if &quotient * &divisor == dividend {
        // Remove the zeros that the shift added, but not the ones that were there.
        let ten = BigInt::from(10);
        for _ in 0..shift {
            if !(&quotient % &ten).is_zero() {
                break;
            }
            quotient /= &ten;
            exponent += 1;
        }
    }
    Some(rounded(quotient, exponent))
}

/// `Decimal.parse/1`, for input that is completely a finite number of at most 34 significant digits,
/// with an exponent of at most 6144. Zeros at the start do not count, nor do the ones at the end of
/// an integer.
pub fn parse(input: &str) -> Option<BigDecimal> {
    parse_up_to(input, PRECISION as usize, MAX_EXPONENT)
}
/// Reads what [`to_string`] has written, which can have more digits than input. The time that it
/// takes to convert a number grows with the square of its length, so the limit is the one of
/// PostgreSQL.
pub(crate) fn parse_stored(input: &str) -> Option<BigDecimal> {
    parse_up_to(input, 131_072 + 16_383, i64::from(i32::MAX))
}
fn parse_up_to(input: &str, max_digits: usize, max_exponent: i64) -> Option<BigDecimal> {
    let (negative, rest) = match input.as_bytes().first()? {
        b'-' => (true, &input[1..]),
        b'+' => (false, &input[1..]),
        _ => (false, input),
    };
    let (mantissa, exponent) = match rest.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (rest, None),
    };
    let (int, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && fraction.is_empty() {
        return None;
    }
    if !int.bytes().chain(fraction.bytes()).all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let exponent = match exponent {
        Some(text) => parse_exponent(text)?,
        None => 0,
    };
    let all;
    let (mut digits, mut exponent) = if fraction.is_empty() {
        (int, exponent)
    } else {
        all = format!("{int}{fraction}");
        (&*all, exponent.checked_sub(fraction.len() as i64)?)
    };
    if digits.trim_start_matches('0').len() > max_digits && fraction.is_empty() {
        let significant = digits.trim_end_matches('0');
        exponent = exponent.checked_add((digits.len() - significant.len()) as i64)?;
        digits = significant;
    }
    digits = digits.trim_start_matches('0');
    if digits.len() > max_digits || exponent.abs() > max_exponent {
        return None;
    }
    let mut coefficient = BigInt::parse_bytes(digits.as_bytes(), 10).unwrap_or_default();
    if negative {
        coefficient = -coefficient;
    }
    Some(BigDecimal::new(coefficient, -exponent))
}
/// Digits with an optional sign. Numbers that are too large for any limit are `None`, too.
fn parse_exponent(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: i64 = match digits.trim_start_matches('0') {
        "" => 0,
        digits => digits.parse().ok()?,
    };
    Some(if text.starts_with('-') { -value } else { value })
}

/// `Decimal.from_float/1`: goes through the shortest text that represents the float.
pub fn from_float(value: f64) -> Option<BigDecimal> {
    if !value.is_finite() {
        return None;
    }
    // `1.0e22` has a single digit.
    parse_stored(&display::shortest_float(value).replace(".0e", "e"))
}

/// The value as a decimal, for integers, floats and decimals.
pub fn from_number(value: &Value) -> Option<BigDecimal> {
    match value {
        Value::Int(i) => Some(BigDecimal::from(*i)),
        Value::Float(f) => from_float(*f),
        Value::Decimal(d) => Some((**d).clone()),
        _ => None,
    }
}

/// `Decimal.to_string/1`: scientific notation is used for very large and very small numbers.
pub fn to_string(value: &BigDecimal) -> String {
    let (coefficient, scale) = value.as_bigint_and_exponent();
    let digits = coefficient.magnitude().to_string();
    let adjusted = digits.len() as i64 - 1 - scale;
    if scale == 0 || (scale > 0 && adjusted >= -6) {
        return without_exponent(&coefficient, scale);
    }
    let sign = if coefficient.sign() == Sign::Minus { "-" } else { "" };
    let mantissa = match digits.split_at(1) {
        (first, "") => first.to_owned(),
        (first, rest) => format!("{first}.{rest}"),
    };
    format!("{sign}{mantissa}E{adjusted:+}")
}
/// `Decimal.to_string/2` with `:normal`: all digits, without an exponent. This is how decimals are
/// written as JSON. Numbers with more digits than input can have still get an exponent.
pub fn to_plain_string(value: &BigDecimal) -> String {
    let (coefficient, scale) = value.as_bigint_and_exponent();
    if scale.abs() > MAX_EXPONENT {
        to_string(value)
    } else {
        without_exponent(&coefficient, scale)
    }
}
fn without_exponent(coefficient: &BigInt, scale: i64) -> String {
    let digits = coefficient.magnitude().to_string();
    let sign = if coefficient.sign() == Sign::Minus { "-" } else { "" };
    if scale <= 0 {
        return format!("{sign}{digits}{}", "0".repeat(-scale as usize));
    }
    let scale = scale as usize;
    let padded = format!("{digits:0>width$}", width = scale + 1);
    let (int, fraction) = padded.split_at(padded.len() - scale);
    format!("{sign}{int}.{fraction}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(input: &str) -> BigDecimal {
        parse_stored(input).unwrap()
    }
    fn div(left: &str, right: &str) -> String {
        to_string(&divide(&d(left), &d(right)).unwrap())
    }

    #[test]
    fn parsing_and_printing() {
        for text in ["0", "-1.50", "0.000001", "123456789.123", "1E+3", "1.5E-8", "0.00"] {
            assert_eq!(to_string(&parse(text).unwrap()), text);
        }
        assert_eq!(to_string(&d("1e3")), "1E+3");
        assert_eq!(to_string(&d(".5")), "0.5");
        assert_eq!(to_string(&d("5.")), "5");
        assert_eq!(to_string(&from_float(0.1).unwrap()), "0.1");
        assert_eq!(to_string(&from_float(100_000.0).unwrap()), "1E+5");
        assert_eq!(to_string(&from_float(12_345.0).unwrap()), "12345.0");
        for invalid in ["", "-", ".", "1e", "1.5x", "NaN", "Infinity", " 1", "1_000", "+-1"] {
            assert_eq!(parse(invalid), None, "{invalid}");
        }
        assert_eq!(to_plain_string(&d("-1.5E+3")), "-1500");
        assert_eq!(to_plain_string(&d("1.5E-8")), "0.000000015");
        assert_eq!(to_plain_string(&d("1E+999999999")), "1E+999999999");
    }

    #[test]
    fn division_uses_34_digits() {
        assert_eq!(div("1", "3"), "0.3333333333333333333333333333333333");
        assert_eq!(div("2", "3"), "0.6666666666666666666666666666666667");
        assert_eq!(div("-2", "3"), "-0.6666666666666666666666666666666667");
        assert_eq!(div("1", "4"), "0.25");
        assert_eq!(div("6", "2"), "3");
        assert_eq!(div("100", "10"), "10");
        assert_eq!(div("1.0", "4"), "0.25");
        assert_eq!(divide(&d("1"), &d("0")), None);
    }

    #[test]
    fn results_are_rounded_half_up() {
        let long = d("1.0000000000000000000000000000000005");
        assert_eq!(to_string(&add(&long, &d("0"))), "1.000000000000000000000000000000001");
        assert_eq!(to_string(&multiply(&d("1.5"), &d("2.00"))), "3.000");
        assert_eq!(to_string(&subtract(&d("1.5"), &d("2"))), "-0.5");
        let nines = d(&"9".repeat(35));
        assert_eq!(add(&nines, &d("0")), d("1e35"));
    }

    #[test]
    fn numbers_of_very_different_sizes() {
        let sum = |left: &str, right: &str| to_string(&add(&d(left), &d(right)));
        let one = "1.000000000000000000000000000000000";
        assert_eq!(sum("1e2147483647", "1"), format!("{one}E+2147483647"));
        assert_eq!(sum("1", "1e-2147483647"), one);
        assert_eq!(add(&d("1"), &d("0e-2147483647")), d("1"));
        assert_eq!(add(&d("0"), &d("1e2147483647")), d("1e2147483647"));
        // A tie is decided by the smaller number, however small it is.
        let tie = "1.0000000000000000000000000000000005";
        for tiny in ["1e-35", "1e-36", "1e-50", "1e-100000000"] {
            assert_eq!(sum(tie, tiny), "1.000000000000000000000000000000001", "{tiny}");
            assert_eq!(sum(tie, &format!("-{tiny}")), one, "{tiny}");
        }
        assert_eq!(add(&d("1e35"), &d("-1e-40")), d("1e35"));
    }

    #[test]
    fn small_differences_do_not_change_the_result() {
        // The shortcut has to give the same result as adding all digits.
        let nines = format!("{}.5", "9".repeat(34));
        let numbers = ["1e34", "-1e37", &nines, "5e-1", "-4e-3", "1e-3", "-1e-9"];
        for (left, right) in numbers.iter().flat_map(|l| numbers.map(|r| (d(l), d(r)))) {
            assert_eq!(add(&left, &right), round_to_context(&left + &right), "{left} + {right}");
        }
    }

    #[test]
    fn input_has_a_maximum_length() {
        let digits = |count: usize| "9".repeat(count);
        assert!(parse(&digits(34)).is_some());
        assert_eq!(parse(&digits(35)), None);
        assert_eq!(parse(&format!("0.{}{}", "0".repeat(50), digits(35))), None);
        assert!(parse(&format!("0.{}{}", "0".repeat(50), digits(34))).is_some());
        assert_eq!(to_string(&parse(&format!("12{}", "0".repeat(40))).unwrap()), "1.2E+41");
        assert!(parse("1e6144").is_some() && parse("1e-6144").is_some());
        assert_eq!(parse("1e6145"), None);
        assert_eq!(parse("1e99999999999999999999"), None);
        assert_eq!(parse_stored(&digits(10_000_000)), None);
        assert!(parse_stored(&digits(1000)).is_some());
    }
}
