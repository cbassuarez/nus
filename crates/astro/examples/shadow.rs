//! Solar eclipse of April 8, 2024. All positions come from the nus Home sky model.
use nus_astro::{next_solar_eclipse, sky_at, solar_eclipse_at, Observer};

const APRIL_8: f64 = 1_712_534_400_000.;
const STOPS: &[(&str, f64, f64)] = &[
    ("El Paso", 31.76, -106.49),
    ("Austin", 30.27, -97.74),
    ("Waco", 31.55, -97.15),
    ("Dallas", 32.7767, -96.797),
    ("Houston", 29.76, -95.37),
];

fn utc(ms: f64) -> String {
    let t = (ms / 1000.).round() as u32 % 86400;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

fn samples(site: &Observer, center: f64) {
    // Sky coordinates relative to the Sun. Up is toward the local zenith.
    for minutes in [-70, -35, 0, 35, 70] {
        let ms = center + f64::from(minutes) * 60_000.;
        let sky = sky_at(ms, site);
        let (sun, moon) = (sky.sun, sky.moon);
        let eclipse = solar_eclipse_at(&sky);
        let da = moon.az - sun.az;
        let x = moon.alt.cos() * da.sin();
        let y = sun.alt.cos() * moon.alt.sin() - sun.alt.sin() * moon.alt.cos() * da.cos();
        let scale = eclipse.separation / (x.hypot(y) * sky.sun_radius);
        println!(
            "{},{},{},{},{}",
            utc(ms),
            x * scale,
            y * scale,
            sky.moon_radius / sky.sun_radius,
            eclipse.obscuration
        );
    }
}

fn main() {
    let select = std::env::args().nth(1);
    if select.is_none() {
        println!("\n  Solar eclipse   /   08 Apr 2024\n");
        println!("  Location    Max UTC     Covered   Totality\n");
    }
    for &(city, lat, lon) in STOPS {
        let site = Observer::new(lat, lon);
        let e = next_solar_eclipse(APRIL_8, &site, 1.).unwrap();
        if let Some(name) = &select {
            if name == city {
                samples(&site, e.max_ms);
                return;
            }
            continue;
        }
        let duration = match e.central_seconds() {
            Some(seconds) => {
                let s = seconds.round() as u32;
                format!("{}m {:02}s", s / 60, s % 60)
            }
            None => "  —".into(),
        };
        println!(
            "  {city:12}{}    {:5.1}%    {duration}",
            utc(e.max_ms),
            e.obscuration * 100.
        );
    }
    if select.is_some() {
        eprintln!("Choose El Paso, Austin, Waco, Dallas, or Houston.");
        std::process::exit(2);
    }
    println!("\n  Approximate times from nus-astro.\n");
}
