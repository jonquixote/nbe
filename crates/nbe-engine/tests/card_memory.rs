//! What the graphics card holds for this process, as the loader of a dropped
//! clip asks before it adds one (SPEC v0.4.46 row 36). Alone in its file: the
//! number is the whole process's.

#[test]
fn the_card_says_what_it_holds_and_what_it_should() {
    let instance = wgpu::Instance::default();
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("an adapter: this fails loudly, never skips");
    let (device, _queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("a device");
    let (before, most) = nbe_decode::zerocopy::memory(&device).expect("Metal says");
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 4096,
            height: 4096,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let (after, _) = nbe_decode::zerocopy::memory(&device).expect("Metal says");
    assert!(after >= before + 64 * 1024 * 1024, "{before} then {after}");
    assert!(most > after, "{most} at most, {after} in use");
    drop(texture);
}
