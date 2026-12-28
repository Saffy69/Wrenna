# Sierra

A pocket trail guide for the Sierra Nevada.

## Trail guide

Open sierra.json in Wrenna to edit the route cards. The preview updates as you type. Use the arrows under the elevation chart to explore all three routes. Switch between Ivory and Charcoal to see the lake at sunrise and after dark.

## Walking time

The Rust example estimates walking time from distance and ascent. Run cargo run --quiet in the terminal to print the featured route. The two estimates in trails.rs use minutes per kilometer and meters of climb per minute.

Run cargo test --quiet to check the calculations. The Rust example uses only the standard library.

## Artwork

The two illustrations in assets are original Forge artwork. TrailMap.tsx and profile.ts show a web version of the chart. They are independent of the Rust program.
