#![no_std]

pub const SERVICE_ENDPOINT: &str = "esp32os.lvgl";
pub const CLIENT_ENDPOINT: &str = "esp32os.lvgl.client";
pub const SERVICE_APP: &str = "/sys/apps/lvgl-service.eapp";
pub const REQUEST_TIMEOUT_MS: u32 = 5_000;
pub const MAX_TITLE_BYTES: usize = 128;
pub const MAX_STATUS_TEXT_BYTES: usize = 95;

const OPEN_DEMO: u8 = 1;
const OPEN_DART: u8 = 2;
const SET_DEMO_COUNT: u8 = 3;
const UPDATE_DART: u8 = 4;
const CLOSE: u8 = 5;
const OPEN_SCENE: u8 = 6;
const SCENE_CLEAR: u8 = 7;
const SCENE_LABEL: u8 = 8;
const SCENE_BUTTON: u8 = 9;
const IMAGE_BEGIN: u8 = 10;
const IMAGE_WRITE: u8 = 11;
const IMAGE_COMMIT: u8 = 12;
const IMAGE_BEGIN_SLOT: u8 = 13;
const SCENE_CLEAR_WIDGETS: u8 = 14;
const SCENE_ENABLE_TOUCH: u8 = 15;
const SCENE_RECT: u8 = 16;
const SCENE_CLEAR_RELEASED: u8 = 17;
const SCENE_BEGIN_FRAME: u8 = 18;
const SCENE_PRESENT_FRAME: u8 = 19;
const SCENE_ABORT_FRAME: u8 = 20;
const SCENE_LABEL_BOX: u8 = 21;
const SCENE_RECT_BATCH: u8 = 22;
const SCENE_GROUP_BEGIN: u8 = 23;
const SCENE_GROUP_PRESENT: u8 = 24;
const SCENE_GROUP_ABORT: u8 = 25;
const SCENE_POINTER_EVENTS: u8 = 26;
const SCENE_LABEL_TEXT: u8 = 27;
const SCENE_VALUE_CONTROL: u8 = 28;
const SCENE_CONTROL_PREVIEW: u8 = 29;
const SCENE_SIZE: u8 = 30;
const SCENE_FEEDBACK: u8 = 31;
pub const FEEDBACK_RECT: u8 = 0;
pub const FEEDBACK_IGNORE: u8 = 1;
pub const FEEDBACK_SLIDER: u8 = 2;
pub const FEEDBACK_ARC: u8 = 3;
pub const CONTROL_ARC: u8 = 0;
pub const CONTROL_SLIDER: u8 = 1;
pub const SCENE_ROOT: u8 = 255;
pub const RECT_BYTES: usize = 12;
pub const MAX_RECT_BATCH: usize = 128;
pub const MAX_SCENE_GROUPS: u8 = 36;
pub const MAX_SCENE_TEXT_BYTES: usize = 255;
pub const MAX_IMAGE_CHUNK_BYTES: usize = 2042;
pub const MAX_SCENE_IMAGES: u8 = 35;
pub const HATI_FONT: u8 = 0x80;

pub const EVENT_CLICK: u8 = 1;
pub const EVENT_CLOSED: u8 = 2;
pub const EVENT_TOUCH: u8 = 3;
pub const EVENT_POINTER: u8 = 4;
pub const MAX_EVENT_BYTES: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PointerPhase {
    Press = 1,
    Move = 2,
    Release = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DartState<'a> {
    pub scores: [u16; 6],
    pub players: u8,
    pub current: u8,
    pub multiplier: u8,
    pub dart_count: u8,
    pub double_out: bool,
    pub over: bool,
    pub darts: [u8; 3],
    pub doubles: [bool; 3],
    pub choosing: bool,
    pub notice: &'a str,
    pub warning: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

impl ValueControl {
    fn valid(self) -> bool {
        self.width >= 12 && self.width <= 32767 && self.height >= 2 && self.height <= 32767
            && matches!(self.value, -1..=1000)
            && (self.kind == CONTROL_SLIDER || self.kind == CONTROL_ARC && self.width == self.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlPreview<'a> {
    pub slot: u8,
    pub x: i16,
    pub y: i16,
    pub value: i16,
    pub label_x: i16,
    pub label_y: i16,
    pub text: &'a str,
}

impl LabelBox {
    fn valid(self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= 32767
            && self.height <= 32767
            && (matches!(self.font_size, 14 | 20 | 28) || matches!(self.font_size, 0x8e | 0x94 | 0x9c | 0xa0))
            && self.alignment <= 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    OpenDemo { title: &'a str },
    OpenDart { title: &'a str },
    OpenScene { title: &'a str },
    SetDemoCount(u32),
    UpdateDart(DartState<'a>),
    SceneClear,
    SceneSize,
    SceneClearReleased,
    SceneBeginFrame,
    ScenePresentFrame,
    SceneAbortFrame,
    SceneClearWidgets,
    SceneEnableTouch,
    ScenePointerEvents { enabled: bool },
    SceneLabelText { slot: u8, x: i16, y: i16, text: &'a str },
    SceneValueControl(ValueControl),
    SceneFeedback { kind: u8, x: i16, y: i16, width: u16, height: u16 },
    SceneControlPreview(ControlPreview<'a>),
    SceneRect { x: i16, y: i16, width: u16, height: u16, radius: u16, color: u32 },
    SceneRectBatch(&'a [u8]),
    SceneGroupBegin { slot: u8, x: i16, y: i16, width: u16, height: u16 },
    SceneGroupPresent,
    SceneGroupAbort,
    SceneLabel { x: i16, y: i16, color: u32, text: &'a str },
    SceneLabelBox { bounds: LabelBox, text: &'a str },
    SceneButton { x: i16, y: i16, width: u16, height: u16, id: u32, color: u32, text: &'a str },
    ImageBegin { x: i16, y: i16, width: u16, height: u16 },
    ImageBeginSlot { slot: u8, x: i16, y: i16, width: u16, height: u16 },
    ImageWrite { offset: u32, bytes: &'a [u8] },
    ImageCommit,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceEvent {
    Click(u32),
    Closed,
    Touch,
    Pointer { phase: PointerPhase, x: i32, y: i32, buttons: u32 },
}

pub fn encode_open<'a>(output: &'a mut [u8], dart: bool, title: &str) -> Result<&'a [u8], WireError> {
    encode_open_kind(output, if dart { OPEN_DART } else { OPEN_DEMO }, title)
}

pub fn encode_open_scene<'a>(output: &'a mut [u8], title: &str) -> Result<&'a [u8], WireError> {
    encode_open_kind(output, OPEN_SCENE, title)
}

fn encode_open_kind<'a>(output: &'a mut [u8], kind: u8, title: &str) -> Result<&'a [u8], WireError> {
    if title.is_empty() || title.len() > MAX_TITLE_BYTES || title.as_bytes().contains(&0) {
        return Err(WireError::Invalid);
    }
    let length = 3usize.checked_add(title.len()).ok_or(WireError::Invalid)?;
    if output.len() < length {
        return Err(WireError::Invalid);
    }
    output[0] = kind;
    output[1..3].copy_from_slice(&(title.len() as u16).to_le_bytes());
    output[3..length].copy_from_slice(title.as_bytes());
    Ok(&output[..length])
}

pub fn encode_scene_clear(output: &mut [u8]) -> Result<&[u8], WireError> {
    let first = output.first_mut().ok_or(WireError::Invalid)?;
    *first = SCENE_CLEAR;
    Ok(&output[..1])
}

pub fn encode_scene_clear_released(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = SCENE_CLEAR_RELEASED;
    Ok(&output[..1])
}

pub fn encode_scene_begin_frame(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = SCENE_BEGIN_FRAME;
    Ok(&output[..1])
}

pub fn encode_scene_present_frame(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = SCENE_PRESENT_FRAME;
    Ok(&output[..1])
}

pub fn encode_scene_abort_frame(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = SCENE_ABORT_FRAME;
    Ok(&output[..1])
}

pub fn encode_scene_clear_widgets(output: &mut [u8]) -> Result<&[u8], WireError> {
    let first = output.first_mut().ok_or(WireError::Invalid)?;
    *first = SCENE_CLEAR_WIDGETS;
    Ok(&output[..1])
}

pub fn encode_scene_enable_touch(output: &mut [u8]) -> Result<&[u8], WireError> {
    let first = output.first_mut().ok_or(WireError::Invalid)?;
    *first = SCENE_ENABLE_TOUCH;
    Ok(&output[..1])
}

pub fn encode_scene_pointer_events(output: &mut [u8], enabled: bool) -> Result<&[u8], WireError> {
    let output = output.get_mut(..2).ok_or(WireError::Invalid)?;
    output.copy_from_slice(&[SCENE_POINTER_EVENTS, u8::from(enabled)]);
    Ok(output)
}

pub fn encode_scene_label_text<'a>(
    output: &'a mut [u8], slot: u8, x: i16, y: i16, text: &str,
) -> Result<&'a [u8], WireError> {
    if slot != SCENE_ROOT && slot >= MAX_SCENE_GROUPS {
        return Err(WireError::Invalid);
    }
    let length = scene_text_length(output.len(), 7, text)?;
    output[0] = SCENE_LABEL_TEXT;
    output[1] = slot;
    output[2..4].copy_from_slice(&x.to_le_bytes());
    output[4..6].copy_from_slice(&y.to_le_bytes());
    output[6] = text.len() as u8;
    output[7..length].copy_from_slice(text.as_bytes());
    Ok(&output[..length])
}

pub fn encode_scene_value_control(output: &mut [u8], control: ValueControl) -> Result<&[u8], WireError> {
    if !control.valid() { return Err(WireError::Invalid); }
    let output = output.get_mut(..20).ok_or(WireError::Invalid)?;
    output[0] = SCENE_VALUE_CONTROL;
    output[1] = control.kind;
    output[2..4].copy_from_slice(&control.x.to_le_bytes());
    output[4..6].copy_from_slice(&control.y.to_le_bytes());
    output[6..8].copy_from_slice(&control.width.to_le_bytes());
    output[8..10].copy_from_slice(&control.height.to_le_bytes());
    output[10..14].copy_from_slice(&control.color.to_le_bytes());
    output[14..18].copy_from_slice(&control.track.to_le_bytes());
    output[18..20].copy_from_slice(&control.value.to_le_bytes());
    Ok(output)
}

pub fn encode_scene_feedback(
    output: &mut [u8], kind: u8, x: i16, y: i16, width: u16, height: u16,
) -> Result<&[u8], WireError> {
    if kind > FEEDBACK_ARC || width == 0 || height == 0 || width > 32767 || height > 32767 {
        return Err(WireError::Invalid);
    }
    let output = output.get_mut(..10).ok_or(WireError::Invalid)?;
    output[0] = SCENE_FEEDBACK;
    output[1] = kind;
    output[2..4].copy_from_slice(&x.to_le_bytes());
    output[4..6].copy_from_slice(&y.to_le_bytes());
    output[6..8].copy_from_slice(&width.to_le_bytes());
    output[8..10].copy_from_slice(&height.to_le_bytes());
    Ok(output)
}

pub fn encode_scene_control_preview<'a>(
    output: &'a mut [u8], preview: ControlPreview<'_>,
) -> Result<&'a [u8], WireError> {
    if (preview.slot != SCENE_ROOT && preview.slot >= MAX_SCENE_GROUPS) || !(0..=1000).contains(&preview.value) {
        return Err(WireError::Invalid);
    }
    let length = scene_text_length(output.len(), 13, preview.text)?;
    output[0] = SCENE_CONTROL_PREVIEW;
    output[1] = preview.slot;
    output[2..4].copy_from_slice(&preview.x.to_le_bytes());
    output[4..6].copy_from_slice(&preview.y.to_le_bytes());
    output[6..8].copy_from_slice(&preview.value.to_le_bytes());
    output[8..10].copy_from_slice(&preview.label_x.to_le_bytes());
    output[10..12].copy_from_slice(&preview.label_y.to_le_bytes());
    output[12] = preview.text.len() as u8;
    output[13..length].copy_from_slice(preview.text.as_bytes());
    Ok(&output[..length])
}

pub fn encode_scene_rect(
    output: &mut [u8],
    x: i16,
    y: i16,
    width: u16,
    height: u16,
    radius: u16,
    color: u32,
) -> Result<&[u8], WireError> {
    if output.len() < 15 || width == 0 || height == 0 || radius > width.min(height) / 2 {
        return Err(WireError::Invalid);
    }
    output[0] = SCENE_RECT;
    output[1..3].copy_from_slice(&x.to_le_bytes());
    output[3..5].copy_from_slice(&y.to_le_bytes());
    output[5..7].copy_from_slice(&width.to_le_bytes());
    output[7..9].copy_from_slice(&height.to_le_bytes());
    output[9..11].copy_from_slice(&radius.to_le_bytes());
    output[11..15].copy_from_slice(&color.to_le_bytes());
    Ok(&output[..15])
}

pub fn encode_scene_rect_batch<'a>(output: &'a mut [u8], rects: &[Rect]) -> Result<&'a [u8], WireError> {
    if rects.is_empty() || rects.len() > MAX_RECT_BATCH || output.len() < 1 + rects.len() * RECT_BYTES {
        return Err(WireError::Invalid);
    }
    output[0] = SCENE_RECT_BATCH;
    for (rect, bytes) in rects.iter().zip(output[1..].chunks_exact_mut(RECT_BYTES)) {
        if rect.width == 0 || rect.height == 0 || rect.width > 32767 || rect.height > 32767 {
            return Err(WireError::Invalid);
        }
        bytes[0..2].copy_from_slice(&rect.x.to_le_bytes());
        bytes[2..4].copy_from_slice(&rect.y.to_le_bytes());
        bytes[4..6].copy_from_slice(&rect.width.to_le_bytes());
        bytes[6..8].copy_from_slice(&rect.height.to_le_bytes());
        bytes[8..12].copy_from_slice(&rect.color.to_le_bytes());
    }
    Ok(&output[..1 + rects.len() * RECT_BYTES])
}

pub fn encode_scene_group_begin(
    output: &mut [u8],
    slot: u8,
    x: i16,
    y: i16,
    width: u16,
    height: u16,
) -> Result<&[u8], WireError> {
    if output.len() < 10 || slot >= MAX_SCENE_GROUPS || width == 0 || height == 0 || width > 32767 || height > 32767 {
        return Err(WireError::Invalid);
    }
    output[0] = SCENE_GROUP_BEGIN;
    output[1] = slot;
    output[2..4].copy_from_slice(&x.to_le_bytes());
    output[4..6].copy_from_slice(&y.to_le_bytes());
    output[6..8].copy_from_slice(&width.to_le_bytes());
    output[8..10].copy_from_slice(&height.to_le_bytes());
    Ok(&output[..10])
}

pub fn encode_scene_group_present(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = SCENE_GROUP_PRESENT;
    Ok(&output[..1])
}

pub fn encode_scene_group_abort(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = SCENE_GROUP_ABORT;
    Ok(&output[..1])
}

pub fn encode_image_begin(output: &mut [u8], x: i16, y: i16, width: u16, height: u16) -> Result<&[u8], WireError> {
    if output.len() < 9 || width == 0 || height == 0 {
        return Err(WireError::Invalid);
    }
    output[0] = IMAGE_BEGIN;
    output[1..3].copy_from_slice(&x.to_le_bytes());
    output[3..5].copy_from_slice(&y.to_le_bytes());
    output[5..7].copy_from_slice(&width.to_le_bytes());
    output[7..9].copy_from_slice(&height.to_le_bytes());
    Ok(&output[..9])
}

pub fn encode_image_begin_slot(
    output: &mut [u8],
    slot: u8,
    x: i16,
    y: i16,
    width: u16,
    height: u16,
) -> Result<&[u8], WireError> {
    if output.len() < 10 || slot >= MAX_SCENE_IMAGES {
        return Err(WireError::Invalid);
    }
    encode_image_begin(&mut output[1..], x, y, width, height)?;
    output[0] = IMAGE_BEGIN_SLOT;
    output[1] = slot;
    Ok(&output[..10])
}

pub fn encode_image_write<'a>(output: &'a mut [u8], offset: u32, bytes: &[u8]) -> Result<&'a [u8], WireError> {
    if bytes.is_empty()
        || bytes.len() > MAX_IMAGE_CHUNK_BYTES
        || bytes.len() % 2 != 0
        || offset % 2 != 0
        || output.len() < 5 + bytes.len()
    {
        return Err(WireError::Invalid);
    }
    output[0] = IMAGE_WRITE;
    output[1..5].copy_from_slice(&offset.to_le_bytes());
    output[5..5 + bytes.len()].copy_from_slice(bytes);
    Ok(&output[..5 + bytes.len()])
}

pub fn encode_image_commit(output: &mut [u8]) -> Result<&[u8], WireError> {
    *output.first_mut().ok_or(WireError::Invalid)? = IMAGE_COMMIT;
    Ok(&output[..1])
}

pub fn encode_scene_label<'a>(
    output: &'a mut [u8],
    x: i16,
    y: i16,
    color: u32,
    text: &str,
) -> Result<&'a [u8], WireError> {
    let length = scene_text_length(output.len(), 10, text)?;
    output[0] = SCENE_LABEL;
    output[1..3].copy_from_slice(&x.to_le_bytes());
    output[3..5].copy_from_slice(&y.to_le_bytes());
    output[5..9].copy_from_slice(&color.to_le_bytes());
    output[9] = text.len() as u8;
    output[10..length].copy_from_slice(text.as_bytes());
    Ok(&output[..length])
}

pub fn encode_scene_label_box<'a>(output: &'a mut [u8], bounds: LabelBox, text: &str) -> Result<&'a [u8], WireError> {
    if !bounds.valid() {
        return Err(WireError::Invalid);
    }
    let length = scene_text_length(output.len(), 17, text)?;
    output[0] = SCENE_LABEL_BOX;
    output[1..3].copy_from_slice(&bounds.x.to_le_bytes());
    output[3..5].copy_from_slice(&bounds.y.to_le_bytes());
    output[5..7].copy_from_slice(&bounds.width.to_le_bytes());
    output[7..9].copy_from_slice(&bounds.height.to_le_bytes());
    output[9..13].copy_from_slice(&bounds.color.to_le_bytes());
    output[13] = bounds.font_size;
    output[14] = bounds.alignment;
    output[15] = u8::from(bounds.center_y);
    output[16] = text.len() as u8;
    output[17..length].copy_from_slice(text.as_bytes());
    Ok(&output[..length])
}

pub fn encode_scene_button<'a>(
    output: &'a mut [u8],
    x: i16,
    y: i16,
    width: u16,
    height: u16,
    id: u32,
    color: u32,
    text: &str,
) -> Result<&'a [u8], WireError> {
    if width == 0 || height == 0 {
        return Err(WireError::Invalid);
    }
    let length = scene_text_length(output.len(), 18, text)?;
    output[0] = SCENE_BUTTON;
    output[1..3].copy_from_slice(&x.to_le_bytes());
    output[3..5].copy_from_slice(&y.to_le_bytes());
    output[5..7].copy_from_slice(&width.to_le_bytes());
    output[7..9].copy_from_slice(&height.to_le_bytes());
    output[9..13].copy_from_slice(&id.to_le_bytes());
    output[13..17].copy_from_slice(&color.to_le_bytes());
    output[17] = text.len() as u8;
    output[18..length].copy_from_slice(text.as_bytes());
    Ok(&output[..length])
}

fn scene_text_length(capacity: usize, header: usize, text: &str) -> Result<usize, WireError> {
    if text.len() > MAX_SCENE_TEXT_BYTES || text.as_bytes().contains(&0) {
        return Err(WireError::Invalid);
    }
    let length = header + text.len();
    if capacity < length {
        return Err(WireError::Invalid);
    }
    Ok(length)
}

fn scene_text(data: &[u8], length_index: usize) -> Result<&str, WireError> {
    let length = *data.get(length_index).ok_or(WireError::Invalid)? as usize;
    let bytes = data.get(length_index + 1..).ok_or(WireError::Invalid)?;
    if bytes.len() != length || bytes.contains(&0) {
        return Err(WireError::Invalid);
    }
    core::str::from_utf8(bytes).map_err(|_| WireError::Invalid)
}

pub fn encode_demo_count(output: &mut [u8], count: u32) -> Result<&[u8], WireError> {
    if output.len() < 5 {
        return Err(WireError::Invalid);
    }
    output[0] = SET_DEMO_COUNT;
    output[1..5].copy_from_slice(&count.to_le_bytes());
    Ok(&output[..5])
}

pub fn encode_dart_state<'a>(output: &'a mut [u8], state: &DartState<'_>) -> Result<&'a [u8], WireError> {
    if state.notice.len() > MAX_STATUS_TEXT_BYTES
        || state.warning.len() > MAX_STATUS_TEXT_BYTES
        || state.notice.as_bytes().contains(&0)
        || state.warning.as_bytes().contains(&0)
    {
        return Err(WireError::Invalid);
    }
    let length = 30usize
        .checked_add(state.notice.len())
        .and_then(|length| length.checked_add(state.warning.len()))
        .ok_or(WireError::Invalid)?;
    if output.len() < length {
        return Err(WireError::Invalid);
    }
    output[0] = UPDATE_DART;
    let mut offset = 1;
    for score in state.scores {
        output[offset..offset + 2].copy_from_slice(&score.to_le_bytes());
        offset += 2;
    }
    output[offset..offset + 6].copy_from_slice(&[
        state.players,
        state.current,
        state.multiplier,
        state.dart_count,
        u8::from(state.double_out),
        u8::from(state.over),
    ]);
    offset += 6;
    output[offset..offset + 3].copy_from_slice(&state.darts);
    offset += 3;
    for double in state.doubles {
        output[offset] = u8::from(double);
        offset += 1;
    }
    output[offset] = u8::from(state.choosing);
    offset += 1;
    output[offset..offset + 2].copy_from_slice(&(state.notice.len() as u16).to_le_bytes());
    output[offset + 2..offset + 4].copy_from_slice(&(state.warning.len() as u16).to_le_bytes());
    offset += 4;
    output[offset..offset + state.notice.len()].copy_from_slice(state.notice.as_bytes());
    offset += state.notice.len();
    output[offset..offset + state.warning.len()].copy_from_slice(state.warning.as_bytes());
    Ok(&output[..length])
}

pub fn encode_close(output: &mut [u8]) -> Result<&[u8], WireError> {
    if output.is_empty() {
        return Err(WireError::Invalid);
    }
    output[0] = CLOSE;
    Ok(&output[..1])
}

pub fn decode_request(data: &[u8]) -> Result<Request<'_>, WireError> {
    let (&operation, body) = data.split_first().ok_or(WireError::Invalid)?;
    match operation {
        OPEN_DEMO | OPEN_DART | OPEN_SCENE => {
            if body.len() < 2 {
                return Err(WireError::Invalid);
            }
            let title_len = u16::from_le_bytes([body[0], body[1]]) as usize;
            if title_len == 0 || title_len > MAX_TITLE_BYTES || body.len() != title_len + 2 {
                return Err(WireError::Invalid);
            }
            let title = core::str::from_utf8(&body[2..]).map_err(|_| WireError::Invalid)?;
            if title.as_bytes().contains(&0) {
                return Err(WireError::Invalid);
            }
            Ok(match operation {
                OPEN_DART => Request::OpenDart { title },
                OPEN_SCENE => Request::OpenScene { title },
                _ => Request::OpenDemo { title },
            })
        }
        SCENE_CLEAR if body.is_empty() => Ok(Request::SceneClear),
        SCENE_SIZE if body.is_empty() => Ok(Request::SceneSize),
        SCENE_CLEAR_RELEASED if body.is_empty() => Ok(Request::SceneClearReleased),
        SCENE_BEGIN_FRAME if body.is_empty() => Ok(Request::SceneBeginFrame),
        SCENE_PRESENT_FRAME if body.is_empty() => Ok(Request::ScenePresentFrame),
        SCENE_ABORT_FRAME if body.is_empty() => Ok(Request::SceneAbortFrame),
        SCENE_CLEAR_WIDGETS if body.is_empty() => Ok(Request::SceneClearWidgets),
        SCENE_ENABLE_TOUCH if body.is_empty() => Ok(Request::SceneEnableTouch),
        SCENE_POINTER_EVENTS if body.len() == 1 => {
            Ok(Request::ScenePointerEvents { enabled: bool_byte(body[0])? })
        }
        SCENE_LABEL_TEXT if body.len() >= 6 && (body[0] == SCENE_ROOT || body[0] < MAX_SCENE_GROUPS) => {
            Ok(Request::SceneLabelText {
                slot: body[0],
                x: i16::from_le_bytes([body[1], body[2]]),
                y: i16::from_le_bytes([body[3], body[4]]),
                text: scene_text(body, 5)?,
            })
        }
        SCENE_FEEDBACK if body.len() == 9 => {
            let kind = body[0];
            let x = i16::from_le_bytes([body[1], body[2]]);
            let y = i16::from_le_bytes([body[3], body[4]]);
            let width = u16::from_le_bytes([body[5], body[6]]);
            let height = u16::from_le_bytes([body[7], body[8]]);
            if kind > FEEDBACK_ARC || width == 0 || height == 0 || width > 32767 || height > 32767 {
                return Err(WireError::Invalid);
            }
            Ok(Request::SceneFeedback { kind, x, y, width, height })
        }
        SCENE_VALUE_CONTROL if body.len() == 19 => {
            let control = ValueControl {
                kind: body[0],
                x: i16::from_le_bytes([body[1], body[2]]),
                y: i16::from_le_bytes([body[3], body[4]]),
                width: u16::from_le_bytes([body[5], body[6]]),
                height: u16::from_le_bytes([body[7], body[8]]),
                color: u32::from_le_bytes(body[9..13].try_into().map_err(|_| WireError::Invalid)?),
                track: u32::from_le_bytes(body[13..17].try_into().map_err(|_| WireError::Invalid)?),
                value: i16::from_le_bytes([body[17], body[18]]),
            };
            if !control.valid() { return Err(WireError::Invalid); }
            Ok(Request::SceneValueControl(control))
        }
        SCENE_CONTROL_PREVIEW if body.len() >= 12 && (body[0] == SCENE_ROOT || body[0] < MAX_SCENE_GROUPS) => {
            let value = i16::from_le_bytes([body[5], body[6]]);
            if !(0..=1000).contains(&value) { return Err(WireError::Invalid); }
            Ok(Request::SceneControlPreview(ControlPreview {
                slot: body[0],
                x: i16::from_le_bytes([body[1], body[2]]),
                y: i16::from_le_bytes([body[3], body[4]]),
                value,
                label_x: i16::from_le_bytes([body[7], body[8]]),
                label_y: i16::from_le_bytes([body[9], body[10]]),
                text: scene_text(body, 11)?,
            }))
        }
        SCENE_GROUP_BEGIN if body.len() == 9 => {
            let slot = body[0];
            let width = u16::from_le_bytes([body[5], body[6]]);
            let height = u16::from_le_bytes([body[7], body[8]]);
            if slot >= MAX_SCENE_GROUPS || width == 0 || height == 0 || width > 32767 || height > 32767 {
                return Err(WireError::Invalid);
            }
            Ok(Request::SceneGroupBegin {
                slot,
                x: i16::from_le_bytes([body[1], body[2]]),
                y: i16::from_le_bytes([body[3], body[4]]),
                width,
                height,
            })
        }
        SCENE_GROUP_PRESENT if body.is_empty() => Ok(Request::SceneGroupPresent),
        SCENE_GROUP_ABORT if body.is_empty() => Ok(Request::SceneGroupAbort),
        SCENE_RECT_BATCH
            if !body.is_empty() && body.len() <= MAX_RECT_BATCH * RECT_BYTES && body.len() % RECT_BYTES == 0 =>
        {
            for rect in body.chunks_exact(RECT_BYTES) {
                let width = u16::from_le_bytes([rect[4], rect[5]]);
                let height = u16::from_le_bytes([rect[6], rect[7]]);
                if width == 0 || height == 0 || width > 32767 || height > 32767 {
                    return Err(WireError::Invalid);
                }
            }
            Ok(Request::SceneRectBatch(body))
        }
        SCENE_RECT if body.len() == 14 => {
            let width = u16::from_le_bytes([body[4], body[5]]);
            let height = u16::from_le_bytes([body[6], body[7]]);
            let radius = u16::from_le_bytes([body[8], body[9]]);
            if width == 0 || height == 0 || radius > width.min(height) / 2 {
                return Err(WireError::Invalid);
            }
            Ok(Request::SceneRect {
                x: i16::from_le_bytes([body[0], body[1]]),
                y: i16::from_le_bytes([body[2], body[3]]),
                width,
                height,
                radius,
                color: u32::from_le_bytes([body[10], body[11], body[12], body[13]]),
            })
        }
        IMAGE_BEGIN if body.len() == 8 => {
            let width = u16::from_le_bytes(body[4..6].try_into().map_err(|_| WireError::Invalid)?);
            let height = u16::from_le_bytes(body[6..8].try_into().map_err(|_| WireError::Invalid)?);
            if width == 0 || height == 0 {
                return Err(WireError::Invalid);
            }
            Ok(Request::ImageBegin {
                x: i16::from_le_bytes(body[0..2].try_into().map_err(|_| WireError::Invalid)?),
                y: i16::from_le_bytes(body[2..4].try_into().map_err(|_| WireError::Invalid)?),
                width,
                height,
            })
        }
        IMAGE_BEGIN_SLOT if body.len() == 9 && body[0] < MAX_SCENE_IMAGES => {
            let width = u16::from_le_bytes(body[5..7].try_into().map_err(|_| WireError::Invalid)?);
            let height = u16::from_le_bytes(body[7..9].try_into().map_err(|_| WireError::Invalid)?);
            if width == 0 || height == 0 {
                return Err(WireError::Invalid);
            }
            Ok(Request::ImageBeginSlot {
                slot: body[0],
                x: i16::from_le_bytes(body[1..3].try_into().map_err(|_| WireError::Invalid)?),
                y: i16::from_le_bytes(body[3..5].try_into().map_err(|_| WireError::Invalid)?),
                width,
                height,
            })
        }
        IMAGE_WRITE if body.len() >= 6 && body.len() <= 4 + MAX_IMAGE_CHUNK_BYTES => {
            let offset = u32::from_le_bytes(body[..4].try_into().map_err(|_| WireError::Invalid)?);
            if offset % 2 != 0 || (body.len() - 4) % 2 != 0 {
                return Err(WireError::Invalid);
            }
            Ok(Request::ImageWrite { offset, bytes: &body[4..] })
        }
        IMAGE_COMMIT if body.is_empty() => Ok(Request::ImageCommit),
        SCENE_LABEL if body.len() >= 9 => Ok(Request::SceneLabel {
            x: i16::from_le_bytes(body[0..2].try_into().map_err(|_| WireError::Invalid)?),
            y: i16::from_le_bytes(body[2..4].try_into().map_err(|_| WireError::Invalid)?),
            color: u32::from_le_bytes(body[4..8].try_into().map_err(|_| WireError::Invalid)?),
            text: scene_text(body, 8)?,
        }),
        SCENE_LABEL_BOX if body.len() >= 16 => {
            if body[14] > 1 {
                return Err(WireError::Invalid);
            }
            let bounds = LabelBox {
                x: i16::from_le_bytes(body[0..2].try_into().map_err(|_| WireError::Invalid)?),
                y: i16::from_le_bytes(body[2..4].try_into().map_err(|_| WireError::Invalid)?),
                width: u16::from_le_bytes(body[4..6].try_into().map_err(|_| WireError::Invalid)?),
                height: u16::from_le_bytes(body[6..8].try_into().map_err(|_| WireError::Invalid)?),
                color: u32::from_le_bytes(body[8..12].try_into().map_err(|_| WireError::Invalid)?),
                font_size: body[12],
                alignment: body[13],
                center_y: body[14] != 0,
            };
            if !bounds.valid() {
                return Err(WireError::Invalid);
            }
            Ok(Request::SceneLabelBox { bounds, text: scene_text(body, 15)? })
        }
        SCENE_BUTTON if body.len() >= 17 => {
            let width = u16::from_le_bytes(body[4..6].try_into().map_err(|_| WireError::Invalid)?);
            let height = u16::from_le_bytes(body[6..8].try_into().map_err(|_| WireError::Invalid)?);
            if width == 0 || height == 0 {
                return Err(WireError::Invalid);
            }
            Ok(Request::SceneButton {
                x: i16::from_le_bytes(body[0..2].try_into().map_err(|_| WireError::Invalid)?),
                y: i16::from_le_bytes(body[2..4].try_into().map_err(|_| WireError::Invalid)?),
                width,
                height,
                id: u32::from_le_bytes(body[8..12].try_into().map_err(|_| WireError::Invalid)?),
                color: u32::from_le_bytes(body[12..16].try_into().map_err(|_| WireError::Invalid)?),
                text: scene_text(body, 16)?,
            })
        }
        SET_DEMO_COUNT if body.len() == 4 => {
            Ok(Request::SetDemoCount(u32::from_le_bytes(body.try_into().map_err(|_| WireError::Invalid)?)))
        }
        UPDATE_DART => decode_dart_state(body).map(Request::UpdateDart),
        CLOSE if body.is_empty() => Ok(Request::Close),
        _ => Err(WireError::Invalid),
    }
}

fn decode_dart_state(body: &[u8]) -> Result<DartState<'_>, WireError> {
    if body.len() < 29 {
        return Err(WireError::Invalid);
    }
    let mut offset = 0;
    let mut scores = [0; 6];
    for score in &mut scores {
        *score = u16::from_le_bytes([body[offset], body[offset + 1]]);
        offset += 2;
    }
    let players = body[offset];
    let current = body[offset + 1];
    let multiplier = body[offset + 2];
    let dart_count = body[offset + 3];
    let double_out = bool_byte(body[offset + 4])?;
    let over = bool_byte(body[offset + 5])?;
    offset += 6;
    let darts = [body[offset], body[offset + 1], body[offset + 2]];
    offset += 3;
    let doubles = [bool_byte(body[offset])?, bool_byte(body[offset + 1])?, bool_byte(body[offset + 2])?];
    let choosing = bool_byte(body[offset + 3])?;
    offset += 4;
    let notice_len = u16::from_le_bytes([body[offset], body[offset + 1]]) as usize;
    let warning_len = u16::from_le_bytes([body[offset + 2], body[offset + 3]]) as usize;
    offset += 4;
    if notice_len > MAX_STATUS_TEXT_BYTES
        || warning_len > MAX_STATUS_TEXT_BYTES
        || body.len() != offset + notice_len + warning_len
    {
        return Err(WireError::Invalid);
    }
    let notice_bytes = &body[offset..offset + notice_len];
    let warning_bytes = &body[offset + notice_len..];
    if notice_bytes.contains(&0) || warning_bytes.contains(&0) {
        return Err(WireError::Invalid);
    }
    let notice = core::str::from_utf8(notice_bytes).map_err(|_| WireError::Invalid)?;
    let warning = core::str::from_utf8(warning_bytes).map_err(|_| WireError::Invalid)?;
    Ok(DartState {
        scores,
        players,
        current,
        multiplier,
        dart_count,
        double_out,
        over,
        darts,
        doubles,
        choosing,
        notice,
        warning,
    })
}

fn bool_byte(value: u8) -> Result<bool, WireError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(WireError::Invalid),
    }
}

pub fn encode_scene_size(output: &mut [u8]) -> Result<&[u8], WireError> {
    let output = output.get_mut(..1).ok_or(WireError::Invalid)?;
    output[0] = SCENE_SIZE;
    Ok(output)
}

pub fn encode_reply(output: &mut [u8], status: i32) -> Result<&[u8], WireError> {
    if output.len() < 4 {
        return Err(WireError::Invalid);
    }
    output[..4].copy_from_slice(&status.to_le_bytes());
    Ok(&output[..4])
}

pub fn decode_reply(data: &[u8]) -> Result<i32, WireError> {
    if data.len() != 4 {
        return Err(WireError::Invalid);
    }
    Ok(i32::from_le_bytes(data.try_into().map_err(|_| WireError::Invalid)?))
}

pub fn encode_event(output: &mut [u8], event: ServiceEvent) -> Result<&[u8], WireError> {
    if let ServiceEvent::Pointer { phase, x, y, buttons } = event {
        if (phase == PointerPhase::Release) != (buttons == 0) {
            return Err(WireError::Invalid);
        }
        let output = output.get_mut(..MAX_EVENT_BYTES).ok_or(WireError::Invalid)?;
        output[..2].copy_from_slice(&[EVENT_POINTER, phase as u8]);
        output[2..6].copy_from_slice(&x.to_le_bytes());
        output[6..10].copy_from_slice(&y.to_le_bytes());
        output[10..14].copy_from_slice(&buttons.to_le_bytes());
        return Ok(output);
    }
    if output.len() < 5 {
        return Err(WireError::Invalid);
    }
    let (kind, value) = match event {
        ServiceEvent::Click(id) => (EVENT_CLICK, id),
        ServiceEvent::Closed => (EVENT_CLOSED, 0),
        ServiceEvent::Touch => (EVENT_TOUCH, 0),
        ServiceEvent::Pointer { .. } => return Err(WireError::Invalid),
    };
    output[0] = kind;
    output[1..5].copy_from_slice(&value.to_le_bytes());
    Ok(&output[..5])
}

pub fn decode_event(data: &[u8]) -> Result<ServiceEvent, WireError> {
    if data.first() == Some(&EVENT_POINTER) {
        if data.len() != MAX_EVENT_BYTES {
            return Err(WireError::Invalid);
        }
        let phase = match data[1] {
            1 => PointerPhase::Press,
            2 => PointerPhase::Move,
            3 => PointerPhase::Release,
            _ => return Err(WireError::Invalid),
        };
        let x = i32::from_le_bytes(data[2..6].try_into().map_err(|_| WireError::Invalid)?);
        let y = i32::from_le_bytes(data[6..10].try_into().map_err(|_| WireError::Invalid)?);
        let buttons = u32::from_le_bytes(data[10..14].try_into().map_err(|_| WireError::Invalid)?);
        if (phase == PointerPhase::Release) != (buttons == 0) {
            return Err(WireError::Invalid);
        }
        return Ok(ServiceEvent::Pointer { phase, x, y, buttons });
    }
    if data.len() != 5 {
        return Err(WireError::Invalid);
    }
    let value = u32::from_le_bytes(data[1..5].try_into().map_err(|_| WireError::Invalid)?);
    match data[0] {
        EVENT_CLICK => Ok(ServiceEvent::Click(value)),
        EVENT_CLOSED if value == 0 => Ok(ServiceEvent::Closed),
        EVENT_TOUCH if value == 0 => Ok(ServiceEvent::Touch),
        _ => Err(WireError::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_regions_round_trip_and_reject_invalid_geometry() {
        let mut bytes = [0; 10];
        for kind in FEEDBACK_RECT..=FEEDBACK_ARC {
            let frame = encode_scene_feedback(&mut bytes, kind, -3, 5, 200, 12).unwrap();
            assert_eq!(decode_request(frame), Ok(Request::SceneFeedback {
                kind, x: -3, y: 5, width: 200, height: 12,
            }));
            assert_eq!(decode_request(&frame[..9]), Err(WireError::Invalid));
        }
        assert_eq!(encode_scene_feedback(&mut bytes, 4, 0, 0, 1, 1), Err(WireError::Invalid));
        assert_eq!(encode_scene_feedback(&mut bytes, 0, 0, 0, 0, 1), Err(WireError::Invalid));
    }

    #[test]
    fn value_controls_and_atomic_previews_validate_geometry_and_payload() {
        let mut bytes = [0; 300];
        for kind in [CONTROL_ARC, CONTROL_SLIDER] {
            let control = ValueControl {
                kind, x: -20, y: 30, width: 200, height: if kind == CONTROL_ARC { 200 } else { 12 },
                color: 0xffb84d, track: 0x777777, value: -1,
            };
            let frame = encode_scene_value_control(&mut bytes, control).unwrap();
            assert_eq!(decode_request(frame), Ok(Request::SceneValueControl(control)));
            assert_eq!(decode_request(&frame[..frame.len() - 1]), Err(WireError::Invalid));
            for invalid in [ValueControl { value: 1001, ..control }, ValueControl { kind: 2, ..control },
                ValueControl { width: 0, ..control }] {
                assert_eq!(encode_scene_value_control(&mut bytes, invalid), Err(WireError::Invalid));
            }
        }
        let preview = ControlPreview { slot: SCENE_ROOT, x: 12, y: 20, value: 500,
            label_x: -8, label_y: 120, text: "Preview 21.50" };
        let frame = encode_scene_control_preview(&mut bytes, preview).unwrap();
        assert_eq!(decode_request(frame), Ok(Request::SceneControlPreview(preview)));
        assert_eq!(decode_request(&frame[..frame.len() - 1]), Err(WireError::Invalid));
        for invalid in [ControlPreview { value: -1, ..preview }, ControlPreview { slot: MAX_SCENE_GROUPS, ..preview },
            ControlPreview { text: "a\0b", ..preview }] {
            assert_eq!(encode_scene_control_preview(&mut bytes, invalid), Err(WireError::Invalid));
        }
    }

    #[test]
    fn label_text_updates_validate_address_and_payload() {
        let mut bytes = [0; 300];
        for slot in [0, MAX_SCENE_GROUPS - 1, SCENE_ROOT] {
            let frame = encode_scene_label_text(&mut bytes, slot, -20, 42, "21.5").unwrap();
            assert_eq!(decode_request(frame), Ok(Request::SceneLabelText { slot, x: -20, y: 42, text: "21.5" }));
            assert_eq!(decode_request(&frame[..frame.len() - 1]), Err(WireError::Invalid));
        }
        assert_eq!(encode_scene_label_text(&mut bytes, MAX_SCENE_GROUPS, 0, 0, ""), Err(WireError::Invalid));
        assert_eq!(encode_scene_label_text(&mut bytes, 0, 0, 0, "a\0b"), Err(WireError::Invalid));
        assert_eq!(encode_scene_label_text(&mut [0; 7], 0, 0, 0, "1"), Err(WireError::Invalid));
    }

    #[test]
    fn pointer_subscription_and_coordinate_events_are_accepted() {
        let mut bytes = [0; MAX_EVENT_BYTES];
        for enabled in [true, false] {
            let request = encode_scene_pointer_events(&mut bytes, enabled).unwrap();
            assert_eq!(decode_request(request), Ok(Request::ScenePointerEvents { enabled }));
        }
        for request in [&[26][..], &[26, 2], &[26, 1, 0]] {
            assert_eq!(decode_request(request), Err(WireError::Invalid));
        }
        for (phase, buttons) in [(PointerPhase::Press, 1), (PointerPhase::Move, 3), (PointerPhase::Release, 0)] {
            let event = ServiceEvent::Pointer { phase, x: i32::MIN, y: i32::MAX, buttons };
            let encoded = encode_event(&mut bytes, event).unwrap();
            assert_eq!(encoded.len(), 14);
            assert_eq!(decode_event(encoded), Ok(event));
            assert_eq!(decode_event(&encoded[..13]), Err(WireError::Invalid));
            assert_eq!(encode_event(&mut [0; 5], event), Err(WireError::Invalid));
        }
        let press = ServiceEvent::Pointer { phase: PointerPhase::Press, x: 0, y: 0, buttons: 1 };
        encode_event(&mut bytes, press).unwrap();
        bytes[1] = 99;
        assert_eq!(decode_event(&bytes), Err(WireError::Invalid));
        bytes[1] = PointerPhase::Release as u8;
        assert_eq!(decode_event(&bytes), Err(WireError::Invalid));
        for phase in [PointerPhase::Press, PointerPhase::Move] {
            let invalid = ServiceEvent::Pointer { phase, x: 0, y: 0, buttons: 0 };
            assert_eq!(encode_event(&mut bytes, invalid), Err(WireError::Invalid));
        }
    }

    #[test]
    fn open_request_round_trips_utf8_title() {
        let mut bytes = [0; 256];
        let encoded = encode_open(&mut bytes, true, "HATi Dart").unwrap();
        assert_eq!(decode_request(encoded), Ok(Request::OpenDart { title: "HATi Dart" }));
    }

    #[test]
    fn dart_state_round_trips_and_rejects_bad_boolean() {
        let state = DartState {
            scores: [501, 400, 300, 200, 100, 0],
            players: 2,
            current: 1,
            multiplier: 3,
            dart_count: 2,
            double_out: true,
            over: false,
            darts: [20, 19, 0],
            doubles: [false, true, false],
            choosing: true,
            notice: "Next player",
            warning: "",
        };
        let mut bytes = [0; 256];
        let encoded = encode_dart_state(&mut bytes, &state).unwrap();
        let length = encoded.len();
        assert_eq!(decode_request(&bytes[..length]), Ok(Request::UpdateDart(state)));

        bytes[1 + 12 + 4] = 2;
        assert_eq!(decode_request(&bytes[..length]), Err(WireError::Invalid));
    }

    #[test]
    fn text_and_title_limits_are_checked_before_encoding() {
        let mut bytes = [0; 256];
        assert_eq!(encode_open(&mut bytes, false, ""), Err(WireError::Invalid));
        assert_eq!(
            encode_dart_state(
                &mut bytes,
                &DartState {
                    scores: [0; 6],
                    players: 1,
                    current: 0,
                    multiplier: 1,
                    dart_count: 0,
                    double_out: false,
                    over: false,
                    darts: [0; 3],
                    doubles: [false; 3],
                    choosing: false,
                    notice: &"x".repeat(MAX_STATUS_TEXT_BYTES + 1),
                    warning: "",
                }
            ),
            Err(WireError::Invalid)
        );
    }

    #[test]
    fn service_events_round_trip_and_reject_noncanonical_close() {
        let mut bytes = [0; 8];
        assert_eq!(
            decode_event(encode_event(&mut bytes, ServiceEvent::Click(24)).unwrap()),
            Ok(ServiceEvent::Click(24))
        );
        assert_eq!(decode_event(encode_event(&mut bytes, ServiceEvent::Closed).unwrap()), Ok(ServiceEvent::Closed));
        assert_eq!(decode_event(encode_event(&mut bytes, ServiceEvent::Touch).unwrap()), Ok(ServiceEvent::Touch));
        bytes[1] = 1;
        assert_eq!(decode_event(&bytes[..5]), Err(WireError::Invalid));
    }

    #[test]
    fn scene_requests_validate_geometry_and_text() {
        let mut bytes = [0; 300];
        let bounds = LabelBox {
            x: -3,
            y: 5,
            width: 40,
            height: 20,
            color: 0x123456,
            font_size: 20,
            alignment: 2,
            center_y: true,
        };
        assert_eq!(
            decode_request(encode_scene_label_box(&mut bytes, bounds, "Text").unwrap()),
            Ok(Request::SceneLabelBox { bounds, text: "Text" })
        );
        assert!(encode_scene_label_box(&mut bytes, LabelBox { width: 0, ..bounds }, "Text").is_err());
        assert!(encode_scene_label_box(&mut bytes, LabelBox { font_size: 15, ..bounds }, "Text").is_err());
        assert!(
            encode_scene_label_box(&mut bytes, LabelBox { font_size: HATI_FONT | 32, ..bounds }, "\u{e8fd}").is_ok()
        );
        let length = encode_scene_label_box(&mut bytes, bounds, "Text").unwrap().len();
        bytes[15] = 2;
        assert_eq!(decode_request(&bytes[..length]), Err(WireError::Invalid));
        assert_eq!(
            decode_request(encode_open_scene(&mut bytes, "Panel").unwrap()),
            Ok(Request::OpenScene { title: "Panel" })
        );
        assert_eq!(decode_request(encode_scene_clear(&mut bytes).unwrap()), Ok(Request::SceneClear));
        assert_eq!(decode_request(encode_scene_clear_released(&mut bytes).unwrap()), Ok(Request::SceneClearReleased));
        assert_eq!(decode_request(encode_scene_begin_frame(&mut bytes).unwrap()), Ok(Request::SceneBeginFrame));
        assert_eq!(decode_request(encode_scene_present_frame(&mut bytes).unwrap()), Ok(Request::ScenePresentFrame));
        assert_eq!(decode_request(encode_scene_abort_frame(&mut bytes).unwrap()), Ok(Request::SceneAbortFrame));
        assert_eq!(decode_request(encode_scene_clear_widgets(&mut bytes).unwrap()), Ok(Request::SceneClearWidgets));
        assert_eq!(decode_request(encode_scene_enable_touch(&mut bytes).unwrap()), Ok(Request::SceneEnableTouch));
        assert_eq!(
            decode_request(encode_scene_rect(&mut bytes, -3, 5, 40, 20, 10, 0x123456).unwrap()),
            Ok(Request::SceneRect { x: -3, y: 5, width: 40, height: 20, radius: 10, color: 0x123456 })
        );
        assert_eq!(encode_scene_rect(&mut bytes, 0, 0, 40, 20, 11, 0), Err(WireError::Invalid));
        assert_eq!(encode_scene_rect(&mut bytes, 0, 0, 0, 20, 0, 0), Err(WireError::Invalid));
        assert_eq!(decode_request(&[SCENE_RECT, 0]), Err(WireError::Invalid));
        assert_eq!(decode_request(&[SCENE_CLEAR_WIDGETS, 0]), Err(WireError::Invalid));
        assert_eq!(
            decode_request(encode_scene_label(&mut bytes, -3, 5, 0x123456, "Küche").unwrap()),
            Ok(Request::SceneLabel { x: -3, y: 5, color: 0x123456, text: "Küche" })
        );
        let length = encode_scene_button(&mut bytes, 2, 3, 40, 50, 123, 0xabcdef, "Open").unwrap().len();
        assert_eq!(
            decode_request(&bytes[..length]),
            Ok(Request::SceneButton { x: 2, y: 3, width: 40, height: 50, id: 123, color: 0xabcdef, text: "Open" })
        );
        assert_eq!(decode_request(&bytes[..length - 1]), Err(WireError::Invalid));
        assert_eq!(encode_scene_button(&mut bytes, 0, 0, 0, 1, 0, 0, ""), Err(WireError::Invalid));
        assert_eq!(encode_scene_label(&mut bytes, 0, 0, 0, "x\0"), Err(WireError::Invalid));
        assert_eq!(encode_scene_label(&mut bytes, 0, 0, 0, &"x".repeat(256)), Err(WireError::Invalid));
    }

    #[test]
    fn rectangle_batches_validate_each_record_and_size() {
        let mut bytes = [0; 1 + MAX_RECT_BATCH * RECT_BYTES];
        let rects = [
            Rect { x: -3, y: 5, width: 40, height: 20, color: 0x123456 },
            Rect { x: 7, y: -8, width: 1, height: 2, color: 0xffffff },
        ];
        let data = encode_scene_rect_batch(&mut bytes, &rects).unwrap();
        assert_eq!(data.len(), 1 + 2 * RECT_BYTES);
        assert_eq!(decode_request(data), Ok(Request::SceneRectBatch(&data[1..])));
        assert!(encode_scene_rect_batch(&mut bytes, &[]).is_err());
        assert!(encode_scene_rect_batch(&mut bytes, &[Rect { width: 0, ..rects[0] }]).is_err());
        assert!(encode_scene_rect_batch(&mut bytes, &[Rect { height: 32768, ..rects[0] }]).is_err());
        let len = encode_scene_rect_batch(&mut bytes, &rects).unwrap().len();
        assert_eq!(decode_request(&bytes[..len - 1]), Err(WireError::Invalid));
        bytes[5] = 0;
        bytes[6] = 0;
        assert_eq!(decode_request(&bytes[..len]), Err(WireError::Invalid));
    }

    #[test]
    fn groups_validate_slots_and_bounds() {
        let mut bytes = [0; 10];
        let data = encode_scene_group_begin(&mut bytes, 35, -4, 8, 120, 80).unwrap();
        assert_eq!(
            decode_request(data),
            Ok(Request::SceneGroupBegin { slot: 35, x: -4, y: 8, width: 120, height: 80 })
        );
        assert!(encode_scene_group_begin(&mut bytes, 36, 0, 0, 1, 1).is_err());
        assert!(encode_scene_group_begin(&mut bytes, 0, 0, 0, 0, 1).is_err());
        assert_eq!(decode_request(encode_scene_group_present(&mut bytes).unwrap()), Ok(Request::SceneGroupPresent));
        assert_eq!(decode_request(encode_scene_group_abort(&mut bytes).unwrap()), Ok(Request::SceneGroupAbort));
        assert!(decode_request(&[SCENE_GROUP_BEGIN, 0]).is_err());
    }

    #[test]
    fn image_messages_preserve_rgb565_chunks_and_reject_invalid_lengths() {
        let mut bytes = [0; 32];
        assert_eq!(
            decode_request(encode_image_begin(&mut bytes, -1, 2, 20, 10).unwrap()),
            Ok(Request::ImageBegin { x: -1, y: 2, width: 20, height: 10 })
        );
        assert_eq!(
            decode_request(encode_image_begin_slot(&mut bytes, MAX_SCENE_IMAGES - 1, -1, 2, 20, 10).unwrap()),
            Ok(Request::ImageBeginSlot { slot: MAX_SCENE_IMAGES - 1, x: -1, y: 2, width: 20, height: 10 })
        );
        assert_eq!(encode_image_begin_slot(&mut bytes, MAX_SCENE_IMAGES, 0, 0, 1, 1), Err(WireError::Invalid));
        assert_eq!(encode_image_begin_slot(&mut bytes, 0, 0, 0, 0, 1), Err(WireError::Invalid));
        assert_eq!(
            decode_request(encode_image_write(&mut bytes, 4, &[0, 0xf8, 0xe0, 7]).unwrap()),
            Ok(Request::ImageWrite { offset: 4, bytes: &[0, 0xf8, 0xe0, 7] })
        );
        assert_eq!(encode_image_write(&mut bytes, 1, &[1, 2]), Err(WireError::Invalid));
        assert_eq!(encode_image_write(&mut bytes, 0, &[1]), Err(WireError::Invalid));
        assert_eq!(decode_request(encode_image_commit(&mut bytes).unwrap()), Ok(Request::ImageCommit));
    }
}
