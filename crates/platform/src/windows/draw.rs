//! Puts [`super::scene`] shapes on the screen with Direct2D and DirectWrite, for the pill and the setup window.
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nn-d2d1-id2d1dcrendertarget>
//! - <https://learn.microsoft.com/en-us/windows/win32/directwrite/introducing-directwrite>
//!
//! DirectWrite finds a font for Telugu and Hindi letters by itself when Segoe UI, the system font, has none.

use ::windows::Win32::Foundation::RECT;
use ::windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_WINDING,
    D2D1_PIXEL_FORMAT,
};
use ::windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use ::windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use ::windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use ::windows::Win32::Graphics::Gdi::HDC;
use ::windows::core::{PCWSTR, Result};
use windows_numerics::{Matrix3x2, Vector2};

use super::PlatformError;
use super::scene::{Align, Color, Figure, Font, Measure, Point, Rect, Segment, Shape, Weight};
use super::sys::wide;

fn color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0,
    }
}

fn vector(p: Point) -> Vector2 {
    Vector2 { X: p.x, Y: p.y }
}

fn rect_f(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

/// The factories, which can be kept for the life of the program.
pub struct Painter {
    shapes: ID2D1Factory,
    text: IDWriteFactory,
    round: ID2D1StrokeStyle,
}

impl Painter {
    pub fn new() -> std::result::Result<Painter, PlatformError> {
        // SAFETY: the factory is used only on the thread that made it.
        // https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nf-d2d1-d2d1createfactory
        let shapes: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }?;
        // SAFETY: asks for the shared factory of the process.
        let text: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
        let properties = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: the properties live for the call.
        let round = unsafe { shapes.CreateStrokeStyle(&properties, None) }?;
        Ok(Painter {
            shapes,
            text,
            round,
        })
    }

    /// A target that draws into a device context, one unit to the pixel until a transform says otherwise.
    pub fn target(&self) -> Result<ID2D1DCRenderTarget> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: the properties live for the call.
        unsafe { self.shapes.CreateDCRenderTarget(&properties) }
    }

    /// Clears `dc` to `background` (None: fully transparent) and draws `shapes`, `scale` pixels to the unit.
    pub fn paint(
        &self,
        target: &ID2D1DCRenderTarget,
        dc: HDC,
        pixels: (i32, i32),
        scale: f32,
        background: Option<Color>,
        shapes: &[Shape],
    ) -> Result<()> {
        let bounds = RECT {
            left: 0,
            top: 0,
            right: pixels.0,
            bottom: pixels.1,
        };
        // SAFETY: `dc` is valid for the duration of this call, and `bounds` lives for it.
        unsafe { target.BindDC(dc, &bounds) }?;
        let transform = Matrix3x2 {
            M11: scale,
            M12: 0.0,
            M21: 0.0,
            M22: scale,
            M31: 0.0,
            M32: 0.0,
        };
        let clear = background.map_or(D2D1_COLOR_F::default(), color);
        // SAFETY: BeginDraw and EndDraw bracket all drawing; the arguments are locals. EndDraw is reached on
        // every path, because a failure inside is only returned after it.
        unsafe {
            target.BeginDraw();
            target.SetTransform(&transform);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.Clear(Some(&clear));
            let drawn = shapes
                .iter()
                .try_for_each(|shape| self.shape(target, shape));
            let ended = target.EndDraw(None, None);
            drawn.and(ended)
        }
    }

    fn brush(&self, target: &ID2D1DCRenderTarget, c: Color) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: the colour lives for the call.
        unsafe { target.CreateSolidColorBrush(&color(c), None) }
    }

    /// One shape. Only between BeginDraw and EndDraw.
    fn shape(&self, target: &ID2D1DCRenderTarget, shape: &Shape) -> Result<()> {
        match shape {
            Shape::Path {
                figures,
                fill,
                stroke,
            } => {
                let path = self.path(figures)?;
                if let Some(fill) = fill {
                    let brush = self.brush(target, *fill)?;
                    // SAFETY: drawing with objects of this factory and target.
                    unsafe { target.FillGeometry(&path, &brush, None) };
                }
                if let Some(stroke) = stroke {
                    let brush = self.brush(target, stroke.color)?;
                    // SAFETY: as above.
                    unsafe { target.DrawGeometry(&path, &brush, stroke.width, &self.round) };
                }
            }
            Shape::Circle {
                center,
                radius,
                fill,
                stroke,
            } => {
                let ellipse = D2D1_ELLIPSE {
                    point: vector(*center),
                    radiusX: *radius,
                    radiusY: *radius,
                };
                if let Some(fill) = fill {
                    let brush = self.brush(target, *fill)?;
                    // SAFETY: as above.
                    unsafe { target.FillEllipse(&ellipse, &brush) };
                }
                if let Some(stroke) = stroke {
                    let brush = self.brush(target, stroke.color)?;
                    // SAFETY: as above.
                    unsafe { target.DrawEllipse(&ellipse, &brush, stroke.width, &self.round) };
                }
            }
            Shape::Box {
                rect,
                radius,
                fill,
                stroke,
            } => {
                let rounded = D2D1_ROUNDED_RECT {
                    rect: rect_f(*rect),
                    radiusX: *radius,
                    radiusY: *radius,
                };
                if let Some(fill) = fill {
                    let brush = self.brush(target, *fill)?;
                    // SAFETY: as above.
                    unsafe { target.FillRoundedRectangle(&rounded, &brush) };
                }
                if let Some(stroke) = stroke {
                    let brush = self.brush(target, stroke.color)?;
                    // SAFETY: as above.
                    unsafe {
                        target.DrawRoundedRectangle(&rounded, &brush, stroke.width, &self.round);
                    }
                }
            }
            Shape::Text {
                rect,
                text,
                font,
                color,
                align,
                wrap,
            } => {
                let format = self.format(*font, *align, *wrap)?;
                let brush = self.brush(target, *color)?;
                let text: Vec<u16> = text.encode_utf16().collect();
                // SAFETY: as above; the text and rectangle live for the call.
                unsafe {
                    target.DrawText(
                        &text,
                        &format,
                        &rect_f(*rect),
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }
        Ok(())
    }

    fn path(
        &self,
        figures: &[Figure],
    ) -> Result<::windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
        // SAFETY: the sink is filled and closed before the geometry is used, as Direct2D requires.
        // https://learn.microsoft.com/en-us/windows/win32/direct2d/path-geometries-overview
        unsafe {
            let path = self.shapes.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            for figure in figures {
                sink.BeginFigure(vector(figure.start), D2D1_FIGURE_BEGIN_FILLED);
                for segment in &figure.segments {
                    match *segment {
                        Segment::Line(to) => sink.AddLine(vector(to)),
                        Segment::Cubic(a, b, c) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: vector(a),
                            point2: vector(b),
                            point3: vector(c),
                        }),
                    }
                }
                sink.EndFigure(if figure.closed {
                    D2D1_FIGURE_END_CLOSED
                } else {
                    D2D1_FIGURE_END_OPEN
                });
            }
            sink.Close()?;
            Ok(path)
        }
    }

    fn format(&self, font: Font, align: Align, wrap: bool) -> Result<IDWriteTextFormat> {
        let family = wide("Segoe UI");
        let locale = wide("en-us");
        let weight = match font.weight {
            Weight::Regular => DWRITE_FONT_WEIGHT_REGULAR,
            Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        };
        // SAFETY: the names end in NUL and live for the calls; None means the system's fonts.
        // https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefactory-createtextformat
        unsafe {
            let format = self.text.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size,
                PCWSTR(locale.as_ptr()),
            )?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            })?;
            // One line sits in the middle of its rectangle; wrapped text starts at the top.
            format.SetParagraphAlignment(if wrap {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            })?;
            format.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            Ok(format)
        }
    }

    fn measured(&self, text: &str, font: Font) -> Result<f32> {
        let format = self.format(font, Align::Left, false)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the text lives for the call; the metrics are written into a local.
        unsafe {
            let layout = self
                .text
                .CreateTextLayout(&text, &format, 10_000.0, 1_000.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(metrics.widthIncludingTrailingWhitespace)
        }
    }
}

impl Measure for Painter {
    fn width(&self, text: &str, font: Font) -> f32 {
        self.measured(text, font).unwrap_or_else(|error| {
            tracing::warn!(code = error.code().0, "text could not be measured");
            text.chars().count() as f32 * font.size
        })
    }
}
