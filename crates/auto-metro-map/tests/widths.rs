use auto_metro_map::label::text_width;

#[track_caller]
fn assert_width(text: &str, size: f64, expected: f64) {
    let actual = text_width(text, size);
    assert!((actual - expected).abs() < 1e-12, "{text:?} at {size}: expected {expected}, got {actual}");
}

#[test]
fn narrow_and_wide_letters_share_one_floor() {
    assert_width("i", 1., 0.5);
    assert_width("W", 1., 0.94);
    // The advances add to 1.22, above the row floor of 1.0. Flooring each letter would give 1.44.
    assert_width("iW", 1., 0.28 + 0.94);
    // With three i's the floor wins: 3 * 0.28 + 0.94 = 1.78 < 2.0.
    assert_width("iiiW", 1., 2.);
}

#[track_caller]
fn assert_contributions(cases: &[(&str, f64, f64)]) {
    for &(chars, floor, advance) in cases {
        for c in chars.chars() {
            // Three i's leave 1.50 - 0.84 = 0.66 em of room under the floor.
            // Two W's exceed their floor by 1.88 - 1.00 = 0.88 em, even enough for a joiner.
            assert_width(&format!("iii{c}"), 1., 1.50 + floor);
            assert_width(&format!("W{c}W"), 1., 1.88 + advance);
        }
    }
}

#[test]
fn marks_selectors_and_joiners_differ_at_their_boundaries() {
    assert_contributions(&[
        ("\u{02ff}", 0.5, 0.56),
        ("\u{0300}\u{0301}\u{036f}", 0., 0.),
        ("\u{0370}", 0.5, 0.7), // Greek capital heta
        ("\u{fdff}", 0.5, 0.56),
        ("\u{fe00}\u{fe0e}\u{fe0f}", 0., 0.),
        ("\u{fe10}", 0.5, 0.56),
        ("\u{200a}", 0.5, 0.56),
        ("\u{200b}\u{200c}\u{200d}", 0.5, 0.),
        ("\u{200e}", 0.5, 0.56),
    ]);
}

#[test]
fn fullwidth_forms_hangul_and_digits_keep_distinct_widths() {
    assert_contributions(&[
        ("\u{ff00}\u{ff61}", 0.5, 0.56),
        ("\u{ff01}０９Ａ\u{ff60}", 1., 1.),
        ("\u{10ff}\u{1200}", 0.5, 0.56),
        ("\u{1100}\u{11ff}", 1., 1.),
        ("\u{a95f}\u{a980}", 0.5, 0.56),
        ("\u{a960}\u{a97f}", 1., 1.),
        ("\u{abff}\u{e000}", 0.5, 0.56), // The next scalar after D7FF skips the surrogates.
        ("\u{ac00}역\u{d7a3}\u{d7ff}", 1., 1.),
        ("/", 0.5, 0.4),
        ("09٣", 0.5, 0.63),
        (":", 0.5, 0.28),
        ("A", 0.5, 0.7),
        ("mw", 0.5, 0.84),
        ("\u{1efff}", 0.5, 0.56),
        ("\u{1f000}🚇", 0.5, 1.),
    ]);
}

#[test]
fn reordering_preserves_width_and_doubling_size_doubles_it() {
    let size = 0.3;
    for row in ["iii\u{0301}7역\u{200d}０", "WmA\u{fe0f}９역i"] {
        let reversed: String = row.chars().rev().collect();
        let width = text_width(row, size);
        assert_width(&reversed, size, width);
        assert_width(row, 2. * size, 2. * width);
    }
}
