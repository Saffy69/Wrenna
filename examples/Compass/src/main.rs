mod core;
mod ui;

use core::Route;

fn main() {
    let routes = [
        Route::new("River walk", 2.4, 20),
        Route::new("Alpine loop", 8.4, 420),
        Route::new("Summit ridge", 12.5, 910),
    ];

    // How far could you go in a morning?
    let minutes = 180;
    for route in routes {
        if route.duration() <= minutes {
            println!("{}", ui::describe(&route));
        }
    }
}
