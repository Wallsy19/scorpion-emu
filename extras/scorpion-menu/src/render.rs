//! Dear ImGui's draw data onto victory's back buffer, recorded into the list it lends us.
//!
//! One root signature (the projection as 16 root constants, the font as a one-descriptor
//! table, a linear clamp sampler), one pipeline per back-buffer format, the font texture
//! uploaded once, and vertex/index buffers in upload memory, a ring of `RING` so a buffer is
//! never written while an earlier frame's list may still read it.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{s, Interface, PCSTR};

const RING: usize = 8;

const SHADER: &str = r#"
cbuffer P : register(b0) { float4x4 proj; };
struct VI { float2 pos : POSITION; float2 uv : TEXCOORD0; float4 col : COLOR0; };
struct PI { float4 pos : SV_POSITION; float4 col : COLOR0; float2 uv : TEXCOORD0; };
Texture2D tex : register(t0);
SamplerState smp : register(s0);
PI vs(VI i) { PI o; o.pos = mul(proj, float4(i.pos, 0, 1)); o.col = i.col; o.uv = i.uv; return o; }
float4 ps(PI i) : SV_TARGET { return i.col * tex.Sample(smp, i.uv); }
"#;

struct Buffers {
    vb: ID3D12Resource,
    ib: ID3D12Resource,
    vb_size: usize,
    ib_size: usize,
}

pub struct Renderer {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    vs: ID3DBlob,
    ps: ID3DBlob,
    pso: Option<(DXGI_FORMAT, ID3D12PipelineState)>,
    srv_heap: ID3D12DescriptorHeap,
    rtv_heap: ID3D12DescriptorHeap,
    font: Option<ID3D12Resource>,
    font_upload: Option<ID3D12Resource>,
    font_pending: Option<(u32, u32, Vec<u8>)>,
    ring: Vec<Option<Buffers>>,
    turn: usize,
}

fn compile(entry: PCSTR, target: PCSTR) -> windows::core::Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    // SAFETY: the source buffer and names live through the call; out slots are ours.
    let r = unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            s!("scorpion-menu"),
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    r?;
    code.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

fn blob_bytes(b: &ID3DBlob) -> &[u8] {
    // SAFETY: the blob owns `GetBufferSize` bytes at `GetBufferPointer` while it lives.
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast(), b.GetBufferSize()) }
}

fn upload_buffer(device: &ID3D12Device, size: usize) -> windows::core::Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: valid descriptions; the out slot is ours.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut out)? };
    out.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

fn barrier(resource: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer without a reference of its own; the barrier is
                // recorded before `resource` can go.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

impl Renderer {
    pub fn new(device: &ID3D12Device, font: (u32, u32, Vec<u8>)) -> windows::core::Result<Self> {
        let ranges = [D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        }];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 16 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: ranges.as_ptr() },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            BorderColor: D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK,
            MaxLOD: f32::MAX,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        };
        let mut blob = None;
        // SAFETY: the description and the arrays it points to live through the call.
        unsafe { D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)? };
        let blob = blob.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        // SAFETY: a serialized root signature.
        let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, blob_bytes(&blob))? };
        // SAFETY: plain descriptions.
        let srv_heap: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?
        };
        // SAFETY: plain descriptions.
        let rtv_heap: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            })?
        };
        Ok(Self {
            device: device.clone(),
            root,
            vs: compile(s!("vs"), s!("vs_5_0"))?,
            ps: compile(s!("ps"), s!("ps_5_0"))?,
            pso: None,
            srv_heap,
            rtv_heap,
            font: None,
            font_upload: None,
            font_pending: Some(font),
            ring: (0..RING).map(|_| None).collect(),
            turn: 0,
        })
    }

    fn pipeline(&mut self, format: DXGI_FORMAT) -> windows::core::Result<ID3D12PipelineState> {
        if let Some((f, p)) = &self.pso {
            if *f == format {
                return Ok(p.clone());
            }
        }
        let layout = [
            D3D12_INPUT_ELEMENT_DESC { SemanticName: s!("POSITION"), Format: DXGI_FORMAT_R32G32_FLOAT, AlignedByteOffset: 0, InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, ..Default::default() },
            D3D12_INPUT_ELEMENT_DESC { SemanticName: s!("TEXCOORD"), Format: DXGI_FORMAT_R32G32_FLOAT, AlignedByteOffset: 8, InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, ..Default::default() },
            D3D12_INPUT_ELEMENT_DESC { SemanticName: s!("COLOR"), Format: DXGI_FORMAT_R8G8B8A8_UNORM, AlignedByteOffset: 16, InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, ..Default::default() },
        ];
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            LogicOpEnable: false.into(),
            SrcBlend: D3D12_BLEND_SRC_ALPHA,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer without a reference of its own; `self.root` outlives the call.
            pRootSignature: unsafe { std::mem::transmute_copy(&self.root) },
            VS: D3D12_SHADER_BYTECODE { pShaderBytecode: unsafe { self.vs.GetBufferPointer() }, BytecodeLength: unsafe { self.vs.GetBufferSize() } },
            PS: D3D12_SHADER_BYTECODE { pShaderBytecode: unsafe { self.ps.GetBufferPointer() }, BytecodeLength: unsafe { self.ps.GetBufferSize() } },
            BlendState: blend,
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            InputLayout: D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: layout.as_ptr(), NumElements: layout.len() as u32 },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        desc.RTVFormats[0] = format;
        // SAFETY: a complete description whose pointers live through the call.
        let pso: ID3D12PipelineState = unsafe { self.device.CreateGraphicsPipelineState(&desc)? };
        self.pso = Some((format, pso.clone()));
        Ok(pso)
    }

    /// The font texture, made and its upload recorded into `list` the first time.
    fn font(&mut self, list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
        let Some((width, height, pixels)) = self.font_pending.take() else { return Ok(()) };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let mut texture: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions; the out slot is ours.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut texture)? };
        let texture = texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let pitch = (width * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
        let upload = upload_buffer(&self.device, (pitch * height) as usize)?;
        // SAFETY: an upload buffer of `pitch * height` bytes, mapped and written row by row.
        unsafe {
            let mut at = std::ptr::null_mut();
            upload.Map(0, None, Some(&mut at))?;
            for y in 0..height as usize {
                let row = &pixels[y * width as usize * 4..(y + 1) * width as usize * 4];
                std::ptr::copy_nonoverlapping(row.as_ptr(), at.cast::<u8>().add(y * pitch as usize), row.len());
            }
            upload.Unmap(0, None);
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&upload),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Width: width, Height: height, Depth: 1, RowPitch: pitch },
                    },
                },
            };
            list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            list.ResourceBarrier(&[barrier(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            };
            self.device.CreateShaderResourceView(&texture, Some(&srv), self.srv_heap.GetCPUDescriptorHandleForHeapStart());
        }
        self.font = Some(texture);
        // Kept: the list that copies from it may run frames from now.
        self.font_upload = Some(upload);
        Ok(())
    }

    /// Records `data` onto `back` (in the render-target state) into `list`.
    pub fn draw(&mut self, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, data: &imgui::DrawData) -> windows::core::Result<()> {
        self.font(list)?;
        if data.total_idx_count <= 0 || data.display_size[0] <= 0.0 {
            return Ok(());
        }
        let pso = self.pipeline(format)?;
        let (vtx_bytes, idx_bytes) = (
            data.total_vtx_count as usize * std::mem::size_of::<imgui::DrawVert>(),
            data.total_idx_count as usize * std::mem::size_of::<imgui::DrawIdx>(),
        );
        self.turn = (self.turn + 1) % RING;
        let slot = &mut self.ring[self.turn];
        if slot.as_ref().is_none_or(|b| b.vb_size < vtx_bytes || b.ib_size < idx_bytes) {
            let (vb_size, ib_size) = ((vtx_bytes + 4096).next_power_of_two(), (idx_bytes + 4096).next_power_of_two());
            *slot = Some(Buffers { vb: upload_buffer(&self.device, vb_size)?, ib: upload_buffer(&self.device, ib_size)?, vb_size, ib_size });
        }
        let Some(buffers) = slot.as_ref() else { return Ok(()) };
        // SAFETY: upload buffers at least as large as the draw data, mapped for the copy.
        unsafe {
            let (mut v, mut i) = (std::ptr::null_mut(), std::ptr::null_mut());
            buffers.vb.Map(0, None, Some(&mut v))?;
            buffers.ib.Map(0, None, Some(&mut i))?;
            let (mut v, mut i) = (v.cast::<imgui::DrawVert>(), i.cast::<imgui::DrawIdx>());
            for dl in data.draw_lists() {
                let (vtx, idx) = (dl.vtx_buffer(), dl.idx_buffer());
                std::ptr::copy_nonoverlapping(vtx.as_ptr(), v, vtx.len());
                std::ptr::copy_nonoverlapping(idx.as_ptr(), i, idx.len());
                v = v.add(vtx.len());
                i = i.add(idx.len());
            }
            buffers.vb.Unmap(0, None);
            buffers.ib.Unmap(0, None);
        }
        let [l, t] = data.display_pos;
        let [w, h] = data.display_size;
        let (r, b) = (l + w, t + h);
        let proj: [f32; 16] = [
            2.0 / (r - l), 0.0, 0.0, 0.0,
            0.0, 2.0 / (t - b), 0.0, 0.0,
            0.0, 0.0, 0.5, 0.0,
            (r + l) / (l - r), (t + b) / (b - t), 0.5, 1.0,
        ];
        // SAFETY: an open list, live heaps, buffers and back buffer; the descriptors are written
        // before they are recorded.
        unsafe {
            let rtv = self.rtv_heap.GetCPUDescriptorHandleForHeapStart();
            self.device.CreateRenderTargetView(back, None, rtv);
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 }]);
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(&pso);
            list.SetDescriptorHeaps(&[Some(self.srv_heap.clone())]);
            list.SetGraphicsRootDescriptorTable(1, self.srv_heap.GetGPUDescriptorHandleForHeapStart());
            list.SetGraphicsRoot32BitConstants(0, 16, proj.as_ptr().cast(), 0);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.IASetVertexBuffers(0, Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: buffers.vb.GetGPUVirtualAddress(),
                SizeInBytes: vtx_bytes as u32,
                StrideInBytes: std::mem::size_of::<imgui::DrawVert>() as u32,
            }]));
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: buffers.ib.GetGPUVirtualAddress(),
                SizeInBytes: idx_bytes as u32,
                Format: if std::mem::size_of::<imgui::DrawIdx>() == 2 { DXGI_FORMAT_R16_UINT } else { DXGI_FORMAT_R32_UINT },
            }));
            let (mut vtx_base, mut idx_base) = (0u32, 0u32);
            for dl in data.draw_lists() {
                for cmd in dl.commands() {
                    if let imgui::DrawCmd::Elements { count, cmd_params } = cmd {
                        let c = cmd_params.clip_rect;
                        let rect = RECT {
                            left: (c[0] - l).max(0.0) as i32,
                            top: (c[1] - t).max(0.0) as i32,
                            right: (c[2] - l).min(w) as i32,
                            bottom: (c[3] - t).min(h) as i32,
                        };
                        if rect.right <= rect.left || rect.bottom <= rect.top {
                            continue;
                        }
                        list.RSSetScissorRects(&[rect]);
                        list.DrawIndexedInstanced(
                            count as u32,
                            1,
                            idx_base + cmd_params.idx_offset as u32,
                            (vtx_base + cmd_params.vtx_offset as u32) as i32,
                            0,
                        );
                    }
                }
                vtx_base += dl.vtx_buffer().len() as u32;
                idx_base += dl.idx_buffer().len() as u32;
            }
        }
        Ok(())
    }
}

/// Borrows a COM pointer lent across the DLL boundary, without taking a reference.
pub fn borrow<T: Interface>(raw: &*mut std::ffi::c_void) -> Option<&T> {
    // SAFETY: the caller lends a live pointer of this interface for the call.
    unsafe { T::from_raw_borrowed(raw) }
}
