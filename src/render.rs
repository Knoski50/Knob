use std::{cell::RefCell, collections::HashMap};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN},
            Gdi::HDC,
        },
    },
};

pub(crate) fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a: 1.0,
    }
}

#[derive(Default)]
struct Factories {
    d2d: Option<ID2D1Factory>,
    write: Option<IDWriteFactory>,
    formats: HashMap<(u32, bool), IDWriteTextFormat>,
}

thread_local! {
    static FACTORIES: RefCell<Factories> = RefCell::new(Factories::default());
}

fn text_format(size: f32, bold: bool) -> Result<IDWriteTextFormat> {
    // Keep a bounded set across monitor changes and interactive resizing.
    let size = (size.max(1.0) * 4.0).round() as u32;
    FACTORIES.with(|state| unsafe {
        let mut state = state.borrow_mut();
        if let Some(format) = state.formats.get(&(size, bold)) {
            return Ok(format.clone());
        }
        let factory = match &state.write {
            Some(factory) => factory.clone(),
            None => {
                let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                state.write = Some(factory.clone());
                factory
            }
        };
        let format = factory.CreateTextFormat(
            w!("Segoe UI"),
            None::<&IDWriteFontCollection>,
            if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size as f32 / 4.0,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let sign = factory.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(&DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        }, &sign)?;
        if state.formats.len() >= 64 {
            state.formats.clear();
        }
        state.formats.insert((size, bold), format.clone());
        Ok(format)
    })
}

enum Surface {
    Window(ID2D1HwndRenderTarget),
    Layered(ID2D1DCRenderTarget),
}

#[derive(Default)]
struct Brushes {
    solids: HashMap<u32, ID2D1SolidColorBrush>,
    gradients: HashMap<(u32, u32), ID2D1LinearGradientBrush>,
}

pub(crate) struct Renderer {
    surface: Surface,
    size: (u32, u32),
    brushes: RefCell<Brushes>,
}

impl Renderer {
    pub(crate) fn new(window: HWND, size: (u32, u32), layered: bool) -> Result<Self> {
        let factory = FACTORIES.with(|state| unsafe {
            let mut state = state.borrow_mut();
            if let Some(factory) = &state.d2d {
                return Ok(factory.clone());
            }
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            state.d2d = Some(factory.clone());
            Ok::<_, windows::core::Error>(factory)
        })?;
        // The UI supplies float coordinates in client pixels after its viewport/DPI mapping.
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: if layered { DXGI_FORMAT_B8G8R8A8_UNORM } else { DXGI_FORMAT_UNKNOWN },
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let surface = unsafe {
            if layered {
                // The overlay keeps its existing layered-window opacity fade.
                Surface::Layered(factory.CreateDCRenderTarget(&properties)?)
            } else {
                Surface::Window(factory.CreateHwndRenderTarget(&properties,
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd: window,
                        pixelSize: D2D_SIZE_U { width: size.0, height: size.1 },
                        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                    })?)
            }
        };
        let renderer = Self { surface, size, brushes: RefCell::new(Brushes::default()) };
        unsafe {
            renderer.target().SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            renderer.target().SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        Ok(renderer)
    }

    fn target(&self) -> &ID2D1RenderTarget {
        match &self.surface {
            Surface::Window(target) => target,
            Surface::Layered(target) => target,
        }
    }

    pub(crate) fn prepare(&mut self, dc: HDC, size: (u32, u32)) -> Result<()> {
        unsafe {
            match &self.surface {
                Surface::Window(target) if size != self.size => {
                    target.Resize(&D2D_SIZE_U { width: size.0, height: size.1 })?;
                }
                Surface::Layered(target) => {
                    target.BindDC(dc, &RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 })?;
                }
                _ => {}
            }
        }
        self.size = size;
        Ok(())
    }

    pub(crate) fn begin(&self, background: u32) {
        unsafe {
            self.target().BeginDraw();
            self.target().Clear(Some(&color(background)));
        }
    }

    pub(crate) fn end(&self) -> Result<()> {
        unsafe { self.target().EndDraw(None, None) }
    }

    pub(crate) fn clear_palette(&self) {
        *self.brushes.borrow_mut() = Brushes::default();
    }

    fn solid(&self, rgb: u32) -> Result<ID2D1SolidColorBrush> {
        let mut brushes = self.brushes.borrow_mut();
        if let Some(brush) = brushes.solids.get(&rgb) {
            return Ok(brush.clone());
        }
        let brush = unsafe { self.target().CreateSolidColorBrush(&color(rgb), None)? };
        brushes.solids.insert(rgb, brush.clone());
        Ok(brush)
    }

    pub(crate) fn gradient(&self, rect: &D2D_RECT_F, from: u32, to: u32) -> Option<ID2D1LinearGradientBrush> {
        let mut brushes = self.brushes.borrow_mut();
        let start = D2D_POINT_2F { x: rect.left, y: rect.top };
        let end = D2D_POINT_2F { x: rect.right, y: rect.top };
        unsafe {
            let brush = if let Some(brush) = brushes.gradients.get(&(from, to)) {
                brush.SetStartPoint(start);
                brush.SetEndPoint(end);
                brush.clone()
            } else {
                let stops = self.target().CreateGradientStopCollection(
                    &[D2D1_GRADIENT_STOP { position: 0.0, color: color(from) },
                      D2D1_GRADIENT_STOP { position: 1.0, color: color(to) }],
                    D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
                ).ok()?;
                let brush = self.target().CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: start, endPoint: end },
                    None, &stops,
                ).ok()?;
                brushes.gradients.insert((from, to), brush.clone());
                brush
            };
            Some(brush)
        }
    }

    pub(crate) fn fill_gradient(&self, rect: &D2D_RECT_F, brush: &ID2D1LinearGradientBrush) {
        unsafe { self.target().FillRectangle(rect, brush); }
    }

    pub(crate) fn fill(&self, rect: &D2D_RECT_F, rgb: u32) {
        if let Ok(brush) = self.solid(rgb) {
            unsafe { self.target().FillRectangle(rect, &brush); }
        }
    }

    pub(crate) fn rounded(&self, rect: D2D_RECT_F, radius: f32, fill: u32, border: u32, stroke: f32) {
        let rounded = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
        unsafe {
            if let Ok(brush) = self.solid(fill) {
                self.target().FillRoundedRectangle(&rounded, &brush);
            }
            if fill != border {
                if let Ok(brush) = self.solid(border) {
                    self.target().DrawRoundedRectangle(&rounded, &brush, stroke, None::<&ID2D1StrokeStyle>);
                }
            }
        }
    }

    pub(crate) fn text(&self, rect: &D2D_RECT_F, text: &str, size: f32, rgb: u32, bold: bool) {
        if let (Ok(format), Ok(brush)) = (text_format(size, bold), self.solid(rgb)) {
            let text: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                self.target().DrawText(&text, &format, rect, &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetPixel, ReleaseDC, SelectObject,
    };

    #[test]
    fn layered_renderer_draws_rounded_shapes_gradients_and_text() {
        unsafe {
            let screen = GetDC(null_mut());
            assert!(!screen.is_null());
            let dc = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, 96, 64);
            ReleaseDC(null_mut(), screen);
            assert!(!dc.is_null() && !bitmap.is_null());
            let old = SelectObject(dc, bitmap);
            let result = (|| -> Result<(u32, u32, u32, bool)> {
                let mut renderer = Renderer::new(HWND(null_mut()), (96, 64), true)?;
                renderer.prepare(HDC(dc), (96, 64))?;
                let shape = D2D_RECT_F { left: 4.0, top: 4.0, right: 92.0, bottom: 34.0 };
                renderer.begin(0);
                renderer.rounded(shape, 10.0, 0x202020, 0x202020, 1.0);
                let gradient = D2D_RECT_F { left: 12.0, top: 12.0, right: 84.0, bottom: 26.0 };
                let brush = renderer.gradient(&gradient, 0xff0000, 0x0000ff)
                    .expect("gradient brush");
                renderer.fill_gradient(&gradient, &brush);
                renderer.text(
                    &D2D_RECT_F { left: 8.0, top: 35.0, right: 88.0, bottom: 63.0 },
                    "Knob", 16.0, 0xffffff, true,
                );
                renderer.end()?;
                let contains_text = (38..60)
                    .any(|y| (8..54).any(|x| GetPixel(dc, x, y) & 0xffffff != 0));
                Ok((
                    GetPixel(dc, 4, 4) & 0xffffff,
                    GetPixel(dc, 14, 20) & 0xffffff,
                    GetPixel(dc, 82, 20) & 0xffffff,
                    contains_text,
                ))
            })();
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            let (corner, left, right, contains_text) = result.expect("Direct2D draw");
            assert_eq!(corner, 0);
            assert!(left & 0xff > left >> 16);
            assert!(right & 0xff < right >> 16);
            assert!(contains_text, "DirectWrite output was empty");
        }
    }
}
