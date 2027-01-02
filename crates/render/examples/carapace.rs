//! GPU material acceptance checks and a gallery rendered by the actual quad
//! shader: `cargo run -p nus-render --example carapace -- /tmp/nus-carapace`.
//! Compare the same pigments at two widths, in dark and light colorways.

use std::{path::PathBuf, sync::Arc};

use nus_render::{
    text::bundled, theme::hex, CarapaceLook, FontSystem, Gpu, Instance, Rect, Scene, Style,
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};

const SIZE: (u32, u32) = (320, 180);
const FRAME: Rect = Rect::new(8.0, 8.0, 304.0, 164.0);

fn pixels(gpu: &mut Gpu, look: CarapaceLook, clip: Option<Rect>) -> Vec<u8> {
    let mut scene = Scene::new();
    scene.layer(clip);
    scene.push(Instance::carapace(FRAME, look));
    scene.finish();
    gpu.snapshot_alpha(SIZE, &scene, [0.0; 4])
}

fn alpha(pixels: &[u8], x: u32, y: u32) -> u8 {
    pixels[((y * SIZE.0 + x) * 4 + 3) as usize]
}

fn verify(gpu: &mut Gpu) {
    // The preview uses a different fragment path but shares the live optical
    // inputs. Check both lenses, including movement, and their scissor.
    for material in [1, 2, 5, 7, 8, 9] {
        let mut inspect = |grid, paper, mercury_phase| {
            let look = CarapaceLook {
                material,
                width: 4.0,
                radius: 10.0,
                mercury_phase,
                mercury_ripple: 0.8,
                glass_fluting: 0.8,
                ..Default::default()
            };
            let mut scene = Scene::new();
            scene.layer(Some(Rect::new(8.0, 8.0, 220.0, 150.0)));
            scene.push(Instance::frame_inspector(FRAME, look, grid, paper));
            scene.finish();
            let rgba = gpu.snapshot_alpha(SIZE, &scene, [0.0; 4]);
            assert_eq!(alpha(&rgba, 160, 90), 255);
            assert_eq!(alpha(&rgba, 230, 90), 0);
            rgba
        };
        let surface = inspect(false, false, 0.0);
        assert!(surface != inspect(true, false, 0.0));
        assert!(surface != inspect(false, true, 0.0));
        assert_eq!(surface != inspect(false, false, 0.25), material == 8);
    }
    for material in [1, 2, 5, 7, 8, 9] {
        for width in [1.0, 2.0, 6.0, 12.0] {
            for radius in [0.0, 1.0, 16.0] {
                let look = CarapaceLook {
                    material,
                    width,
                    radius,
                    ..Default::default()
                };
                let rest = pixels(gpu, look, None);
                let mut still_other_phase = Instance::carapace(FRAME, look);
                // Bypass the constructor's still guard to verify the shader's
                // own zero-energy contract as well.
                still_other_phase.phase = 0.73;
                let mut scene = Scene::new();
                scene.push(still_other_phase);
                scene.finish();
                let other = gpu.snapshot_alpha(SIZE, &scene, [0.0; 4]);
                assert_eq!(
                    rest, other,
                    "still changed with phase: material {material}, width {width}, radius {radius}"
                );
                assert_eq!(
                    alpha(&rest, 160, 90),
                    0,
                    "material {material} reached the content"
                );
                assert_eq!(
                    alpha(&rest, 0, 0),
                    0,
                    "material {material} escaped its rect"
                );
                assert!(
                    rest.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
                    "material {material} disappeared at width {width}"
                );
            }
        }
        let look = CarapaceLook {
            material,
            width: 12.0,
            radius: 16.0,
            ..Default::default()
        };
        let a = pixels(
            gpu,
            CarapaceLook {
                phase: 0.15,
                energy: 1.0,
                ..look
            },
            None,
        );
        let b = pixels(
            gpu,
            CarapaceLook {
                phase: 0.60,
                energy: 1.0,
                ..look
            },
            None,
        );
        assert_ne!(a, b, "material {material} did not respond to activity");
        let progress_a = pixels(
            gpu,
            CarapaceLook {
                progress: Some(0.4),
                phase: 0.15,
                energy: 1.0,
                ..look
            },
            None,
        );
        let progress_b = pixels(
            gpu,
            CarapaceLook {
                progress: Some(0.4),
                phase: 0.60,
                energy: 1.0,
                ..look
            },
            None,
        );
        assert_eq!(
            progress_a, progress_b,
            "determinate progress followed the clock: material {material}"
        );
        let progress_c = pixels(
            gpu,
            CarapaceLook {
                progress: Some(0.8),
                phase: 0.15,
                energy: 1.0,
                ..look
            },
            None,
        );
        assert_ne!(
            progress_a, progress_c,
            "material {material} did not reflect real progress"
        );
        let band = pixels(gpu, CarapaceLook { band: true, ..look }, None);
        assert_eq!(
            alpha(&band, 12, 90),
            0,
            "material {material} band painted a side"
        );
        assert_eq!(
            alpha(&band, 160, 168),
            0,
            "material {material} band painted its bottom"
        );
        let clipped = pixels(gpu, look, Some(Rect::new(0.0, 0.0, 160.0, 180.0)));
        assert!(
            (0..SIZE.1).all(|y| (160..SIZE.0).all(|x| alpha(&clipped, x, y) == 0)),
            "material {material} escaped its layer clip"
        );
        if matches!(material, 5 | 9) {
            let corners = pixels(gpu, look, None);
            assert_eq!(alpha(&corners, 160, 13), 0, "open corner span was filled");
            assert_eq!(
                alpha(&corners, 13, 90),
                0,
                "open corner side span was filled"
            );
        }
        // Only glass reads the second pigment.
        let changed = pixels(
            gpu,
            CarapaceLook {
                secondary: hex(0xdd1356),
                ..look
            },
            None,
        );
        assert_eq!(
            pixels(gpu, look, None) != changed,
            material == 7,
            "secondary pigment mismatch for material {material}"
        );
    }
    let glass = CarapaceLook {
        material: 7,
        width: 12.0,
        ..Default::default()
    };
    let smooth = pixels(gpu, glass, None);
    let shallow = pixels(
        gpu,
        CarapaceLook {
            glass_fluting: 0.5,
            ..glass
        },
        None,
    );
    let deep = pixels(
        gpu,
        CarapaceLook {
            glass_fluting: 1.0,
            ..glass
        },
        None,
    );
    assert!(smooth != shallow && shallow != deep && smooth != deep);
    for sample in [&smooth, &shallow, &deep] {
        assert!(
            (1..255).contains(&alpha(sample, 160, 13)),
            "glass obscured its background"
        );
    }
    // Every face, finish and cut uses the actual hardware pipeline.
    let mut variants = Vec::new();
    for glass_finish in 0..3 {
        for glass_cut in 0..4 {
            for glass_reverse in [false, true] {
                let sample = pixels(
                    gpu,
                    CarapaceLook {
                        glass_finish,
                        glass_cut,
                        glass_reverse,
                        glass_fluting: 0.8,
                        ..glass
                    },
                    None,
                );
                assert!(!variants.contains(&sample), "duplicate cut, face or finish");
                variants.push(sample);
            }
        }
    }
    let mercury = |mercury_phase| CarapaceLook {
        material: 8,
        mercury_phase,
        ..glass
    };
    let start = pixels(gpu, mercury(0.0), None);
    let moving = pixels(gpu, mercury(0.25), None);
    assert_ne!(start, moving);
    assert!(start
        .iter()
        .skip(3)
        .step_by(4)
        .eq(moving.iter().skip(3).step_by(4)));
    assert_eq!(start, pixels(gpu, mercury(1.0), None));
    let mut screens = Vec::new();
    for dither_pattern in 0..3 {
        let look = CarapaceLook {
            material: 1,
            width: 12.0,
            dither_pattern,
            signal: hex(0xffffff),
            secondary: hex(0x000000),
            ..Default::default()
        };
        let screen = pixels(gpu, look, None);
        assert!(
            !screens.contains(&screen),
            "duplicate dither pattern {dither_pattern}"
        );
        let large = pixels(
            gpu,
            CarapaceLook {
                dither_size: 3.0,
                ..look
            },
            None,
        );
        assert_ne!(
            screen, large,
            "cell size had no effect on pattern {dither_pattern}"
        );
        for width in [1.0, 2.0, 12.0] {
            let strip = pixels(gpu, CarapaceLook { width, ..look }, None);
            let count = (24..296).filter(|&x| alpha(&strip, x, 8) > 0).count();
            assert!(
                (1..272).contains(&count),
                "pattern {dither_pattern} needs pigment and holes at {width} px"
            );
        }
        screens.push(screen);
        for dither_fade in 0..4 {
            let look = CarapaceLook {
                dither_fade,
                dither_spread: 14.0,
                width: 4.0,
                dither_density: 0.76,
                ..look
            };
            let img = pixels(gpu, look, None);
            let line = |d: u32| (24..296).filter(|&x| alpha(&img, x, 8 + d) > 127).count();
            match dither_fade {
                0 => assert!(line(8) > line(1) + 60 && line(8) > line(16) + 60),
                1 => assert!(line(16) > line(1) + 60),
                2 => assert!(line(1) > line(16) + 60),
                _ => assert!(line(0).abs_diff(line(3)) < 50 && line(4) == 0),
            }
        }
        for dither_size in [1.0, 2.0] {
            for width in [1, 2] {
                verify_outward_fade(
                    gpu,
                    CarapaceLook {
                        width: width as f32,
                        dither_size,
                        dither_density: 0.8,
                        dither_spread: 18.0,
                        ..look
                    },
                );
            }
        }
        let mut previous = 0;
        for dither_density in [0.05, 0.25, 0.50, 0.75, 0.95] {
            let samples = pixels(
                gpu,
                CarapaceLook {
                    dither_density,
                    ..look
                },
                None,
            );
            let count = samples
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 128)
                .count();
            assert!(
                count > previous,
                "density did not increase coverage on pattern {dither_pattern}"
            );
            previous = count;
        }
    }
    println!(
        "GPU checks passed: six materials plus Plain in gallery; widths 1/2/6/12; radii 0/1/16; still/activity; determinate progress independent of clock; content bounds; top bands; open spans; pigment routing; dither screens, holes, cell size, density, outward taper and thin edges; glass transmission and fluting; layer clips."
    );
}

fn verify_outward_fade(gpu: &mut Gpu, look: CarapaceLook) {
    // Compare against an unfaded frame with the same total extent. From
    // the desktop inward we expect an 18 px fade, then 1–2 full-density
    // pixels at the body, then no pigment at all.
    let extent = (look.dither_spread + look.width) as u32;
    let uniform = pixels(
        gpu,
        CarapaceLook {
            width: extent as f32,
            dither_spread: 0.0,
            ..look
        },
        None,
    );
    let fade = pixels(gpu, look, None);
    let band = pixels(gpu, CarapaceLook { band: true, ..look }, None);
    for x in 32..288 {
        assert!((8..8 + extent).all(|y| alpha(&fade, x, y) == alpha(&band, x, y)));
    }
    assert!((8 + extent..SIZE.1).all(|y| (0..SIZE.0).all(|x| alpha(&band, x, y) == 0)));

    // Sample each straight edge away from the rounded corners. The top
    // strip check above also proves that Band has the same direction.
    for side in 0..4 {
        let span = if side < 2 { 32..288 } else { 32..148 };
        let at = |img: &[u8], along, depth| match side {
            0 => alpha(img, along, 8 + depth),
            1 => alpha(img, along, 171 - depth),
            2 => alpha(img, 8 + depth, along),
            _ => alpha(img, 311 - depth, along),
        };
        for i in span.clone() {
            assert_eq!(at(&fade, i, extent), 0, "dither escaped into the body");
            assert!(
                (0..extent).all(|d| matches!(at(&fade, i, d), 0 | 255)),
                "straight-edge dither must vary coverage, not opacity"
            );
            for d in 18..extent {
                assert_eq!(at(&fade, i, d), at(&uniform, i, d), "core lost pigment");
            }
        }
        let thirds = [0, 6, 12].map(|start| {
            let count: usize = (start..start + 6)
                .map(|d| span.clone().filter(|&i| at(&fade, i, d) > 127).count())
                .sum();
            count as f32 / (span.len() * 6) as f32
        });
        let core =
            span.clone().filter(|&i| at(&fade, i, 18) > 127).count() as f32 / span.len() as f32;
        assert!(
            thirds[0] > 0.0 && thirds[0] < thirds[1] && thirds[1] < thirds[2] && thirds[2] < core,
            "fade must thin toward the desktop on side {side}: {thirds:?}, core {core}"
        );
        for (actual, expected) in thirds.into_iter().zip([2.0 / 15.0, 0.4, 2.0 / 3.0]) {
            assert!(
                (actual - expected).abs() < 0.10,
                "density mismatch on side {side}: {thirds:?}"
            );
        }
    }
    if look.dither_pattern != 2 {
        for dither_density in [0.05, 0.95] {
            let edge = pixels(
                gpu,
                CarapaceLook {
                    dither_density,
                    ..look
                },
                None,
            );
            for d in 18..extent {
                for y in [8 + d, 171 - d] {
                    let lit = (32..288).filter(|&x| alpha(&edge, x, y) > 127).count();
                    assert!(
                        (1..256).contains(&lit),
                        "solid or empty core row at {dither_density}"
                    );
                }
                for x in [8 + d, 311 - d] {
                    let lit = (32..148).filter(|&y| alpha(&edge, x, y) > 127).count();
                    assert!(
                        (1..116).contains(&lit),
                        "solid or empty core column at {dither_density}"
                    );
                }
            }
        }
    }
}

fn gallery(gpu: &mut Gpu, dir: &std::path::Path) {
    let mut scene = Scene::new();
    let mut fonts = FontSystem::new();
    let label = Style {
        font: fonts.load_bytes(bundled::PLEX_MONO_MEDIUM, 0).unwrap(),
        px: 18.0,
        color: hex(0xf2f4f8),
        tracking: 0.0,
    };
    let heading = Style {
        font: fonts.load_bytes(bundled::NEWSREADER_ITALIC, 0).unwrap(),
        px: 42.0,
        ..label
    };
    let rows = [
        ("Plain", 0, 0),
        ("Open Corners", 5, 0),
        ("Enamel", 2, 0),
        ("Dither", 1, 0),
        ("Glass", 7, 0),
        ("Glass · Fluted", 7, 1),
        ("Halftone", 1, 1),
        ("Dither · Mist", 1, 2),
        ("Mercury", 8, 0),
        ("Clasp", 9, 0),
    ];
    let size = (1452, 100 + rows.len() as u32 * 106);
    let split = 834.0;
    scene.rect(Rect::new(0.0, 0.0, split, size.1 as f32), hex(0x09090b));
    scene.rect(
        Rect::new(split, 0.0, size.0 as f32 - split, size.1 as f32),
        hex(0xf7f4ec),
    );
    fonts.draw(&mut scene, heading, 30.0, 58.0, "frames");
    for (row, (name, _, _)) in rows.iter().enumerate() {
        let y = 83.0 + row as f32 * 106.0;
        if row == 5 {
            scene.rect(Rect::new(30.0, y, size.0 as f32 - 60.0, 1.0), hex(0x777777));
        }
        fonts.draw(&mut scene, label, 30.0, y + 60.0, name);
    }
    for column in 0..4 {
        let dark = column < 2;
        let x = 230.0 + column as f32 * 309.0;
        let signal = hex(if dark { 0x7197ff } else { 0x92274f });
        let secondary = hex(if dark { 0xffcd87 } else { 0xc79848 });
        let width = if column % 2 == 0 { 2.0 } else { 10.0 };
        let caption = Style {
            color: hex(if dark { 0xdedee3 } else { 0x282224 }),
            ..label
        };
        fonts.draw(&mut scene, caption, x, 55.0, &format!("{width} px"));
        for (i, color) in [signal, secondary].iter().enumerate() {
            scene.rect(
                Rect::new(x + 237.0 + i as f32 * 21.0, 39.0, 21.0, 21.0),
                *color,
            );
        }
        for (row, &(_, material, variant)) in rows.iter().enumerate() {
            let frame = Rect::new(x, 96.0 + row as f32 * 106.0, 279.0, 80.0);
            let radius = 13.0;
            scene.push(if material == 0 {
                Instance::stroke(frame, radius, width, signal, None, 0.0)
            } else {
                Instance::carapace(
                    frame,
                    CarapaceLook {
                        material,
                        radius,
                        width,
                        signal,
                        secondary,
                        dither_pattern: variant,
                        dither_spread: 12.0,
                        glass_fluting: variant as f32,
                        dither_size: if width > 2.0 { 2.0 } else { 1.0 },
                        ..Default::default()
                    },
                )
            });
        }
    }
    for (x, y, w, h, data) in fonts.uploads.drain(..) {
        gpu.upload_glyph(x, y, w, h, &data);
    }
    scene.finish();
    let rgba = gpu.snapshot(size, &scene, [0.0; 4]);
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("carapace-gallery.png");
    std::fs::write(&path, nus_render::icon::png(&rgba, size.0, size.1)).unwrap();
    println!("Gallery: {}", path.display());

    // Magnify the actual GPU readback by repeating pixels. Scaling the
    // stroke or cell before rendering would sample a different screen.
    let mut detail = Scene::new();
    let size = (1380, 724);
    let ground = hex(0x09090b);
    fonts.draw(&mut detail, heading, 30.0, 58.0, "dither");
    fonts.draw(
        &mut detail,
        label,
        210.0,
        53.0,
        "3×     2 px core    /    18 px outward spread    /    80% density",
    );
    for (column, pitch) in [1.0, 2.0].into_iter().enumerate() {
        let left = 210.0 + column as f32 * 600.0;
        fonts.draw(
            &mut detail,
            label,
            left,
            110.0,
            &format!("{pitch} px cells"),
        );
        for (row, name) in ["Ordered", "Halftone", "Mist"].iter().enumerate() {
            let top = 140.0 + row as f32 * 194.0;
            if column == 0 {
                fonts.draw(&mut detail, label, 30.0, top + 90.0, name);
            }
            let mut sample = Scene::new();
            sample.push(Instance::carapace(
                Rect::new(0.0, 0.0, 180.0, 56.0),
                CarapaceLook {
                    material: 1,
                    radius: 22.0,
                    width: 2.0,
                    signal: hex(0x7197ff),
                    dither_size: pitch,
                    dither_density: 0.8,
                    dither_spread: 18.0,
                    dither_pattern: row as u32,
                    ..Default::default()
                },
            ));
            sample.finish();
            let rgb = gpu.snapshot((180, 56), &sample, ground);
            for (i, pixel) in rgb.as_chunks::<4>().0.iter().enumerate() {
                let x = left + (i % 180) as f32 * 3.0;
                let y = top + (i / 180) as f32 * 3.0;
                detail.rect(
                    Rect::new(x, y, 3.0, 3.0),
                    pixel.map(|b| f32::from(b) / 255.0),
                );
            }
        }
    }
    for (x, y, w, h, data) in fonts.uploads.drain(..) {
        gpu.upload_glyph(x, y, w, h, &data);
    }
    detail.finish();
    let rgba = gpu.snapshot(size, &detail, ground);
    let path = dir.join("dither-detail.png");
    std::fs::write(&path, nus_render::icon::png(&rgba, size.0, size.1)).unwrap();
    println!("Dither at 3×: {}", path.display());
}

struct Harness(PathBuf);

impl ApplicationHandler for Harness {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(Window::default_attributes().with_visible(false))
                .unwrap(),
        );
        let (mut gpu, _target) = Gpu::new(window).unwrap();
        verify(&mut gpu);
        gallery(&mut gpu, &self.0);
        event_loop.exit();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

fn main() {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/nus-carapace"));
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder
            .with_activation_policy(ActivationPolicy::Prohibited)
            .with_activate_ignoring_other_apps(false)
            .with_default_menu(false);
    }
    builder.build().unwrap().run_app(&mut Harness(dir)).unwrap();
}
