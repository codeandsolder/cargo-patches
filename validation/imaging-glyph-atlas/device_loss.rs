//! A device can die between the caller checking its health and encoding a frame.
//! The real renderer must report the failed mapping instead of panicking.

use imaging::{Painter, record::Scene};
use imaging_vello_hybrid::{Error, VelloHybridRenderer};
use kurbo::Rect;
use peniko::Color;
use std::sync::Arc;

#[test]
fn destroyed_device_returns_retained_render_error() -> Result<(), Box<dyn std::error::Error>> {
    let (device, queue) = pollster::block_on(async {
        let adapter = wgpu::Instance::default()
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await?;
        adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(Box::<dyn std::error::Error>::from)
    })?;
    // The host owns asynchronous error delivery. The render call must be
    // fallible even when the host has not received that notification yet.
    device.on_uncaptured_error(Arc::new(|_| {}));
    let mut renderer = VelloHybridRenderer::new(device.clone(), queue);
    let mut source = Scene::new();
    Painter::new(&mut source).fill_rect(Rect::new(1.0, 1.0, 31.0, 31.0), Color::BLACK);
    let scene = renderer.encode_scene(&source, 32, 32)?;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("device-loss regression target"),
        size: wgpu::Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    renderer.render_to_texture_view(&scene, &view, 32, 32)?;
    let _ = device.poll(wgpu::PollType::wait_indefinitely())?;
    device.destroy();
    let first = renderer
        .render_to_texture_view(&scene, &view, 32, 32)
        .err()
        .ok_or("destroyed renderer accepted a frame")?;
    assert!(
        matches!(first, Error::Render(_)),
        "unexpected rendering error: {first:?}"
    );
    let second = renderer
        .render_to_texture_view(&scene, &view, 32, 32)
        .err()
        .ok_or("retired renderer accepted another frame")?;
    assert_eq!(
        first.to_string(),
        second.to_string(),
        "the original rendering error is retained"
    );
    Ok(())
}
