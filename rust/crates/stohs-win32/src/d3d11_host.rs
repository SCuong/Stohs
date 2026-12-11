//! Lean Win32 `HWND` + Direct3D 11 (`HARDWARE` -> `WARP` fallback) renderer for `egui 0.38.0`
//! paired with `accesskit_windows 0.35.2` UIA accessibility and Windows Segoe UI fonts.
//!
//! Designed for tiny footprint & 0% idle CPU:
//! - Waits cleanly in Win32 `GetMessageW` until input or `repaint_after` timer arrives
//! - Releases GPU buffers, swapchain, and textures (`D3D11Renderer` = `None`) when hidden to tray
//! - Applies DWM immersive dark/light titlebar matching app theme

use std::collections::HashMap;
use std::ffi::CStr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::SubclassingAdapter;
use egui::{
    Color32, Context, CursorIcon, Event, FontData, FontDefinitions, FontFamily, Key, Modifiers,
    OutputCommand, PointerButton, Pos2, RawInput, Rect, TextureId, Vec2, ViewportId, ViewportInfo,
};
use stohs_core::config::{Point2i, Size2i, SupportedLanguage};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_SRV_DIMENSION_TEXTURE2D, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE,
    D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_ALWAYS,
    D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_SUBRESOURCE_DATA,
    D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_MIRROR,
    D3D11_TEXTURE_ADDRESS_WRAP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC,
    D3D11_VIEWPORT, D3D11CreateDeviceAndSwapChain, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11VertexShader,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32_FLOAT, DXGI_MODE_DESC,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISwapChain,
};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN,
    VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_CROSS, IDC_HAND,
    IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT,
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, KillTimer, LoadCursorW, MINMAXINFO,
    PostMessageW, RegisterClassW, SM_CXICON, SM_CXSMICON, SW_HIDE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOZORDER, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, WM_APP, WM_CHAR, WM_CLOSE, WM_DPICHANGED,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_SETICON, WM_SIZE,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCSTR, PCWSTR};

use crate::clipboard;
use crate::dpi::monitor_from_point;
use crate::icons::load_app_icon;
use crate::overlay_state::ScreenPoint;
use crate::raii::{OwnedIcon, last_win32_error};
use crate::single_instance::to_wide;
use crate::{Win32Error, Win32Result};

const HOST_CLASS: &str = "StohsEguiD3D11Window";
const TIMER_REPAINT_ID: usize = 1;
pub const WM_APP_WAKE: u32 = WM_APP + 55;

static HOST_CLASS_REG: OnceLock<()> = OnceLock::new();
static CACHED_SHADERS: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
static CACHED_FONTS: OnceLock<FontDefinitions> = OnceLock::new();

const EGUI_HLSL: &str = r#"
cbuffer Constants : register(b0) {
    float2 u_screen_size;
    float2 _pad;
};

struct VSInput {
    float2 pos : POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

struct PSInput {
    float4 clip : SV_POSITION;
    float2 uv   : TEXCOORD0;
    float4 col  : COLOR0;
};

Texture2D tex0 : register(t0);
SamplerState samp0 : register(s0);

PSInput vs_main(VSInput input) {
    PSInput o;
    o.clip = float4(
        2.0 * input.pos.x / max(u_screen_size.x, 1.0) - 1.0,
        1.0 - 2.0 * input.pos.y / max(u_screen_size.y, 1.0),
        0.0,
        1.0
    );
    o.uv = input.uv;
    // Direct3D UNORM vertex color already normalizes bytes 0..255 -> 0..1 sRGB/premultiplied.
    o.col = input.col;
    return o;
}

float4 ps_main(PSInput input) : SV_Target {
    float4 sampled = tex0.Sample(samp0, input.uv);
    return sampled * input.col;
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct GpuVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ScreenConstants {
    screen_size: [f32; 2],
    _pad: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct HostWindowOptions {
    pub title: String,
    pub language: SupportedLanguage,
    pub width: i32,
    pub height: i32,
    pub dark_theme: bool,
    pub hide_on_close: bool,
    pub min_client_size: Option<Size2i>,
}

impl Default for HostWindowOptions {
    fn default() -> Self {
        Self {
            title: "Stohs".to_string(),
            language: SupportedLanguage::English,
            width: 1020,
            height: 680,
            dark_theme: true,
            hide_on_close: true,
            min_client_size: None,
        }
    }
}

pub trait EguiAppUi {
    fn render(&mut self, ui: &mut egui::Ui);
    fn on_native_key(&mut self, _key: u16, _modifiers: egui::Modifiers, _win: bool) -> bool {
        false
    }
    fn on_close_requested(&mut self) -> bool {
        true
    }
}

struct TextureGpu {
    _tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    sampler: ID3D11SamplerState,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct D3D11Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swapchain: IDXGISwapChain,
    rtv: Option<ID3D11RenderTargetView>,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    cbuf: ID3D11Buffer,
    blend: ID3D11BlendState,
    rasterizer: ID3D11RasterizerState,
    vbuf: Option<(ID3D11Buffer, usize)>,
    ibuf: Option<(ID3D11Buffer, usize)>,
    textures: HashMap<TextureId, TextureGpu>,
    width: u32,
    height: u32,
}

impl D3D11Renderer {
    fn new(hwnd: HWND, width: u32, height: u32) -> Win32Result<Self> {
        let w = width.max(1);
        let h = height.max(1);
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 1,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };

        let mut swapchain: Option<IDXGISwapChain> = None;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let levels = [D3D_FEATURE_LEVEL_11_0];

        // Hardware D3D11 first, then automatic WARP software fallback for VM CI / headless GPU.
        // SAFETY: Valid HWND and swapchain description on owning GUI thread.
        let mut res = unsafe {
            D3D11CreateDeviceAndSwapChain(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HINSTANCE::default().into(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&desc),
                Some(&mut swapchain),
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if res.is_err() {
            // SAFETY: WARP software adapter fallback when hardware GPU adapter is unavailable.
            res = unsafe {
                D3D11CreateDeviceAndSwapChain(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HINSTANCE::default().into(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&desc),
                    Some(&mut swapchain),
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
        }
        res.map_err(|e| Win32Error::Win32 {
            op: "D3D11CreateDeviceAndSwapChain",
            detail: e.message(),
        })?;

        let device = device.ok_or_else(|| Win32Error::Win32 {
            op: "D3D11CreateDevice",
            detail: "null device".into(),
        })?;
        let context = context.ok_or_else(|| Win32Error::Win32 {
            op: "D3D11CreateDevice",
            detail: "null context".into(),
        })?;
        let swapchain = swapchain.ok_or_else(|| Win32Error::Win32 {
            op: "D3D11CreateDevice",
            detail: "null swapchain".into(),
        })?;

        let (vs_bytes, ps_bytes) = if let Some(cached) = CACHED_SHADERS.get() {
            (cached.0.as_slice(), cached.1.as_slice())
        } else {
            let vs_blob = compile_hlsl(EGUI_HLSL, c"vs_main", c"vs_4_0")?;
            let ps_blob = compile_hlsl(EGUI_HLSL, c"ps_main", c"ps_4_0")?;
            // SAFETY: Valid compiled DXBC bytecode blobs from `D3DCompile`.
            let vs_vec = unsafe {
                std::slice::from_raw_parts(
                    vs_blob.GetBufferPointer().cast::<u8>(),
                    vs_blob.GetBufferSize(),
                )
            }
            .to_vec();
            // SAFETY: Valid compiled DXBC bytecode blobs from `D3DCompile`.
            let ps_vec = unsafe {
                std::slice::from_raw_parts(
                    ps_blob.GetBufferPointer().cast::<u8>(),
                    ps_blob.GetBufferSize(),
                )
            }
            .to_vec();
            let _ = CACHED_SHADERS.set((vs_vec, ps_vec));
            match CACHED_SHADERS.get() {
                Some(cached) => (cached.0.as_slice(), cached.1.as_slice()),
                None => {
                    return Err(Win32Error::Win32 {
                        op: "D3DCompile",
                        detail: "shader cache init failed".into(),
                    });
                }
            }
        };

        let mut vs: Option<ID3D11VertexShader> = None;
        // SAFETY: Creates vertex shader from valid bytecode.
        unsafe { device.CreateVertexShader(vs_bytes, None, Some(&mut vs)) }.map_err(|e| {
            Win32Error::Win32 {
                op: "CreateVertexShader",
                detail: e.message(),
            }
        })?;
        let vs = vs.ok_or_else(|| Win32Error::Win32 {
            op: "CreateVertexShader",
            detail: "null vertex shader".into(),
        })?;

        let mut ps: Option<ID3D11PixelShader> = None;
        // SAFETY: Creates pixel shader from valid bytecode.
        unsafe { device.CreatePixelShader(ps_bytes, None, Some(&mut ps)) }.map_err(|e| {
            Win32Error::Win32 {
                op: "CreatePixelShader",
                detail: e.message(),
            }
        })?;
        let ps = ps.ok_or_else(|| Win32Error::Win32 {
            op: "CreatePixelShader",
            detail: "null pixel shader".into(),
        })?;

        let ied = [
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(c"POSITION".as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(c"TEXCOORD".as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 8,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(c"COLOR".as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                InputSlot: 0,
                AlignedByteOffset: 16,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
        ];
        let mut layout: Option<ID3D11InputLayout> = None;
        // SAFETY: Input element descriptions match `GpuVertex` layout and `vs_bytes`.
        unsafe { device.CreateInputLayout(&ied, vs_bytes, Some(&mut layout)) }.map_err(|e| {
            Win32Error::Win32 {
                op: "CreateInputLayout",
                detail: e.message(),
            }
        })?;
        let layout = layout.ok_or_else(|| Win32Error::Win32 {
            op: "CreateInputLayout",
            detail: "null input layout".into(),
        })?;

        let cb_desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<ScreenConstants>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut cbuf: Option<ID3D11Buffer> = None;
        // SAFETY: 16-byte aligned dynamic constant buffer.
        unsafe { device.CreateBuffer(&cb_desc, None, Some(&mut cbuf)) }.map_err(|e| {
            Win32Error::Win32 {
                op: "CreateBuffer(CB)",
                detail: e.message(),
            }
        })?;
        let cbuf = cbuf.ok_or_else(|| Win32Error::Win32 {
            op: "CreateBuffer(CB)",
            detail: "null constant buffer".into(),
        })?;

        // Premultiplied alpha blending required by egui / epaint.
        let rt_blend = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };

        let blend_desc = D3D11_BLEND_DESC {
            RenderTarget: [
                rt_blend,
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ],
            ..Default::default()
        };
        let mut blend: Option<ID3D11BlendState> = None;
        // SAFETY: Standard D3D11 premultiplied blend state.
        unsafe { device.CreateBlendState(&blend_desc, Some(&mut blend)) }.map_err(|e| {
            Win32Error::Win32 {
                op: "CreateBlendState",
                detail: e.message(),
            }
        })?;
        let blend = blend.ok_or_else(|| Win32Error::Win32 {
            op: "CreateBlendState",
            detail: "null blend state".into(),
        })?;

        let rast_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: true.into(),
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let mut rasterizer: Option<ID3D11RasterizerState> = None;
        // SAFETY: Standard no-cull scissor-enabled rasterizer state.
        unsafe { device.CreateRasterizerState(&rast_desc, Some(&mut rasterizer)) }.map_err(
            |e| Win32Error::Win32 {
                op: "CreateRasterizerState",
                detail: e.message(),
            },
        )?;
        let rasterizer = rasterizer.ok_or_else(|| Win32Error::Win32 {
            op: "CreateRasterizerState",
            detail: "null rasterizer state".into(),
        })?;

        let mut renderer = Self {
            device,
            context,
            swapchain,
            rtv: None,
            vs,
            ps,
            layout,
            cbuf,
            blend,
            rasterizer,
            vbuf: None,
            ibuf: None,
            textures: HashMap::new(),
            width: w,
            height: h,
        };
        renderer.rebuild_rtv()?;
        Ok(renderer)
    }

    fn rebuild_rtv(&mut self) -> Win32Result<()> {
        self.rtv = None;
        // SAFETY: Queries swapchain backbuffer 0 after any resize.
        let backbuf: ID3D11Texture2D =
            unsafe { self.swapchain.GetBuffer(0) }.map_err(|e| Win32Error::Win32 {
                op: "IDXGISwapChain::GetBuffer",
                detail: e.message(),
            })?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        // SAFETY: Creates RTV covering backbuffer 0.
        unsafe {
            self.device
                .CreateRenderTargetView(&backbuf, None, Some(&mut rtv))
        }
        .map_err(|e| Win32Error::Win32 {
            op: "CreateRenderTargetView",
            detail: e.message(),
        })?;
        self.rtv = rtv;
        Ok(())
    }

    fn resize(&mut self, width: u32, height: u32) -> Win32Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        if w == self.width && h == self.height {
            return Ok(());
        }
        self.rtv = None;
        // SAFETY: Unbinds old RTV before `ResizeBuffers`.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            self.swapchain
                .ResizeBuffers(0, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, Default::default())
                .map_err(|e| Win32Error::Win32 {
                    op: "IDXGISwapChain::ResizeBuffers",
                    detail: e.message(),
                })?;
        }
        self.width = w;
        self.height = h;
        self.rebuild_rtv()
    }

    fn update_textures(
        &mut self,
        set: Vec<(TextureId, Vec<egui::epaint::ImageDelta>)>,
    ) -> Win32Result<()> {
        for (id, deltas) in set {
            for delta in deltas {
                self.apply_image_delta(id, delta)?;
            }
        }
        Ok(())
    }

    fn apply_image_delta(
        &mut self,
        id: TextureId,
        delta: egui::epaint::ImageDelta,
    ) -> Win32Result<()> {
        let egui::ImageData::Color(ref color_img) = delta.image;
        let dw = color_img.width() as u32;
        let dh = color_img.height() as u32;
        let src_bytes = color_image_bytes(color_img);

        if let Some(pos) = delta.pos {
            // Partial sub-rectangle update on existing CPU-mirrored RGBA texture.
            if let Some(existing) = self.textures.get_mut(&id) {
                let px = pos[0] as u32;
                let py = pos[1] as u32;
                for row in 0..dh {
                    let dst_y = py + row;
                    if dst_y >= existing.height {
                        break;
                    }
                    let copy_w = dw.min(existing.width.saturating_sub(px));
                    let s_off = (row * dw) as usize * 4;
                    let d_off = (dst_y * existing.width + px) as usize * 4;
                    let len = copy_w as usize * 4;
                    existing.rgba[d_off..d_off + len]
                        .copy_from_slice(&src_bytes[s_off..s_off + len]);
                }
                let updated = existing.rgba.clone();
                let (w, h) = (existing.width, existing.height);
                self.upload_full_texture(id, w, h, &updated, delta.options)?;
                return Ok(());
            }
        }

        self.upload_full_texture(id, dw, dh, &src_bytes, delta.options)
    }

    fn upload_full_texture(
        &mut self,
        id: TextureId,
        width: u32,
        height: u32,
        rgba: &[u8],
        options: egui::TextureOptions,
    ) -> Win32Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: rgba.as_ptr().cast(),
            SysMemPitch: w * 4,
            SysMemSlicePitch: 0,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        // SAFETY: `rgba` contains `w * h * 4` bytes matching `desc` and `SysMemPitch`.
        unsafe {
            self.device
                .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
        }
        .map_err(|e| Win32Error::Win32 {
            op: "CreateTexture2D",
            detail: e.message(),
        })?;
        let tex = tex.ok_or_else(|| Win32Error::Win32 {
            op: "CreateTexture2D",
            detail: "null texture".into(),
        })?;

        let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                },
            },
        };
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        // SAFETY: Valid 2D texture and SRV descriptor.
        unsafe {
            self.device
                .CreateShaderResourceView(&tex, Some(&srv_desc), Some(&mut srv))
        }
        .map_err(|e| Win32Error::Win32 {
            op: "CreateShaderResourceView",
            detail: e.message(),
        })?;
        let srv = srv.ok_or_else(|| Win32Error::Win32 {
            op: "CreateShaderResourceView",
            detail: "null SRV".into(),
        })?;

        let filter = match options.magnification {
            egui::TextureFilter::Nearest => D3D11_FILTER_MIN_MAG_MIP_POINT,
            egui::TextureFilter::Linear => D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        };
        let address = match options.wrap_mode {
            egui::TextureWrapMode::ClampToEdge => D3D11_TEXTURE_ADDRESS_CLAMP,
            egui::TextureWrapMode::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
            egui::TextureWrapMode::MirroredRepeat => D3D11_TEXTURE_ADDRESS_MIRROR,
        };
        let samp_desc = D3D11_SAMPLER_DESC {
            Filter: filter,
            AddressU: address,
            AddressV: address,
            AddressW: address,
            ComparisonFunc: D3D11_COMPARISON_ALWAYS,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut sampler: Option<ID3D11SamplerState> = None;
        // SAFETY: Valid sampler descriptor.
        unsafe {
            self.device
                .CreateSamplerState(&samp_desc, Some(&mut sampler))
        }
        .map_err(|e| Win32Error::Win32 {
            op: "CreateSamplerState",
            detail: e.message(),
        })?;
        let sampler = sampler.ok_or_else(|| Win32Error::Win32 {
            op: "CreateSamplerState",
            detail: "null sampler".into(),
        })?;

        self.textures.insert(
            id,
            TextureGpu {
                _tex: tex,
                srv,
                sampler,
                width: w,
                height: h,
                rgba: rgba.to_vec(),
            },
        );
        Ok(())
    }

    fn paint(
        &mut self,
        primitives: &[egui::ClippedPrimitive],
        pixels_per_point: f32,
        clear_rgba: [f32; 4],
    ) -> Win32Result<()> {
        let Some(ref rtv) = self.rtv else {
            return Ok(());
        };

        let screen_pts = [
            self.width as f32 / pixels_per_point,
            self.height as f32 / pixels_per_point,
        ];

        // Pack screen constant buffer.
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Dynamic constant buffer mapped for discard write on GUI thread.
        unsafe {
            self.context
                .Map(&self.cbuf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                .map_err(|e| Win32Error::Win32 {
                    op: "Map(CB)",
                    detail: e.message(),
                })?;
            std::ptr::write(
                mapped.pData.cast::<ScreenConstants>(),
                ScreenConstants {
                    screen_size: screen_pts,
                    _pad: [0.0, 0.0],
                },
            );
            self.context.Unmap(&self.cbuf, 0);
        }

        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: self.width as f32,
            Height: self.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };

        // SAFETY: Binds full pipeline state for this frame on the owning thread.
        unsafe {
            self.context
                .OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            self.context.ClearRenderTargetView(rtv, &clear_rgba);
            self.context.RSSetViewports(Some(&[vp]));
            self.context.RSSetState(&self.rasterizer);
            self.context.OMSetBlendState(&self.blend, None, 0xFFFF_FFFF);
            self.context.IASetInputLayout(&self.layout);
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.vs, None);
            self.context
                .VSSetConstantBuffers(0, Some(&[Some(self.cbuf.clone())]));
            self.context.PSSetShader(&self.ps, None);
        }

        for clipped in primitives {
            let egui::epaint::Primitive::Mesh(ref mesh) = clipped.primitive else {
                continue;
            };
            if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }
            let Some(tex_gpu) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let tex_srv = tex_gpu.srv.clone();
            let tex_sampler = tex_gpu.sampler.clone();

            let clip = &clipped.clip_rect;
            let scissor = RECT {
                left: (clip.min.x * pixels_per_point).round().max(0.0) as i32,
                top: (clip.min.y * pixels_per_point).round().max(0.0) as i32,
                right: (clip.max.x * pixels_per_point)
                    .round()
                    .min(self.width as f32) as i32,
                bottom: (clip.max.y * pixels_per_point)
                    .round()
                    .min(self.height as f32) as i32,
            };
            if scissor.right <= scissor.left || scissor.bottom <= scissor.top {
                continue;
            }

            let packed: Vec<GpuVertex> = mesh
                .vertices
                .iter()
                .map(|v| GpuVertex {
                    pos: [v.pos.x, v.pos.y],
                    uv: [v.uv.x, v.uv.y],
                    color: v.color.to_array(),
                })
                .collect();

            self.upload_geometry(&packed, &mesh.indices)?;
            let Some((ref vb, _)) = self.vbuf else {
                continue;
            };
            let Some((ref ib, _)) = self.ibuf else {
                continue;
            };

            let stride = std::mem::size_of::<GpuVertex>() as u32;
            let offset = 0u32;
            // SAFETY: Valid vertex/index buffers, texture SRV, sampler, and scissor rect.
            unsafe {
                self.context.RSSetScissorRects(Some(&[scissor]));
                self.context.IASetVertexBuffers(
                    0,
                    1,
                    Some(&Some(vb.clone())),
                    Some(&stride),
                    Some(&offset),
                );
                self.context.IASetIndexBuffer(ib, DXGI_FORMAT_R32_UINT, 0);
                self.context.PSSetShaderResources(0, Some(&[Some(tex_srv)]));
                self.context.PSSetSamplers(0, Some(&[Some(tex_sampler)]));
                self.context.DrawIndexed(mesh.indices.len() as u32, 0, 0);
            }
        }

        // SAFETY: Presents completed frame to swapchain (`SyncInterval = 0` for snappy UI).
        unsafe {
            let _ = self.swapchain.Present(0, Default::default());
        }
        Ok(())
    }

    fn upload_geometry(&mut self, vertices: &[GpuVertex], indices: &[u32]) -> Win32Result<()> {
        let v_bytes = std::mem::size_of_val(vertices);
        let need_v = self.vbuf.as_ref().is_none_or(|(_, cap)| *cap < v_bytes);
        if need_v {
            let cap = (v_bytes * 2).max(4096);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: cap as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut buf: Option<ID3D11Buffer> = None;
            // SAFETY: Allocates growable dynamic vertex buffer.
            unsafe { self.device.CreateBuffer(&desc, None, Some(&mut buf)) }.map_err(|e| {
                Win32Error::Win32 {
                    op: "CreateBuffer(VB)",
                    detail: e.message(),
                }
            })?;
            self.vbuf = buf.map(|b| (b, cap));
        }

        if let Some((ref vb, _)) = self.vbuf {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: Maps VB with discard and copies exact `vertices` byte length (`v_bytes <= cap`).
            unsafe {
                self.context
                    .Map(vb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                    .map_err(|e| Win32Error::Win32 {
                        op: "Map(VB)",
                        detail: e.message(),
                    })?;
                std::ptr::copy_nonoverlapping(
                    vertices.as_ptr(),
                    mapped.pData.cast::<GpuVertex>(),
                    vertices.len(),
                );
                self.context.Unmap(vb, 0);
            }
        }

        let i_bytes = std::mem::size_of_val(indices);
        let need_i = self.ibuf.as_ref().is_none_or(|(_, cap)| *cap < i_bytes);
        if need_i {
            let cap = (i_bytes * 2).max(4096);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: cap as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut buf: Option<ID3D11Buffer> = None;
            // SAFETY: Allocates growable dynamic index buffer.
            unsafe { self.device.CreateBuffer(&desc, None, Some(&mut buf)) }.map_err(|e| {
                Win32Error::Win32 {
                    op: "CreateBuffer(IB)",
                    detail: e.message(),
                }
            })?;
            self.ibuf = buf.map(|b| (b, cap));
        }

        if let Some((ref ib, _)) = self.ibuf {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: Maps IB with discard and copies exact `indices` count (`i_bytes <= cap`).
            unsafe {
                self.context
                    .Map(ib, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                    .map_err(|e| Win32Error::Win32 {
                        op: "Map(IB)",
                        detail: e.message(),
                    })?;
                std::ptr::copy_nonoverlapping(
                    indices.as_ptr(),
                    mapped.pData.cast::<u32>(),
                    indices.len(),
                );
                self.context.Unmap(ib, 0);
            }
        }

        Ok(())
    }
}

fn compile_hlsl(src: &str, entry: &CStr, target: &CStr) -> Win32Result<ID3DBlob> {
    let mut code: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    // SAFETY: Compiles embedded static HLSL shader string with `d3dcompiler_47.dll`.
    let res = unsafe {
        D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            None,
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            0,
            0,
            &mut code,
            Some(&mut err),
        )
    };
    if let Err(e) = res {
        let msg = if let Some(b) = err {
            // SAFETY: Compiler error blob is ASCII diagnostic text.
            let slice = unsafe {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
            };
            String::from_utf8_lossy(slice).into_owned()
        } else {
            e.message()
        };
        return Err(Win32Error::Win32 {
            op: "D3DCompile",
            detail: msg,
        });
    }
    code.ok_or_else(|| Win32Error::Win32 {
        op: "D3DCompile",
        detail: "missing shader bytecode".into(),
    })
}

/// Shared queued AccessKit actions pushed by Windows UI Automation and drained into `RawInput`.
#[derive(Clone, Default)]
struct PendingA11y {
    actions: Arc<Mutex<Vec<ActionRequest>>>,
    latest_tree: Arc<Mutex<Option<TreeUpdate>>>,
}

struct HostActivation {
    ctx: Context,
    pending: PendingA11y,
}

impl ActivationHandler for HostActivation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.ctx.enable_accesskit();
        self.pending
            .latest_tree
            .lock()
            .ok()
            .and_then(|mut g| g.take())
    }
}

struct HostActionHandler {
    hwnd: isize,
    actions: Arc<Mutex<Vec<ActionRequest>>>,
}

impl ActionHandler for HostActionHandler {
    fn do_action(&mut self, request: ActionRequest) {
        if let Ok(mut g) = self.actions.lock() {
            g.push(request);
        }
        // SAFETY: Wakes GUI message loop so UIA action executes cleanly in next frame.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_APP_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

struct WindowHostState {
    ctx: Context,
    font_fallback: Option<&'static str>,
    renderer: Option<D3D11Renderer>,
    adapter: Option<SubclassingAdapter>,
    pending_a11y: PendingA11y,
    app: Box<dyn EguiAppUi>,
    events: Vec<Event>,
    started: Instant,
    dpi_scale: f32,
    focused: bool,
    dark_theme: bool,
    hide_on_close: bool,
    min_client_size: Option<Size2i>,
    closed_flag: Arc<std::sync::atomic::AtomicBool>,
    _icon_big: Option<OwnedIcon>,
    _icon_small: Option<OwnedIcon>,
}

impl WindowHostState {
    fn release_renderer(&mut self) {
        if let Some(renderer) = self.renderer.take() {
            let context = renderer.context.clone();
            // SAFETY: The window's immediate context is used on this GUI thread.
            unsafe { context.ClearState() };
            drop(renderer);
            // SAFETY: Releases resources whose destruction was deferred by Direct3D.
            unsafe { context.Flush() };
        }
    }
}

impl Drop for WindowHostState {
    fn drop(&mut self) {
        self.release_renderer();
    }
}

/// Managed Win32 + Direct3D11 + egui + UIA host window.
pub struct EguiD3D11Window {
    hwnd: HWND,
    closed_flag: Arc<std::sync::atomic::AtomicBool>,
}

impl EguiD3D11Window {
    pub fn create(
        options: HostWindowOptions,
        app: Box<dyn EguiAppUi>,
        init_ctx: impl FnOnce(&Context),
    ) -> Win32Result<Self> {
        ensure_host_class()?;

        let class_wide = to_wide(HOST_CLASS);
        let title_wide = to_wide(&options.title);
        // SAFETY: Creates standard overlapped desktop window initially hidden so AccessKit attaches before show.
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_wide.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                options.width.max(320),
                options.height.max(240),
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| last_win32_error("CreateWindowExW(Host)"))?;

        apply_dwm_dark_titlebar(hwnd, options.dark_theme);

        // SAFETY: Read-only OS icon metric queries (`SM_CXICON` / `SM_CXSMICON`).
        let (big_px, small_px) =
            unsafe { (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CXSMICON)) };
        let icon_big = load_app_icon(big_px.max(32), false);
        let icon_small = load_app_icon(small_px.clamp(16, 64), false);
        if let Some(ref ic) = icon_big {
            // SAFETY: Assigns owned large icon to `hwnd` (`icon_big` kept alive on `WindowHostState`).
            unsafe {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(ic.0.0 as isize)),
                );
            }
        }
        if let Some(ref ic) = icon_small {
            // SAFETY: Assigns owned small titlebar icon to `hwnd` (`icon_small` kept alive on `WindowHostState`).
            unsafe {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(ic.0.0 as isize)),
                );
            }
        }

        // SAFETY: Queries monitor DPI for this HWND and scales logical DIP dimensions to physical pixels.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let dpi_scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        if (dpi_scale - 1.0).abs() > 0.01 {
            let phys_w = ((options.width.max(320) as f32) * dpi_scale).round() as i32;
            let phys_h = ((options.height.max(240) as f32) * dpi_scale).round() as i32;
            // SAFETY: Both system metrics take a constant and no caller-provided memory.
            let (screen_w, screen_h) = unsafe {
                (
                    GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN),
                    GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN),
                )
            };
            let clamped_w = if screen_w > 0 {
                phys_w.min((screen_w as f32 * 0.92) as i32)
            } else {
                phys_w
            };
            let clamped_h = if screen_h > 0 {
                phys_h.min((screen_h as f32 * 0.88) as i32)
            } else {
                phys_h
            };
            // SAFETY: Resizes initially hidden HWND to DPI-appropriate physical dimensions.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    clamped_w,
                    clamped_h,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }
        }

        let ctx = Context::default();
        let font_fallback = language_font_fallback(options.language);
        install_windows_system_fonts(&ctx, font_fallback);
        ctx.add_font_provider(Arc::new(clipboard_icon_font));
        ctx.enable_accesskit();
        init_ctx(&ctx);

        let pending_a11y = PendingA11y::default();
        let adapter = SubclassingAdapter::new(
            hwnd,
            HostActivation {
                ctx: ctx.clone(),
                pending: pending_a11y.clone(),
            },
            HostActionHandler {
                hwnd: hwnd.0 as isize,
                actions: Arc::clone(&pending_a11y.actions),
            },
        );

        let closed_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let state = Box::new(WindowHostState {
            ctx,
            font_fallback,
            renderer: None,
            adapter: Some(adapter),
            pending_a11y,
            app,
            events: Vec::new(),
            started: Instant::now(),
            dpi_scale,
            focused: true,
            dark_theme: options.dark_theme,
            hide_on_close: options.hide_on_close,
            min_client_size: options.min_client_size,
            closed_flag: Arc::clone(&closed_flag),
            _icon_big: icon_big,
            _icon_small: icon_small,
        });

        // SAFETY: Attaches boxed `WindowHostState` before showing window.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        }

        Ok(Self { hwnd, closed_flag })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn restore_normal_bounds(&self, position: Option<Point2i>, client_size: Option<Size2i>) {
        let mut current = RECT::default();
        // SAFETY: Read the bounds of the window this host owns.
        if unsafe { GetWindowRect(self.hwnd, &mut current) }.is_err() {
            return;
        }
        let origin = position.unwrap_or(Point2i {
            x: current.left,
            y: current.top,
        });
        let Some(monitor) = monitor_from_point(ScreenPoint::new(origin.x, origin.y)) else {
            return;
        };
        let work = monitor.work_area;
        if work.width <= 0 || work.height <= 0 {
            return;
        }
        let mut width = current.right - current.left;
        let mut height = current.bottom - current.top;
        if let Some(size) = client_size {
            // SAFETY: Reads the immutable minimum size from this live host on its GUI thread.
            let min_size = unsafe {
                let state = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *const WindowHostState;
                state.as_ref().and_then(|state| state.min_client_size)
            };
            let min_size = min_size.unwrap_or(Size2i {
                width: 320,
                height: 240,
            });
            let client = Size2i {
                width: size
                    .width
                    .clamp(min_size.width, work.width.max(min_size.width)),
                height: size
                    .height
                    .clamp(min_size.height, work.height.max(min_size.height)),
            };
            if let Some(outer) = client_to_outer_size(client, monitor.dpi_x) {
                width = outer.width;
                height = outer.height;
            }
        }
        let width = width.clamp(1, work.width);
        let height = height.clamp(1, work.height);
        let x = origin.x.clamp(work.x, work.right() - width);
        let y = origin.y.clamp(work.y, work.bottom() - height);
        if (x, y, x + width, y + height)
            == (current.left, current.top, current.right, current.bottom)
        {
            return;
        }
        // SAFETY: Only positions this host window within the nearest monitor work area.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn normal_bounds(&self) -> Option<(Point2i, Size2i)> {
        if !self.is_alive() {
            return None;
        }
        let mut window = RECT::default();
        let mut client = RECT::default();
        // SAFETY: Query state and physical sizes of the host window, using writable RECTs.
        let dpi = unsafe {
            if IsIconic(self.hwnd).as_bool()
                || IsZoomed(self.hwnd).as_bool()
                || GetWindowRect(self.hwnd, &mut window).is_err()
                || GetClientRect(self.hwnd, &mut client).is_err()
            {
                return None;
            }
            GetDpiForWindow(self.hwnd).max(96)
        };
        let scale = 96.0 / f64::from(dpi);
        Some((
            Point2i {
                x: window.left,
                y: window.top,
            },
            Size2i {
                width: (f64::from(client.right - client.left) * scale).round() as i32,
                height: (f64::from(client.bottom - client.top) * scale).round() as i32,
            },
        ))
    }

    pub fn is_alive(&self) -> bool {
        !self.closed_flag.load(std::sync::atomic::Ordering::Acquire)
            // SAFETY: Checks OS window validity.
            && unsafe { IsWindow(Some(self.hwnd)) }.as_bool()
    }

    pub fn is_visible(&self) -> bool {
        self.is_alive()
            // SAFETY: Checks window visibility.
            && unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn show_and_focus(&self) {
        if !self.is_alive() {
            return;
        }
        // SAFETY: Shows window, restores focus, and schedules an immediate frame render.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn hide_to_tray(&self) {
        if !self.is_alive() {
            return;
        }
        // SAFETY: Hides window and drops D3D11 GPU swapchain/textures to reclaim RAM when idle.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_REPAINT_ID);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            let sp = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut WindowHostState;
            if !sp.is_null() {
                (*sp).release_renderer();
            }
        }
    }

    pub fn set_hide_on_close(&self, hide: bool) {
        if self.is_alive() {
            // SAFETY: The GUI thread owns WindowHostState; no window messages are dispatched here.
            unsafe {
                let state = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut WindowHostState;
                if let Some(state) = state.as_mut() {
                    state.hide_on_close = hide;
                }
            }
        }
    }

    pub fn set_title(&self, title: &str) {
        if !self.is_alive() {
            return;
        }
        let w = to_wide(title);
        // SAFETY: Null-terminated UTF-16 title.
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(w.as_ptr()));
        }
    }

    pub fn set_dark_theme(&self, dark: bool) {
        if !self.is_alive() {
            return;
        }
        apply_dwm_dark_titlebar(self.hwnd, dark);
        // SAFETY: Single GUI thread owns `WindowHostState`.
        unsafe {
            let sp = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut WindowHostState;
            if !sp.is_null() {
                (*sp).dark_theme = dark;
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    pub fn request_repaint(&self) {
        if self.is_visible() {
            // SAFETY: Signals Windows to emit `WM_PAINT` cleanly.
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn set_font_language(&self, language: SupportedLanguage) {
        if !self.is_alive() {
            return;
        }
        let fallback = language_font_fallback(language);
        // SAFETY: The GUI thread owns the state, and updating egui fonts does not dispatch messages.
        unsafe {
            let state = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut WindowHostState;
            if let Some(state) = state.as_mut()
                && state.font_fallback != fallback
            {
                install_windows_system_fonts(&state.ctx, fallback);
                state.font_fallback = fallback;
            }
        }
    }
}

impl Drop for EguiD3D11Window {
    fn drop(&mut self) {
        if self.is_alive() {
            // SAFETY: Destroys HWND cleanly during host teardown; `WM_NCDESTROY` frees state.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn ensure_host_class() -> Win32Result<()> {
    let mut err: Option<Win32Error> = None;
    HOST_CLASS_REG.get_or_init(|| {
        let class_wide = to_wide(HOST_CLASS);
        // SAFETY: Current process HINSTANCE.
        let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        // SAFETY: Default arrow cursor.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: HINSTANCE(hmod.0),
            hCursor: cursor,
            lpszClassName: PCWSTR(class_wide.as_ptr()),
            ..Default::default()
        };
        // SAFETY: Static class name stays valid during registration.
        if unsafe { RegisterClassW(&wc) } == 0 {
            err = Some(last_win32_error("RegisterClassW(Host)"));
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn client_to_outer_size(client: Size2i, dpi: u32) -> Option<Size2i> {
    let scale = f64::from(dpi) / 96.0;
    let mut rect = RECT {
        right: (f64::from(client.width) * scale).round() as i32,
        bottom: (f64::from(client.height) * scale).round() as i32,
        ..Default::default()
    };
    // SAFETY: Writable RECT for the style used by every host window.
    unsafe {
        AdjustWindowRectExForDpi(
            &mut rect,
            WS_OVERLAPPEDWINDOW,
            false,
            Default::default(),
            dpi,
        )
    }
    .ok()?;
    Some(Size2i {
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    })
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Reads `WindowHostState` owned by `hwnd`.
    let sp = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowHostState;
    if sp.is_null() {
        // SAFETY: Before `GWLP_USERDATA` attachment or after teardown.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_NCDESTROY {
        // SAFETY: Clear `GWLP_USERDATA` and drop `WindowHostState` once with zero live `&mut` aliases.
        unsafe {
            (*sp)
                .closed_flag
                .store(true, std::sync::atomic::Ordering::Release);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(sp));
        }
        // SAFETY: Final OS cleanup.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_CLOSE {
        let allow_destroy = {
            // SAFETY: Single GUI thread owns `hwnd` and `sp`; borrow ends before `DestroyWindow`.
            let st = unsafe { &mut *sp };
            if st.hide_on_close {
                // SAFETY: Releases GPU buffers when minimized/closed to tray.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_REPAINT_ID);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                st.release_renderer();
                return LRESULT(0);
            }
            st.app.on_close_requested()
        };
        if allow_destroy {
            // SAFETY: No `&mut WindowHostState` reference is live across `DestroyWindow` -> `WM_NCDESTROY`.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        return LRESULT(0);
    }
    if msg == WM_GETMINMAXINFO {
        // SAFETY: Reads an immutable setting owned by this GUI thread.
        let min_client_size = unsafe { (*sp).min_client_size };
        if let Some(client) = min_client_size {
            // SAFETY: Queries DPI for this host's live HWND.
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            if let Some(mut minimum) = client_to_outer_size(client, dpi) {
                let mut bounds = RECT::default();
                // SAFETY: The HWND is live and bounds is a writable RECT.
                if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_ok()
                    && let Some(monitor) = monitor_from_point(ScreenPoint::new(
                        bounds.left + (bounds.right - bounds.left) / 2,
                        bounds.top + (bounds.bottom - bounds.top) / 2,
                    ))
                {
                    minimum.width = minimum.width.min(monitor.work_area.width);
                    minimum.height = minimum.height.min(monitor.work_area.height);
                }
                // SAFETY: Windows passes the writable tracking limits in lparam for this message.
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(minimum.width);
                info.ptMinTrackSize.y = info.ptMinTrackSize.y.max(minimum.height);
                return LRESULT(0);
            }
        }
        // SAFETY: Delegates to the OS when this window has no custom minimum.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_DPICHANGED {
        let new_dpi = (wparam.0 & 0xFFFF) as u32;
        if new_dpi > 0 {
            // SAFETY: Single GUI thread owns `sp`; borrow ends before `SetWindowPos`.
            unsafe { &mut *sp }.dpi_scale = new_dpi as f32 / 96.0;
        }
        // SAFETY: Win32 `WM_DPICHANGED` passes a valid `RECT` pointer in `lparam`.
        let suggested = unsafe { &*(lparam.0 as *const RECT) };
        // SAFETY: Applies OS-suggested physical window rect on DPI change.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return LRESULT(0);
    }

    // SAFETY: Single GUI thread owns `hwnd` and `sp` (non-reentrant arms below).
    let st = unsafe { &mut *sp };

    match msg {
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if w > 0
                && h > 0
                && let Some(ref mut ren) = st.renderer
            {
                let _ = ren.resize(w, h);
            }
            // SAFETY: Triggers immediate re-layout on resize.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            st.focused = true;
            // SAFETY: Schedules focus repaint.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            st.focused = false;
            // SAFETY: Schedules focus loss repaint.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let pos = client_pos(lparam, st.dpi_scale);
            st.events.push(Event::PointerMoved(pos));
            // SAFETY: Requests repaint to reflect hover/drag state.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP
        | WM_MBUTTONUP => {
            let pressed = matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN);
            if pressed {
                // SAFETY: Captures pointer across drag boundaries.
                unsafe {
                    let _ = SetCapture(hwnd);
                }
            } else {
                // SAFETY: Releases pointer capture cleanly.
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            let button = match msg {
                WM_LBUTTONDOWN | WM_LBUTTONUP => PointerButton::Primary,
                WM_RBUTTONDOWN | WM_RBUTTONUP => PointerButton::Secondary,
                _ => PointerButton::Middle,
            };
            let pos = client_pos(lparam, st.dpi_scale);
            st.events.push(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: current_modifiers(),
            });
            // SAFETY: Immediate interactive repaint.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let pos = client_pos(lparam, st.dpi_scale);
            let modifiers = current_modifiers();
            st.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers,
            });
            st.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers,
            });
            // SAFETY: Immediate double-click repaint.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = (((wparam.0 >> 16) as u16) as i16) as f32 / 120.0;
            let vec = if msg == WM_MOUSEWHEEL {
                Vec2::new(0.0, delta * 40.0)
            } else {
                Vec2::new(delta * 40.0, 0.0)
            };
            st.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: current_modifiers(),
            });
            // SAFETY: Scroll repaint.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            let pressed = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let vk = wparam.0 as u16;
            let mods = current_modifiers();
            st.events.push(Event::ModifiersChanged(mods));
            // SAFETY: Read modifier state in this window's message queue.
            let win = (pressed || vk == VK_SNAPSHOT.0)
                && unsafe {
                    GetKeyState(i32::from(VK_LWIN.0)) < 0 || GetKeyState(i32::from(VK_RWIN.0)) < 0
                };
            if (vk == VK_SNAPSHOT.0 || pressed && win) && st.app.on_native_key(vk, mods, win) {
                // SAFETY: Render the capture result on the next frame.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            if let Some(key) = vk_to_egui_key(vk) {
                if pressed && mods.ctrl && !mods.alt {
                    match key {
                        Key::C => st.events.push(Event::Copy),
                        Key::X => st.events.push(Event::Cut),
                        Key::V => {
                            if let Ok(Some(text)) = clipboard::read_clipboard_text(hwnd) {
                                st.events.push(Event::Paste(text));
                            }
                        }
                        _ => {}
                    }
                }
                st.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: mods,
                });
            }
            // SAFETY: Repaints key event.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP {
                // SAFETY: Allows Alt+F4 and system shortcuts to continue to `DefWindowProcW`.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            } else {
                LRESULT(0)
            }
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32)
                && !ch.is_control()
            {
                st.events.push(Event::Text(ch.to_string()));
                // SAFETY: Repaints typed character.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_REPAINT_ID {
                // SAFETY: Kills one-shot timer and paints requested frame.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_REPAINT_ID);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_APP_WAKE => {
            // SAFETY: Invalidates visible window when background task / UIA action wakes GUI.
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            // SAFETY: Clear this frame's update region before egui can request another frame.
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            paint_host_frame(hwnd, st);
            LRESULT(0)
        }
        // SAFETY: Standard fallback.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn paint_host_frame(hwnd: HWND, st: &mut WindowHostState) {
    let mut rc = RECT::default();
    // SAFETY: Queries client physical pixel size.
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let phys_w = (rc.right - rc.left).max(1) as u32;
    let phys_h = (rc.bottom - rc.top).max(1) as u32;

    if st.renderer.is_none() {
        match D3D11Renderer::new(hwnd, phys_w, phys_h) {
            Ok(ren) => st.renderer = Some(ren),
            Err(_) => return,
        }
    }
    if let Some(ref mut ren) = st.renderer {
        let _ = ren.resize(phys_w, phys_h);
    }

    if let Ok(mut pending) = st.pending_a11y.actions.lock() {
        for req in pending.drain(..) {
            st.events.push(Event::AccessKitActionRequest(req));
        }
    }

    let logical_size = Vec2::new(phys_w as f32 / st.dpi_scale, phys_h as f32 / st.dpi_scale);
    let mut raw_input = RawInput {
        viewport_id: ViewportId::ROOT,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, logical_size)),
        max_texture_side: Some(8192),
        time: Some(st.started.elapsed().as_secs_f64()),
        events: std::mem::take(&mut st.events),
        focused: st.focused,
        system_theme: Some(if st.dark_theme {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        }),
        ..Default::default()
    };
    raw_input.viewports.insert(
        ViewportId::ROOT,
        ViewportInfo {
            native_pixels_per_point: Some(st.dpi_scale),
            focused: Some(st.focused),
            ..Default::default()
        },
    );

    let app_ref = &mut st.app;
    let mut full_output = st.ctx.run_ui(raw_input, |ui| {
        app_ref.render(ui);
    });

    // Apply AccessKit updates before draining textures.
    if let Some(tree_update) = full_output.platform_output.accesskit_update.take() {
        if let Ok(mut g) = st.pending_a11y.latest_tree.lock() {
            *g = Some(tree_update.clone());
        }
        if let Some(ref mut adapter) = st.adapter
            && let Some(events) = adapter.update_if_active(|| tree_update)
        {
            events.raise();
        }
    }

    // Drain TexturesDelta BEFORE painting so `TexturesDelta::drop` never panics on unapplied deltas.
    let tex_set: Vec<_> = full_output
        .textures_delta
        .set
        .drain()
        .map(|(id, sv)| (id, sv.into_vec()))
        .collect();
    let tex_free: Vec<_> = full_output.textures_delta.free.drain().collect();

    let primitives = st
        .ctx
        .tessellate(full_output.shapes, full_output.pixels_per_point);

    let bg = st.ctx.global_style().visuals.panel_fill;
    let clear = rgba_to_linear_norm(bg);

    if let Some(ref mut ren) = st.renderer {
        let _ = ren.update_textures(tex_set);
        let _ = ren.paint(&primitives, full_output.pixels_per_point, clear);
        for id in tex_free {
            ren.textures.remove(&id);
        }
    }

    // Execute platform commands (copy text, copy image, open URL) + update OS cursor.
    for cmd in full_output.platform_output.commands {
        match cmd {
            OutputCommand::CopyText(text) => {
                let _ = clipboard::set_clipboard_text(hwnd, &text);
            }
            OutputCommand::CopyImage(img) => {
                let bytes = color_image_bytes(&img);
                if let Ok(rgba) = stohs_core::image_io::RgbaImage::from_rgba(
                    img.width() as u32,
                    img.height() as u32,
                    bytes,
                ) {
                    let _ = clipboard::set_clipboard_image(hwnd, &rgba, false, false);
                }
            }
            OutputCommand::OpenUrl(open) => {
                let url_w = to_wide(&open.url);
                let verb_w = to_wide("open");
                // SAFETY: Opens user-clicked hyperlink via Windows ShellExecuteW.
                unsafe {
                    let _ = windows::Win32::UI::Shell::ShellExecuteW(
                        Some(hwnd),
                        PCWSTR(verb_w.as_ptr()),
                        PCWSTR(url_w.as_ptr()),
                        None,
                        None,
                        SW_SHOW,
                    );
                }
            }
            OutputCommand::TextSelectionSettled(_) => {}
        }
    }
    set_os_cursor(full_output.platform_output.cursor_icon);

    // Schedule next repaint ONLY if requested by egui (otherwise 0.0% idle CPU!).
    if let Some(vp_out) = full_output.viewport_output.get(&ViewportId::ROOT) {
        let delay = vp_out.repaint_delay;
        if delay.is_zero() {
            // SAFETY: Immediate animation/focus follow-up frame.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        } else if delay.as_secs() < 60 {
            let ms = delay.as_millis().clamp(4, 60_000) as u32;
            // SAFETY: Single timer tick for blinking caret / delayed tooltip / progress update.
            unsafe {
                let _ = SetTimer(Some(hwnd), TIMER_REPAINT_ID, ms, None);
            }
        }
    }
}

fn apply_dwm_dark_titlebar(hwnd: HWND, dark: bool) {
    let val: windows::core::BOOL = dark.into();
    // SAFETY: Standard DWM immersive dark mode attribute for Windows 10/11 titlebar.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const val).cast(),
            std::mem::size_of::<windows::core::BOOL>() as u32,
        );
    }
}

fn language_font_fallback(language: SupportedLanguage) -> Option<&'static str> {
    match language {
        SupportedLanguage::Hindi => Some("Nirmala.ttc"),
        SupportedLanguage::Japanese => Some("YuGothR.ttc"),
        SupportedLanguage::Korean => Some("malgun.ttf"),
        SupportedLanguage::SimplifiedChinese => Some("msyh.ttc"),
        SupportedLanguage::Thai => Some("LeelawUI.ttf"),
        SupportedLanguage::TraditionalChinese => Some("msjh.ttc"),
        _ => None,
    }
}

fn windows_font_path(file: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("Fonts")
        .join(file)
}

fn add_windows_font(defs: &mut FontDefinitions, file: &str, families: &[FontFamily]) {
    if let Ok(bytes) = std::fs::read(windows_font_path(file)) {
        defs.font_data
            .insert(file.to_owned(), Arc::new(FontData::from_owned(bytes)));
        for family in families {
            defs.families
                .entry(family.clone())
                .or_default()
                .push(file.to_owned());
        }
    }
}

fn clipboard_icon_font(request: &egui::FallbackRequest<'_>) -> Option<egui::FontInsert> {
    // egui's color picker requests this glyph. Load the system emoji font only when needed.
    if !request.cluster.starts_with('\u{1f4cb}') {
        return None;
    }
    let name = "seguiemj.ttf";
    let bytes = std::fs::read(windows_font_path(name)).ok()?;
    Some(egui::FontInsert {
        name: name.to_owned(),
        data: FontData::from_owned(bytes),
        families: Vec::new(),
    })
}

fn install_windows_system_fonts(ctx: &Context, fallback: Option<&str>) {
    let mut defs = CACHED_FONTS
        .get_or_init(|| {
            let mut defs = FontDefinitions::empty();
            add_windows_font(&mut defs, "segoeui.ttf", &[FontFamily::Proportional]);
            add_windows_font(&mut defs, "seguisym.ttf", &[FontFamily::Proportional]);
            add_windows_font(&mut defs, "consola.ttf", &[FontFamily::Monospace]);
            defs
        })
        .clone();

    // Read only the selected script's installed font. The CJK collections can be tens of MB.
    if let Some(file) = fallback {
        add_windows_font(
            &mut defs,
            file,
            &[FontFamily::Proportional, FontFamily::Monospace],
        );
    }
    if !defs.font_data.is_empty() {
        ctx.set_fonts(defs);
    }
}

#[cfg(test)]
#[test]
fn installed_language_fonts_cover_names_and_ui_text() -> Result<(), &'static str> {
    use SupportedLanguage as Language;

    let ctx = Context::default();
    for (language, sample) in [
        (Language::Hindi, "हिन्दी सेटिंग्स"),
        (Language::Japanese, "日本語 スクリーンショット"),
        (Language::Korean, "한국어 스크린샷"),
        (Language::SimplifiedChinese, "简体中文 滚动截屏"),
        (Language::Thai, "ไทย การตั้งค่า"),
        (Language::TraditionalChinese, "繁體中文 捲動擷取"),
    ] {
        let fallback = language_font_fallback(language).ok_or("script has no font mapping")?;
        // Some Windows editions only install fonts for configured language packs.
        if !windows_font_path(fallback).is_file() {
            continue;
        }
        install_windows_system_fonts(&ctx, Some(fallback));
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            assert!(
                ui.fonts_mut(|fonts| fonts.has_glyphs(&font, sample)),
                "{fallback} cannot render {sample}"
            );
        });
        output.textures_delta.clear();
    }
    Ok(())
}

fn color_image_bytes(img: &egui::ColorImage) -> Vec<u8> {
    let px = img.pixels();
    let mut out = Vec::with_capacity(px.len() * 4);
    for c in px {
        out.extend_from_slice(&c.to_array());
    }
    out
}

fn rgba_to_linear_norm(c: Color32) -> [f32; 4] {
    [
        f32::from(c.r()) / 255.0,
        f32::from(c.g()) / 255.0,
        f32::from(c.b()) / 255.0,
        f32::from(c.a()) / 255.0,
    ]
}

fn client_pos(lparam: LPARAM, dpi_scale: f32) -> Pos2 {
    let px = ((lparam.0 & 0xFFFF) as u16) as i16 as f32;
    let py = (((lparam.0 >> 16) & 0xFFFF) as u16) as i16 as f32;
    Pos2::new(px / dpi_scale, py / dpi_scale)
}

fn current_modifiers() -> Modifiers {
    // SAFETY: Queries current key state bits on message thread.
    unsafe {
        let shift = (GetKeyState(VK_SHIFT.0 as i32) & (0x8000u16 as i16)) != 0;
        let ctrl = (GetKeyState(VK_CONTROL.0 as i32) & (0x8000u16 as i16)) != 0;
        let alt = (GetKeyState(VK_MENU.0 as i32) & (0x8000u16 as i16)) != 0;
        Modifiers {
            alt,
            ctrl,
            shift,
            mac_cmd: false,
            command: ctrl,
        }
    }
}

fn set_os_cursor(icon: CursorIcon) {
    let id = match icon {
        CursorIcon::Text | CursorIcon::VerticalText => IDC_IBEAM,
        CursorIcon::PointingHand => IDC_HAND,
        CursorIcon::Crosshair => IDC_CROSS,
        CursorIcon::Move | CursorIcon::AllScroll => IDC_SIZEALL,
        CursorIcon::ResizeHorizontal
        | CursorIcon::ResizeColumn
        | CursorIcon::ResizeEast
        | CursorIcon::ResizeWest => IDC_SIZEWE,
        CursorIcon::ResizeVertical
        | CursorIcon::ResizeRow
        | CursorIcon::ResizeNorth
        | CursorIcon::ResizeSouth => IDC_SIZENS,
        CursorIcon::ResizeNeSw | CursorIcon::ResizeNorthEast | CursorIcon::ResizeSouthWest => {
            IDC_SIZENESW
        }
        CursorIcon::ResizeNwSe | CursorIcon::ResizeNorthWest | CursorIcon::ResizeSouthEast => {
            IDC_SIZENWSE
        }
        CursorIcon::Wait | CursorIcon::Progress => IDC_WAIT,
        CursorIcon::NotAllowed | CursorIcon::NoDrop => IDC_NO,
        _ => IDC_ARROW,
    };
    // SAFETY: Loads shared standard system cursor and assigns it cleanly.
    unsafe {
        if let Ok(h) = LoadCursorW(None, id) {
            let _ = SetCursor(Some(h));
        }
    }
}

fn vk_to_egui_key(vk: u16) -> Option<Key> {
    Some(match vk {
        x if x == VK_TAB.0 => Key::Tab,
        x if x == VK_RETURN.0 => Key::Enter,
        x if x == VK_ESCAPE.0 => Key::Escape,
        x if x == VK_SPACE.0 => Key::Space,
        x if x == VK_BACK.0 => Key::Backspace,
        x if x == VK_DELETE.0 => Key::Delete,
        x if x == VK_LEFT.0 => Key::ArrowLeft,
        x if x == VK_RIGHT.0 => Key::ArrowRight,
        x if x == VK_UP.0 => Key::ArrowUp,
        x if x == VK_DOWN.0 => Key::ArrowDown,
        x if x == VK_HOME.0 => Key::Home,
        x if x == VK_END.0 => Key::End,
        x if x == VK_PRIOR.0 => Key::PageUp,
        x if x == VK_NEXT.0 => Key::PageDown,
        0x30 => Key::Num0,
        0x31 => Key::Num1,
        0x32 => Key::Num2,
        0x33 => Key::Num3,
        0x34 => Key::Num4,
        0x35 => Key::Num5,
        0x36 => Key::Num6,
        0x37 => Key::Num7,
        0x38 => Key::Num8,
        0x39 => Key::Num9,
        0x41 => Key::A,
        0x42 => Key::B,
        0x43 => Key::C,
        0x44 => Key::D,
        0x45 => Key::E,
        0x46 => Key::F,
        0x47 => Key::G,
        0x48 => Key::H,
        0x49 => Key::I,
        0x4A => Key::J,
        0x4B => Key::K,
        0x4C => Key::L,
        0x4D => Key::M,
        0x4E => Key::N,
        0x4F => Key::O,
        0x50 => Key::P,
        0x51 => Key::Q,
        0x52 => Key::R,
        0x53 => Key::S,
        0x54 => Key::T,
        0x55 => Key::U,
        0x56 => Key::V,
        0x57 => Key::W,
        0x58 => Key::X,
        0x59 => Key::Y,
        0x5A => Key::Z,
        0x70 => Key::F1,
        0x71 => Key::F2,
        0x72 => Key::F3,
        0x73 => Key::F4,
        0x74 => Key::F5,
        0x75 => Key::F6,
        0x76 => Key::F7,
        0x77 => Key::F8,
        0x78 => Key::F9,
        0x79 => Key::F10,
        0x7A => Key::F11,
        0x7B => Key::F12,
        _ => return None,
    })
}
