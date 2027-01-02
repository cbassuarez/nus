//! One headless draw of the real quad shader. No window or installed fonts required.
use nus_render::{Instance, Rect, Scene};
use wgpu::util::DeviceExt;

// One wide glyph with two clear rows and an antialiased edge on either side.
const COVERAGE: [u8; 8] = [0, 0, 128, 255, 255, 128, 0, 0];
const CASES: [(f32, bool, bool); 4] = [
    (8.0, false, true), // resting or reduced motion
    (8.0, true, true),  // scrolling
    (8.0, true, false), // end
    (0.0, true, true),  // hard clip
];
const GROUND: wgpu::Color = wgpu::Color {
    r: 0.1,
    g: 0.2,
    b: 0.3,
    a: 0.4,
};

#[test]
#[ignore = "requires an IMMEDIATES-capable adapter, run with --ignored --nocapture"]
fn marquee_fades_ink_without_painting_the_translucent_ground() -> anyhow::Result<()> {
    let mut scene = Scene::new();
    for (row, (width, left, right)) in CASES.into_iter().enumerate() {
        let y = (row * 8) as f32;
        scene.clipped_label(Rect::new(8.0, y, 48.0, 8.0), width, left, right, |scene| {
            scene.push(Instance::glyph(
                -4.0,
                y,
                72.0,
                8.0,
                [0.0, 0.0, 1.0, 1.0],
                [1.0, 1.0, 1.0, 0.8],
            ));
        });
    }
    scene.finish();
    let pixels = pollster::block_on(render(&scene))?;
    let ground = &pixels[..4];
    assert_eq!(ground[3], 102);
    for (row, (width, left, right)) in CASES.into_iter().enumerate() {
        for (line, coverage) in COVERAGE.into_iter().enumerate() {
            let y = row * 8 + line;
            for x in 0..64 {
                let at = (y * 64 + x) * 4;
                let pixel = &pixels[at..at + 4];
                if coverage == 0 || !(8..56).contains(&x) {
                    assert_eq!(pixel, ground, "paint outside ink at ({x}, {y})");
                    continue;
                }
                // Measure from the label edges to each pixel centre.
                let centre = x as f32 + 0.5;
                let mut distance = width;
                if left {
                    distance = distance.min(centre - 8.0);
                }
                if right {
                    distance = distance.min(56.0 - centre);
                }
                let t = if width > 0.0 { distance / width } else { 1.0 };
                let fade = t * t * (3.0 - 2.0 * t);
                let ink = 0.8 * f32::from(coverage) / 255.0 * fade;
                // White ink source-over. Check alpha and RGB so a dark overlay
                // or multiplying the RGB a second time both fail.
                for (&actual, &base) in pixel.iter().zip(ground) {
                    let expected = f32::from(base) * (1.0 - ink) + 255.0 * ink;
                    assert!(
                        (f32::from(actual) - expected).abs() <= 2.0,
                        "({x}, {y}) expected {expected}, got {actual} in {pixel:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

async fn render(scene: &Scene) -> anyhow::Result<Vec<u8>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await?;
    eprintln!("marquee adapter: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_features: wgpu::Features::IMMEDIATES,
            required_limits: wgpu::Limits {
                max_immediate_size: 32,
                ..Default::default()
            },
            ..Default::default()
        })
        .await?;
    let shader = device.create_shader_module(wgpu::include_wgsl!("../src/quad.wgsl"));
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("marquee"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4,
                    4 => Uint32, 5 => Uint32, 6 => Float32, 7 => Uint32
                ],
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let target = wgpu::TextureDescriptor {
        label: Some("marquee target"),
        size: wgpu::Extent3d {
            width: 64,
            height: 32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    };
    let output = device.create_texture(&target);
    let atlas = device.create_texture_with_data(
        &queue,
        &wgpu::TextureDescriptor {
            label: Some("stripe glyph"),
            size: wgpu::Extent3d {
                width: 1,
                height: 8,
                depth_or_array_layers: 1,
            },
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            ..target
        },
        Default::default(),
        &COVERAGE,
    );
    let glyphs = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("glyph atlas"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &atlas.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(
                    &device.create_sampler(&Default::default()),
                ),
            },
        ],
    });
    // The quad shader also binds a storage array of polygon points.
    let points = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("unused points"),
        contents: &[0; 8],
        usage: wgpu::BufferUsages::STORAGE,
    });
    let polygons = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("points"),
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: points.as_entire_binding(),
        }],
    });
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("label instances"),
        contents: bytemuck::cast_slice(scene.instances()),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let view = output.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(GROUND),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_immediates(
            0,
            bytemuck::cast_slice(&[64.0_f32, 32.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]),
        );
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_bind_group(0, &glyphs, &[]);
        pass.set_bind_group(1, &polygons, &[]);
        for layer in scene.layers() {
            let clip = layer.clip.unwrap_or(Rect::new(0.0, 0.0, 64.0, 32.0));
            pass.set_scissor_rect(clip.x as u32, clip.y as u32, clip.w as u32, clip.h as u32);
            pass.draw(0..6, layer.range.start as u32..layer.range.end as u32);
        }
    }
    // Exactly one aligned 256-byte row per scan line.
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("marquee pixels"),
        size: 256 * 32,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(256),
                ..Default::default()
            },
        },
        output.size(),
    );
    queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let pixels = slice.get_mapped_range()?.to_vec();
    buffer.unmap();
    Ok(pixels)
}
