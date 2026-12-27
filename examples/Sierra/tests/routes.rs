use crate::route::Difficulty;
use crate::trails::{featured_trail, walking_time};
use crate::units::{Kilometers, Meters};

#[test]
fn alpine_loop() {
    assert_eq!(featured_trail().name, "Alpine Loop");
}

#[test]
fn cover() {
    assert_eq!(featured_trail().cover, "alpine.webp");
}

#[test]
fn elevation() {
    assert_eq!(featured_trail().elevation.0, 420);
}

#[test]
fn distance() {
    assert_eq!(featured_trail().distance.0, 8.4);
}

#[test]
fn difficulty() {
    assert_eq!(featured_trail().difficulty, Difficulty::Moderate);
}

#[test]
fn estimate() {
    assert_eq!(walking_time(&featured_trail()), 190);
}

fn minutes(km: f32, meters: u32) -> u32 {
    let mut route = featured_trail();
    route.distance = Kilometers(km);
    route.elevation = Meters(meters);
    walking_time(&route)
}

#[test]
fn no_movement() {
    assert_eq!(minutes(0., 0), 0);
}

#[test]
fn flat_ground() {
    assert_eq!(minutes(5., 0), 60);
}

#[test]
fn climb() {
    assert_eq!(minutes(0., 470), 100);
}

#[test]
fn steeper_is_slower() {
    assert!(minutes(4., 300) > minutes(4., 100));
}

#[test]
fn rounds_down() {
    assert_eq!(minutes(1.01, 0), 12);
}

#[test]
fn rounds_up() {
    assert_eq!(minutes(1.06, 0), 13);
}
