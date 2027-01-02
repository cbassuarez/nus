# Frame optics

These are local material samples from the NUS Frame Optics study. The
window and the inspector share them. They contain no desktop capture.
The renderer uploads them once, on first use of an optical material.
The shader maps them around the current window and applies its live colors,
lighting, geometry and motion.

| File | Layout | Use |
| --- | --- | --- |
| reflections.bin | zlib, four 784 × 784 RGBA8 layers | Blender studio ring responses for Enamel, Glass, Mercury and Clasp, in that order. Pixels outside the sampled annulus are cleared. |
| flutes.bin | zlib, 256 × 1024 RGBA16Float, little endian | One repeat of each cut in four 256-row sections, Reed, Channel, Twist and Prism. Height and derivatives describe the same relief used in the Blender study. The sampler wraps horizontally. |
| mist.bin | 64 × 64 R16Uint, little endian, uncompressed | A periodic threshold tile with one occurrence of each rank from 0 to 4095. |

The packing and binding code is in `crates/render/src/frame.rs`. To inspect
the renderer and check the alpha channel, run
`cargo run --locked -p nus-render --example carapace -- /tmp/nus-carapace`
on a machine with a window server and a supported GPU.
