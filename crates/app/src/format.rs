//! Převod čísel a názvů na text.

/// Čas kola, třeba `2:18.035`.
pub fn lap_time(milliseconds: i32) -> String {
    let ms = milliseconds.max(0);
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// Rozdíl v sekundách se znaménkem. Nula po zaokrouhlení je bez znaménka.
pub fn signed_seconds(seconds: f32, decimals: usize) -> String {
    let number = format!("{:.decimals$}", seconds.abs());
    let sign = if number.bytes().all(|b| matches!(b, b'0' | b'.')) {
        ""
    } else if seconds > 0.0 {
        "+"
    } else {
        "\u{2212}"
    };
    format!("{sign}{number}")
}

/// Z názvu ve hře (`mercedes_amg_gt3`) udělá čitelný (`Mercedes AMG GT3`).
pub fn name(raw: &str) -> String {
    let words = raw.split('_').filter(|w| !w.is_empty()).map(|word| {
        let is_code = word.chars().any(|c| c.is_ascii_digit()) || matches!(word, "amg" | "bmw" | "ktm" | "amr" | "ii");
        let mut chars = word.chars();
        match chars.next() {
            Some(first) if !is_code => first.to_uppercase().chain(chars).collect(),
            _ => word.to_uppercase(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times_and_names() {
        assert_eq!(lap_time(138_035), "2:18.035");
        assert_eq!(lap_time(59_999), "0:59.999");
        assert_eq!(signed_seconds(0.0004, 3), "0.000");
        assert_eq!(signed_seconds(-0.25, 2), "\u{2212}0.25");
        assert_eq!(signed_seconds(1.5, 3), "+1.500");
        assert_eq!(name("mercedes_amg_gt3"), "Mercedes AMG GT3");
        assert_eq!(name("brands_hatch"), "Brands Hatch");
        assert_eq!(name("Spa"), "Spa");
    }
}
