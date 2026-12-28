#![no_std]

use core::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::NonNull;

use esp32os_app::{App, Error, Event, Result};

#[repr(C)]
struct NativeContext {
    _private: [u8; 0],
}
#[repr(C)]
struct NativeImage {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn esp32os_lvgl_create(
        api: *const esp32os_app::raw::Api,
        title: *const u8,
        title_len: u32,
        buffer_lines: u32,
        output: *mut *mut NativeContext,
    ) -> i32;
    fn esp32os_lvgl_create_direct(
        api: *const esp32os_app::raw::Api,
        title: *const u8,
        title_len: u32,
        buffer_lines: u32,
        output: *mut *mut NativeContext,
    ) -> i32;
    fn esp32os_lvgl_destroy(context: *mut NativeContext);
    fn esp32os_lvgl_dimensions(context: *const NativeContext) -> u32;
    fn esp32os_lvgl_create_native(
        api: *const esp32os_app::raw::Api, title: *const u8, title_len: u32,
        output: *mut *mut NativeContext,
    ) -> i32;
    fn esp32os_lvgl_run_once(context: *mut NativeContext, max_wait_ms: u32, output: *mut Event) -> i32;
    fn esp32os_lvgl_set_redraw_timeout(context: *mut NativeContext, timeout_ms: u32) -> i32;
    fn esp32os_lvgl_screen_create(context: *mut NativeContext, output: *mut *mut c_void) -> i32;
    fn esp32os_lvgl_screen_show(context: *mut NativeContext, screen: *mut c_void) -> i32;
    fn esp32os_lvgl_screen_destroy(context: *mut NativeContext, screen: *mut c_void);
    fn esp32os_lvgl_largest_free(context: *mut NativeContext) -> u32;
    fn esp32os_lvgl_scene_clear(context: *mut NativeContext, screen: *mut c_void) -> i32;
    fn esp32os_lvgl_scene_clear_widgets(context: *mut NativeContext, screen: *mut c_void) -> i32;
    fn esp32os_lvgl_scene_rect(
        context: *mut NativeContext,
        screen: *mut c_void,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        radius: u32,
        color: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_rect_batch(
        context: *mut NativeContext,
        screen: *mut c_void,
        rects: *const u8,
        length: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_group_begin(
        context: *mut NativeContext,
        screen: *mut c_void,
        slot: u32,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_value_control(
        context: *mut NativeContext, screen: *mut c_void, kind: u32,
        x: i32, y: i32, width: u32, height: u32, color: u32, track: u32, value: i32,
    ) -> i32;
    fn esp32os_lvgl_scene_feedback(
        context: *mut NativeContext, screen: *mut c_void, kind: u32,
        x: i32, y: i32, width: u32, height: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_control_preview(
        context: *mut NativeContext, screen: *mut c_void, slot: u32,
        x: i32, y: i32, value: i32, label_x: i32, label_y: i32, text: *const u8, text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_group_present(context: *mut NativeContext, screen: *mut c_void) -> i32;
    fn esp32os_lvgl_scene_group_abort(context: *mut NativeContext, screen: *mut c_void) -> i32;
    fn esp32os_lvgl_scene_label_text(
        context: *mut NativeContext, screen: *mut c_void, slot: u32,
        x: i32, y: i32, text: *const u8, text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_label(
        context: *mut NativeContext,
        screen: *mut c_void,
        x: i32,
        y: i32,
        color: u32,
        text: *const u8,
        text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_label_box(
        context: *mut NativeContext,
        screen: *mut c_void,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        color: u32,
        font_size: u32,
        alignment: u32,
        center_y: u32,
        text: *const u8,
        text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_scene_button(
        context: *mut NativeContext,
        screen: *mut c_void,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        id: u32,
        color: u32,
        text: *const u8,
        text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_image_create(
        context: *mut NativeContext,
        width: u32,
        height: u32,
        output: *mut *mut NativeImage,
    ) -> i32;
    fn esp32os_lvgl_image_write(image: *mut NativeImage, offset: u32, bytes: *const u8, length: u32) -> i32;
    fn esp32os_lvgl_image_show(
        context: *mut NativeContext,
        screen: *mut c_void,
        image: *mut NativeImage,
        x: i32,
        y: i32,
    ) -> i32;
    fn esp32os_lvgl_image_destroy(image: *mut NativeImage);
    fn esp32os_lvgl_label_create(
        context: *mut NativeContext,
        x: i32,
        y: i32,
        text: *const u8,
        text_len: u32,
        output: *mut *mut c_void,
    ) -> i32;
    fn esp32os_lvgl_label_set_text(
        context: *mut NativeContext,
        label: *mut c_void,
        text: *const u8,
        text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_button_create(
        context: *mut NativeContext,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        id: u32,
        text: *const u8,
        text_len: u32,
        output: *mut *mut c_void,
    ) -> i32;
    fn esp32os_lvgl_button_set_text(
        context: *mut NativeContext,
        button: *mut c_void,
        text: *const u8,
        text_len: u32,
    ) -> i32;
    fn esp32os_lvgl_take_click(context: *mut NativeContext, id: *mut u32) -> i32;
}

fn status(code: i32) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(Error(code)) }
}

fn text_length(text: &str) -> Result<u32> {
    if text.as_bytes().contains(&0) {
        return Err(Error::INVALID);
    }
    u32::try_from(text.len()).map_err(|_| Error::INVALID)
}

pub struct Lvgl<'app> {
    context: NonNull<NativeContext>,
    _app: PhantomData<&'app ()>,
}

impl<'app> Lvgl<'app> {
    pub fn dimensions(&self) -> (u16, u16) {
        let packed = unsafe { esp32os_lvgl_dimensions(self.context.as_ptr()) };
        ((packed >> 16) as u16, packed as u16)
    }

    pub fn set_redraw_timeout(&self, timeout_ms: u32) -> Result<()> {
        status(unsafe { esp32os_lvgl_set_redraw_timeout(self.context.as_ptr(), timeout_ms) })
    }

    pub fn new(app: &'app App<'_>, title: &str, buffer_lines: u32) -> Result<Self> {
        let mut context = core::ptr::null_mut();
        status(unsafe {
            esp32os_lvgl_create(app.raw_api(), title.as_ptr(), text_length(title)?, buffer_lines, &mut context)
        })?;
        Ok(Self { context: NonNull::new(context).ok_or(Error::INVALID)?, _app: PhantomData })
    }

    pub fn new_direct(app: &'app App<'_>, title: &str, buffer_lines: u32) -> Result<Self> {
        let mut context = core::ptr::null_mut();
        status(unsafe {
            esp32os_lvgl_create_direct(app.raw_api(), title.as_ptr(), text_length(title)?, buffer_lines, &mut context)
        })?;
        Ok(Self { context: NonNull::new(context).ok_or(Error::INVALID)?, _app: PhantomData })
    }

    pub fn new_native(app: &'app App<'_>, title: &str) -> Result<Self> {
        let mut context = core::ptr::null_mut();
        status(unsafe {
            esp32os_lvgl_create_native(app.raw_api(), title.as_ptr(), text_length(title)?, &mut context)
        })?;
        Ok(Self { context: NonNull::new(context).ok_or(Error::INVALID)?, _app: PhantomData })
    }

    pub fn label(&self, x: i32, y: i32, text: &str) -> Result<Label<'_>> {
        let mut object = core::ptr::null_mut();
        status(unsafe {
            esp32os_lvgl_label_create(self.context.as_ptr(), x, y, text.as_ptr(), text_length(text)?, &mut object)
        })?;
        Ok(Label { context: self.context, object: NonNull::new(object).ok_or(Error::INVALID)?, _owner: PhantomData })
    }

    pub fn button(&self, x: i32, y: i32, width: u32, height: u32, id: u32, text: &str) -> Result<Button<'_>> {
        let mut object = core::ptr::null_mut();
        status(unsafe {
            esp32os_lvgl_button_create(
                self.context.as_ptr(),
                x,
                y,
                width,
                height,
                id,
                text.as_ptr(),
                text_length(text)?,
                &mut object,
            )
        })?;
        Ok(Button { context: self.context, object: NonNull::new(object).ok_or(Error::INVALID)?, _owner: PhantomData })
    }

    pub fn run_once(&self, max_wait_ms: u32) -> Result<Event> {
        let mut event = Event::default();
        status(unsafe { esp32os_lvgl_run_once(self.context.as_ptr(), max_wait_ms, &mut event) })?;
        Ok(event)
    }

    pub fn screen(&self) -> Result<Screen<'_>> {
        let mut screen = core::ptr::null_mut();
        status(unsafe { esp32os_lvgl_screen_create(self.context.as_ptr(), &mut screen) })?;
        Ok(Screen { context: self.context, object: NonNull::new(screen).ok_or(Error::INVALID)?, _owner: PhantomData })
    }

    pub fn largest_free(&self) -> u32 {
        unsafe { esp32os_lvgl_largest_free(self.context.as_ptr()) }
    }

    pub fn image(&self, width: u16, height: u16) -> Result<SceneImage<'_>> {
        let mut image = core::ptr::null_mut();
        status(unsafe {
            esp32os_lvgl_image_create(self.context.as_ptr(), u32::from(width), u32::from(height), &mut image)
        })?;
        Ok(SceneImage { context: self.context, image: NonNull::new(image).ok_or(Error::INVALID)?, _owner: PhantomData })
    }

    pub fn take_click(&self) -> Result<Option<u32>> {
        let mut id = 0;
        match unsafe { esp32os_lvgl_take_click(self.context.as_ptr(), &mut id) } {
            0 => Ok(None),
            1 => Ok(Some(id)),
            code => Err(Error(code)),
        }
    }
}

pub struct SceneImage<'lvgl> {
    context: NonNull<NativeContext>,
    image: NonNull<NativeImage>,
    _owner: PhantomData<&'lvgl ()>,
}

impl SceneImage<'_> {
    pub fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<()> {
        let length = u32::try_from(bytes.len()).map_err(|_| Error::INVALID)?;
        status(unsafe { esp32os_lvgl_image_write(self.image.as_ptr(), offset, bytes.as_ptr(), length) })
    }

    pub fn show(&mut self, screen: &Screen<'_>, x: i16, y: i16) -> Result<()> {
        if self.context != screen.context {
            return Err(Error::INVALID);
        }
        status(unsafe {
            esp32os_lvgl_image_show(
                self.context.as_ptr(),
                screen.object.as_ptr(),
                self.image.as_ptr(),
                i32::from(x),
                i32::from(y),
            )
        })
    }
}

impl Drop for SceneImage<'_> {
    fn drop(&mut self) {
        unsafe { esp32os_lvgl_image_destroy(self.image.as_ptr()) };
    }
}

pub struct Screen<'lvgl> {
    context: NonNull<NativeContext>,
    object: NonNull<c_void>,
    _owner: PhantomData<&'lvgl ()>,
}

pub struct ValueControl {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
    pub kind: u8,
    pub color: u32,
    pub track: u32,
    pub value: i16,
}

pub struct ControlPreview<'a> {
    pub slot: u8,
    pub x: i16,
    pub y: i16,
    pub value: i16,
    pub label_x: i16,
    pub label_y: i16,
    pub text: &'a str,
}

pub struct LabelBox {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
    pub color: u32,
    pub font_size: u8,
    pub alignment: u8,
    pub center_y: bool,
}

impl Screen<'_> {
    pub fn show(&self) -> Result<()> {
        status(unsafe { esp32os_lvgl_screen_show(self.context.as_ptr(), self.object.as_ptr()) })
    }

    pub fn clear_scene(&self) -> Result<()> {
        status(unsafe { esp32os_lvgl_scene_clear(self.context.as_ptr(), self.object.as_ptr()) })
    }

    pub fn clear_scene_widgets(&self) -> Result<()> {
        status(unsafe { esp32os_lvgl_scene_clear_widgets(self.context.as_ptr(), self.object.as_ptr()) })
    }

    pub fn scene_rect(&self, x: i16, y: i16, width: u16, height: u16, radius: u16, color: u32) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_rect(
                self.context.as_ptr(),
                self.object.as_ptr(),
                i32::from(x),
                i32::from(y),
                u32::from(width),
                u32::from(height),
                u32::from(radius),
                color,
            )
        })
    }

    pub fn scene_value_control(&self, control: ValueControl) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_value_control(
                self.context.as_ptr(), self.object.as_ptr(), u32::from(control.kind),
                i32::from(control.x), i32::from(control.y), u32::from(control.width), u32::from(control.height),
                control.color, control.track, i32::from(control.value),
            )
        })
    }

    pub fn scene_feedback(&self, kind: u8, x: i16, y: i16, width: u16, height: u16) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_feedback(self.context.as_ptr(), self.object.as_ptr(), u32::from(kind),
                i32::from(x), i32::from(y), u32::from(width), u32::from(height))
        })
    }

    pub fn scene_control_preview(&self, preview: ControlPreview<'_>) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_control_preview(
                self.context.as_ptr(), self.object.as_ptr(), u32::from(preview.slot),
                i32::from(preview.x), i32::from(preview.y), i32::from(preview.value),
                i32::from(preview.label_x), i32::from(preview.label_y), preview.text.as_ptr(), text_length(preview.text)?,
            )
        })
    }

    pub fn scene_rect_batch(&self, rects: &[u8]) -> Result<()> {
        let length = u32::try_from(rects.len()).map_err(|_| Error::INVALID)?;
        status(unsafe {
            esp32os_lvgl_scene_rect_batch(self.context.as_ptr(), self.object.as_ptr(), rects.as_ptr(), length)
        })
    }

    pub fn begin_group(&self, slot: u8, x: i16, y: i16, width: u16, height: u16) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_group_begin(
                self.context.as_ptr(),
                self.object.as_ptr(),
                u32::from(slot),
                i32::from(x),
                i32::from(y),
                u32::from(width),
                u32::from(height),
            )
        })
    }

    pub fn present_group(&self) -> Result<()> {
        status(unsafe { esp32os_lvgl_scene_group_present(self.context.as_ptr(), self.object.as_ptr()) })
    }

    pub fn abort_group(&self) -> Result<()> {
        status(unsafe { esp32os_lvgl_scene_group_abort(self.context.as_ptr(), self.object.as_ptr()) })
    }

    pub fn scene_label_text(&self, slot: u8, x: i16, y: i16, text: &str) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_label_text(
                self.context.as_ptr(), self.object.as_ptr(), u32::from(slot),
                i32::from(x), i32::from(y), text.as_ptr(), text_length(text)?,
            )
        })
    }

    pub fn scene_label(&self, x: i16, y: i16, color: u32, text: &str) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_label(
                self.context.as_ptr(),
                self.object.as_ptr(),
                i32::from(x),
                i32::from(y),
                color,
                text.as_ptr(),
                text_length(text)?,
            )
        })
    }

    pub fn scene_label_box(&self, bounds: LabelBox, text: &str) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_label_box(
                self.context.as_ptr(),
                self.object.as_ptr(),
                i32::from(bounds.x),
                i32::from(bounds.y),
                u32::from(bounds.width),
                u32::from(bounds.height),
                bounds.color,
                u32::from(bounds.font_size),
                u32::from(bounds.alignment),
                u32::from(bounds.center_y),
                text.as_ptr(),
                text_length(text)?,
            )
        })
    }

    pub fn scene_button(&self, x: i16, y: i16, width: u16, height: u16, id: u32, color: u32, text: &str) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_scene_button(
                self.context.as_ptr(),
                self.object.as_ptr(),
                i32::from(x),
                i32::from(y),
                u32::from(width),
                u32::from(height),
                id,
                color,
                text.as_ptr(),
                text_length(text)?,
            )
        })
    }
}

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        unsafe { esp32os_lvgl_screen_destroy(self.context.as_ptr(), self.object.as_ptr()) };
    }
}

impl Drop for Lvgl<'_> {
    fn drop(&mut self) {
        unsafe { esp32os_lvgl_destroy(self.context.as_ptr()) };
    }
}

pub struct Label<'lvgl> {
    context: NonNull<NativeContext>,
    object: NonNull<c_void>,
    _owner: PhantomData<&'lvgl ()>,
}

impl Label<'_> {
    pub fn set_text(&mut self, text: &str) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_label_set_text(self.context.as_ptr(), self.object.as_ptr(), text.as_ptr(), text_length(text)?)
        })
    }
}

pub struct Button<'lvgl> {
    context: NonNull<NativeContext>,
    object: NonNull<c_void>,
    _owner: PhantomData<&'lvgl ()>,
}

impl Button<'_> {
    pub fn set_text(&mut self, text: &str) -> Result<()> {
        status(unsafe {
            esp32os_lvgl_button_set_text(self.context.as_ptr(), self.object.as_ptr(), text.as_ptr(), text_length(text)?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::text_length;

    #[test]
    fn rejects_embedded_nul_before_crossing_the_ffi_boundary() {
        assert!(text_length("a\0b").is_err());
    }

    #[test]
    fn accepts_utf8_text_and_reports_byte_length() {
        assert_eq!(text_length("é").unwrap(), 2);
    }
}
