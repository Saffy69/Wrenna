/// Estimate a walk in minutes at 5 km/h, adding 1 hour per 600 m of ascent.
pub fn estimate(km: f64, climb: u32) -> u32 {
    (km * 12.0 + f64::from(climb) / 10.0).ceil() as u32
}

#[test]
fn accounts_for_distance_and_climb() {
    assert_eq!(estimate(5.0, 0), 60);
    assert_eq!(estimate(5.0, 600), 120);
    assert_eq!(estimate(8.4, 420), 143);
}
