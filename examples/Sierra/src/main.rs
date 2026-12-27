mod trails;

mod units {
    pub struct Kilometers(pub f32);
    pub struct Meters(pub u32);
}

mod route {
    use crate::units::{Kilometers, Meters};

    #[derive(Debug, PartialEq)]
    pub enum Difficulty {
        Moderate,
    }

    pub struct Trail {
        pub name: &'static str,
        pub distance: Kilometers,
        pub elevation: Meters,
        pub difficulty: Difficulty,
        pub cover: &'static str,
    }
}

fn main() {
    let trail = trails::featured_trail();
    let minutes = trails::walking_time(&trail);
    println!("{} · {:?} · {}", trail.name, trail.difficulty, trail.cover);
    println!(
        "{} km · {} m ascent · {}h {}m",
        trail.distance.0, trail.elevation.0, minutes / 60, minutes % 60
    );
}

#[cfg(test)]
#[path = "../tests/routes.rs"]
mod tests;
