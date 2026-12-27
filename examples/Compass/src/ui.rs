use crate::core::Route;

pub fn describe(route: &Route) -> String {
    let time = route.duration();
    format!(
        "{} · {:.1} km · {} h {:02} min",
        route.name,
        route.km,
        time / 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_single_digit_minutes() {
        let route = Route::new("Hill", 5.0, 30);
        assert_eq!(describe(&route), "Hill · 5.0 km · 1 h 03 min");
    }
}
