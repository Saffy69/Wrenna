use crate::route::{Difficulty, Trail};
use crate::units::{Kilometers, Meters};

/// A day hike in the Sierra Nevada.
pub fn featured_trail() -> Trail {
    Trail {
        name: "Alpine Loop",
        distance: Kilometers(8.4),
        elevation: Meters(420),
        difficulty: Difficulty::Moderate,
        cover: "alpine.webp",
    }
}

pub fn walking_time(trail: &Trail) -> u32 {
    let flat = trail.distance.0 * 12.0;
    let climb = trail.elevation.0 as f32 / 4.7;
    (flat + climb).round() as u32
}
