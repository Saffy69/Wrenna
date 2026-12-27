mod pace;

pub struct Route {
    pub name: &'static str,
    pub km: f64,
    climb: u32,
}

impl Route {
    pub fn new(name: &'static str, km: f64, climb: u32) -> Self {
        Self { name, km, climb }
    }

    pub fn duration(&self) -> u32 {
        pace::estimate(self.km, self.climb)
    }
}
