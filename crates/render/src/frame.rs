//! Device-wide optics, created only when a material first appears.
//! UI quads never bind these textures or execute the frame fragment shader.

use std::io::Read;
use wgpu::{util::DeviceExt, TextureFormat, TextureViewDimension};

pub(super) const SOURCE: &str = concat!(
    include_str!("quad.wgsl"),
    include_str!("frame.wgsl"),
    include_str!("frame_optics.wgsl")
);

pub(super) struct Frames {
    pub sdr: wgpu::RenderPipeline,
    pub hdr: wgpu::RenderPipeline,
    pub bind: wgpu::BindGroup,
}

fn unpack(bytes: &[u8], size: usize) -> Vec<u8> {
    let mut data = vec![0; size];
    flate2::read::ZlibDecoder::new(bytes)
        .read_exact(&mut data)
        .expect("embedded frame texture");
    data
}

impl Frames {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame"),
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            ty,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
        };
        let texture = |view_dimension, sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame"),
            entries: &[
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(2, texture(TextureViewDimension::D2Array, float)),
                entry(3, texture(TextureViewDimension::D2, float)),
                entry(
                    4,
                    texture(TextureViewDimension::D2, wgpu::TextureSampleType::Uint),
                ),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 32,
        });
        let pipeline = |format| {
            crate::gpu::quad_pipeline(
                device,
                &layout,
                &shader,
                "fs_frame",
                format,
                wgpu::BlendState::ALPHA_BLENDING,
            )
        };
        let image = |label, width, height, layers, format, data: &[u8]| {
            device
                .create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: layers,
                        },
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        mip_level_count: 1,
                        sample_count: 1,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    data,
                )
                .create_view(&Default::default())
        };
        let reflections = image(
            "reflection maps",
            784,
            784,
            4,
            TextureFormat::Rgba8Unorm,
            &unpack(
                include_bytes!("../../../assets/frame/reflections.bin"),
                784 * 784 * 4 * 4,
            ),
        );
        let flutes = image(
            "glass relief",
            256,
            1024,
            1,
            TextureFormat::Rgba16Float,
            &unpack(
                include_bytes!("../../../assets/frame/flutes.bin"),
                256 * 1024 * 8,
            ),
        );
        let mist = image(
            "mist ranks",
            64,
            64,
            1,
            TextureFormat::R16Uint,
            include_bytes!("../../../assets/frame/mist.bin"),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&reflections),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&flutes),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&mist),
                },
            ],
        });
        Self {
            sdr: pipeline(format),
            hdr: pipeline(TextureFormat::Rgba16Float),
            bind,
        }
    }
}
