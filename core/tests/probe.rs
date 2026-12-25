use rescue_core::source::probe_size;
#[test]
fn finds_exact_size_even_with_bad_spots() {
    for &secs in &[1u64, 7, 2047, 2048, 2049, 5000, 614400, 7_814_037_168, 15_628_053_168] {
        let bad = |s: u64| s % 4099 == 2048 || (s > 3000 && s < 3010);
        assert_eq!(probe_size(&|o| { let s = o / 512; s < secs && (secs < 4000 || !bad(s) || s == secs - 1) }, 512), secs * 512, "{}", secs);
    }
    assert_eq!(probe_size(&|_| false, 512), 0);
}
