//! Which texture copies the card's D3D12 refuses: each case recorded alone
//! into a list of its own, and whether that list closes. A refused copy
//! leaves a list that does not close (0x80070057) and the game ends.
//! `cargo test -p victory-gpu --release --lib copyprobe -- --ignored --nocapture`

#[cfg(all(test, windows))]
mod tests {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    fn texture(device: &ID3D12Device, width: u32, levels: u16, format: DXGI_FORMAT) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: width,
            DepthOrArraySize: 1,
            MipLevels: levels,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..Default::default()
        };
        let mut out: Option<ID3D12Resource> = None;
        // SAFETY: plain texture creation.
        unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out).unwrap() };
        out.unwrap()
    }

    fn at(resource: &ID3D12Resource, sub: u32) -> D3D12_TEXTURE_COPY_LOCATION {
        D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer, the resource outlives the copy.
            pResource: unsafe { std::mem::transmute_copy(resource) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: sub },
        }
    }

    #[test]
    #[ignore = "a probe on the card: run it by name with --ignored --nocapture"]
    fn which_texture_copies_the_card_refuses() {
        // SAFETY: plain object creation on a device of our own.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            if D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).is_err() {
                eprintln!("no device");
                return;
            }
            let device = device.unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            // (destination width, levels, format, sub), (source ...), box extent or whole.
            type Side = (u32, u16, DXGI_FORMAT, u32);
            let cases: &[(&str, Side, Side, Option<u32>)] = &[
                ("BC7 srgb -> BC7 srgb, level 1 -> 0, 128", (128, 8, DXGI_FORMAT_BC7_UNORM_SRGB, 0), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 1), Some(128)),
                ("BC7 srgb -> BC7 unorm twin, 128", (128, 6, DXGI_FORMAT_BC7_UNORM, 0), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 1), Some(128)),
                ("BC7 srgb -> BC5 unorm twin, 128", (128, 6, DXGI_FORMAT_BC5_UNORM, 0), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 1), Some(128)),
                ("BC7 srgb -> BC5 unorm twin, 4x4 level", (128, 6, DXGI_FORMAT_BC5_UNORM, 5), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 6), Some(4)),
                ("BC3 -> BC7 (the placed_twins doc's case)", (128, 6, DXGI_FORMAT_BC7_UNORM, 0), (128, 8, DXGI_FORMAT_BC3_UNORM, 0), Some(128)),
                ("BC7 2x2 level -> 2x2 level, box 4", (128, 8, DXGI_FORMAT_BC7_UNORM_SRGB, 6), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 7), Some(4)),
                ("BC7 1x1 level -> 1x1 level, box 4", (128, 8, DXGI_FORMAT_BC7_UNORM_SRGB, 7), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 8), Some(4)),
                ("BC7 2x2 level -> 2x2 level, whole", (128, 8, DXGI_FORMAT_BC7_UNORM_SRGB, 6), (256, 9, DXGI_FORMAT_BC7_UNORM_SRGB, 7), None),
                ("BC3 1x1 level -> 1x1 level, box 4", (128, 8, DXGI_FORMAT_BC3_UNORM, 7), (256, 9, DXGI_FORMAT_BC3_UNORM, 8), Some(4)),
                ("RGBA32 uint -> BC7 (a bake), 32 blocks", (128, 1, DXGI_FORMAT_BC7_UNORM, 0), (32, 1, DXGI_FORMAT_R32G32B32A32_UINT, 0), Some(32)),
                ("RGBA8 unorm -> R32 float, 64", (64, 1, DXGI_FORMAT_R32_FLOAT, 0), (64, 1, DXGI_FORMAT_R8G8B8A8_UNORM, 0), Some(64)),
            ];
            for (name, d, s, extent) in cases {
                let dst = texture(&device, d.0, d.1, d.2);
                let src = texture(&device, s.0, s.1, s.2);
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                let (to, from) = (at(&dst, d.3), at(&src, s.3));
                let b = extent.map(|e| D3D12_BOX { left: 0, top: 0, front: 0, right: e, bottom: e, back: 1 });
                list.CopyTextureRegion(&to, 0, 0, 0, &from, b.as_ref().map(std::ptr::from_ref));
                let closed = list.Close();
                assert_eq!(closed.is_ok(), crate::resource::formats_copy(d.2.0 as u32, s.2.0 as u32), "{name}: formats_copy disagrees with the card");
                eprintln!("  {name:<44} {}", match &closed {
                    Ok(()) => "closes".to_string(),
                    Err(e) => format!("REFUSED ({e})"),
                });
                allocator.Reset().unwrap();
            }
        }
    }
}
