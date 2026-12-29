//! Compatibility with HATi's persisted gallery tile settings.

use alloc::string::String;
use core::fmt::Write;
use serde_json::Value;

use crate::ha::valid_entity_id;

pub const TILE_GALLERY: i64 = 22;
pub const DEFAULT_INTERVAL_SECONDS: u32 = 10;
pub const MAX_INTERVAL_SECONDS: u32 = 86_400;
pub const MAX_MEDIA_ID_BYTES: usize = 1024;
pub const MAX_SD_IMAGES: usize = 128;
pub const MAX_MEDIA_DIRECTORIES: usize = 128;
pub const MAX_MEDIA_IMAGES: usize = 4096;
pub const MAX_DISCOVERY_CACHE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CAMERAS: usize = 128;
pub const MAX_SWITCHES: usize = 512;
pub const MAX_CLIMATES: usize = 512;
pub const MAX_SENSORS: usize = 1024;
pub const MAX_MEDIA_PLAYERS: usize = 512;
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_STREAMED_JPEG_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_IMAGE_ENTITY_BYTES: usize = 512 * 1024;
pub const MAX_IMAGE_ENTITY_PIXELS: usize = 1920 * 1088;
pub const MAX_MEDIA_BROWSE_MESSAGE_BYTES: usize = 1024 * 1024;
pub const MAX_REQUEST_URL_BYTES: usize = 528;
pub const MEDIA_SEND: u8 = 57;
pub const MEDIA_ACQUIRE: u8 = 62;
pub const MEDIA_RELEASE: u8 = 63;
pub const MEDIA_STATUS: u8 = 64;
pub const MEDIA_READ: u8 = 65;
pub const MEDIA_ACK: u8 = 66;
pub const CATALOG_START: u8 = 78;
pub const CATALOG_STATUS: u8 = 79;
pub const CATALOG_STOP: u8 = 80;
pub const FETCH_OPEN: u8 = 81;
pub const FETCH_READ: u8 = 82;
pub const FETCH_STOP: u8 = 83;
pub const ENTITY_FETCH_OPEN: u8 = 84;
pub const CATALOG_CHILD: u8 = 85;
pub const CATALOG_REBASE: u8 = 86;
pub const CATALOG_BROWSE_START: u8 = 87;
pub const CATALOG_ENTER: u8 = 88;
pub const CATALOG_UP: u8 = 89;
pub const CATALOG_LOCATION: u8 = 90;
pub const CATALOG_IMAGE_TITLE: u8 = 91;
pub const CATALOG_CAMERA_START: u8 = 92;
pub const CATALOG_SWITCH_START: u8 = 94;
pub const CATALOG_ENTITY_NAME: u8 = 95;
pub const CATALOG_CLIMATE_START: u8 = 96;
pub const CATALOG_SENSOR_START: u8 = 97;
pub const CATALOG_MEDIA_PLAYER_START: u8 = 98;
pub const CATALOG_OTHER_ENTITIES_START: u8 = 99;
pub const CATALOG_ENERGY_START: u8 = 101;
pub const CATALOG_BYTES: u8 = 102;
pub const CATALOG_CACHE_OPEN: u8 = 103;
pub const CATALOG_CACHE_READ: u8 = 104;
pub const CATALOG_REFRESH_START: u8 = 105;
pub const CATALOG_LIVE_READ: u8 = 106;
const MEDIA_HEADER: usize = 13;

pub fn encode_cache_open(category: u8, output: &mut [u8]) -> Option<usize> {
    if category > 5 { return None; }
    let out = output.get_mut(..3)?;
    out.copy_from_slice(&[crate::document_wire::VERSION, CATALOG_CACHE_OPEN, category]);
    Some(3)
}

pub fn decode_cache_open(frame: &[u8]) -> Option<u8> {
    (frame.len() == 3 && frame[0] == crate::document_wire::VERSION
        && frame[1] == CATALOG_CACHE_OPEN && frame[2] <= 5).then(|| frame[2])
}

pub fn encode_refresh_start(epoch: u64, category: u8, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || category > 5 { return None; }
    let out = output.get_mut(..11)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, CATALOG_REFRESH_START]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10] = category;
    Some(11)
}

pub fn decode_refresh_start(frame: &[u8]) -> Option<(u64, u8)> {
    if frame.len() != 11 || frame[0] != crate::document_wire::VERSION
        || frame[1] != CATALOG_REFRESH_START || frame[10] > 5 { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    (epoch != 0).then_some((epoch, frame[10]))
}

pub fn encode_cache_read(token: u32, offset: u32, output: &mut [u8]) -> Option<usize> {
    if token == 0 || offset as usize > MAX_DISCOVERY_CACHE_BYTES { return None; }
    let out = output.get_mut(..10)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, CATALOG_CACHE_READ]);
    out[2..6].copy_from_slice(&token.to_le_bytes());
    out[6..10].copy_from_slice(&offset.to_le_bytes());
    Some(10)
}

pub fn decode_cache_read(frame: &[u8]) -> Option<(u32, u32)> {
    if frame.len() != 10 || frame[0] != crate::document_wire::VERSION || frame[1] != CATALOG_CACHE_READ {
        return None;
    }
    let token = u32::from_le_bytes(frame[2..6].try_into().ok()?);
    let offset = u32::from_le_bytes(frame[6..10].try_into().ok()?);
    (token != 0 && offset as usize <= MAX_DISCOVERY_CACHE_BYTES).then_some((token, offset))
}

pub fn encode_catalog_start(epoch: u64, root: &str, output: &mut [u8]) -> Option<usize> {
    encode_catalog_start_op(CATALOG_START, epoch, root, output)
}

pub fn encode_catalog_start_op(op: u8, epoch: u64, root: &str, output: &mut [u8]) -> Option<usize> {
    if !matches!(op, CATALOG_START | CATALOG_BROWSE_START | CATALOG_CAMERA_START | CATALOG_SWITCH_START | CATALOG_CLIMATE_START | CATALOG_SENSOR_START | CATALOG_MEDIA_PLAYER_START | CATALOG_OTHER_ENTITIES_START | CATALOG_ENERGY_START) { return None; }
    if epoch == 0 || if matches!(op, CATALOG_CAMERA_START | CATALOG_SWITCH_START | CATALOG_CLIMATE_START | CATALOG_SENSOR_START | CATALOG_MEDIA_PLAYER_START | CATALOG_OTHER_ENTITIES_START | CATALOG_ENERGY_START) { !root.is_empty() } else { !valid_media_id(root) } { return None; }
    let length = 12usize.checked_add(root.len())?;
    if length > crate::document_wire::MAX_FRAME { return None; }
    let out = output.get_mut(..length)?;
    out[0] = crate::document_wire::VERSION;
    out[1] = op;
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10..12].copy_from_slice(&u16::try_from(root.len()).ok()?.to_le_bytes());
    out[12..].copy_from_slice(root.as_bytes());
    Some(length)
}

pub fn decode_catalog_start(frame: &[u8]) -> Option<(u64, &str)> {
    if frame.get(1) != Some(&CATALOG_START) { return None; }
    decode_catalog_start_op(frame).map(|(_, epoch, root)| (epoch, root))
}

pub fn decode_catalog_start_op(frame: &[u8]) -> Option<(u8, u64, &str)> {
    if frame.len() < 12 || frame.len() > crate::document_wire::MAX_FRAME
        || frame[0] != crate::document_wire::VERSION
        || !matches!(frame[1], CATALOG_START | CATALOG_BROWSE_START | CATALOG_CAMERA_START | CATALOG_SWITCH_START | CATALOG_CLIMATE_START | CATALOG_SENSOR_START | CATALOG_MEDIA_PLAYER_START | CATALOG_OTHER_ENTITIES_START | CATALOG_ENERGY_START) { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let length = usize::from(u16::from_le_bytes(frame[10..12].try_into().ok()?));
    if epoch == 0 || frame.len() != 12 + length { return None; }
    let root = core::str::from_utf8(&frame[12..]).ok()?;
    (if matches!(frame[1], CATALOG_CAMERA_START | CATALOG_SWITCH_START | CATALOG_CLIMATE_START | CATALOG_SENSOR_START | CATALOG_MEDIA_PLAYER_START | CATALOG_OTHER_ENTITIES_START | CATALOG_ENERGY_START) { root.is_empty() } else { valid_media_id(root) })
        .then_some((frame[1], epoch, root))
}

pub fn encode_catalog_token(op: u8, epoch: u64, token: u32, output: &mut [u8]) -> Option<usize> {
    if !matches!(op, CATALOG_STATUS | CATALOG_STOP | CATALOG_LOCATION) || epoch == 0 || token == 0 { return None; }
    let out = output.get_mut(..14)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, op]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10..14].copy_from_slice(&token.to_le_bytes());
    Some(14)
}

pub fn decode_catalog_token(frame: &[u8]) -> Option<(u8, u64, u32)> {
    if frame.len() != 14 || frame[0] != crate::document_wire::VERSION
        || !matches!(frame[1], CATALOG_STATUS | CATALOG_STOP | CATALOG_LOCATION) { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let token = u32::from_le_bytes(frame[10..14].try_into().ok()?);
    (epoch != 0 && token != 0).then_some((frame[1], epoch, token))
}

pub fn encode_catalog_directory(op: u8, epoch: u64, token: u32, directory: u32, index: u32, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || token == 0 || directory as usize >= MAX_MEDIA_DIRECTORIES { return None; }
    let length = match op {
        CATALOG_CHILD if (index as usize) < MAX_MEDIA_DIRECTORIES => 22,
        CATALOG_REBASE if index == 0 => 18,
        CATALOG_ENTER if index == 0 && directory != 0 => 18,
        CATALOG_UP if index == 0 && directory == 0 => 18,
        _ => return None,
    };
    let out = output.get_mut(..length)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, op]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10..14].copy_from_slice(&token.to_le_bytes());
    out[14..18].copy_from_slice(&directory.to_le_bytes());
    if length == 22 { out[18..22].copy_from_slice(&index.to_le_bytes()); }
    Some(length)
}

pub fn decode_catalog_directory(frame: &[u8]) -> Option<(u8, u64, u32, u32, u32)> {
    if frame.len() < 18 || frame[0] != crate::document_wire::VERSION { return None; }
    let op = frame[1];
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let token = u32::from_le_bytes(frame[10..14].try_into().ok()?);
    let directory = u32::from_le_bytes(frame[14..18].try_into().ok()?);
    let index = match (op, frame.len()) {
        (CATALOG_CHILD, 22) => u32::from_le_bytes(frame[18..22].try_into().ok()?),
        (CATALOG_REBASE, 18) => 0,
        (CATALOG_ENTER, 18) if directory != 0 => 0,
        (CATALOG_UP, 18) if directory == 0 => 0,
        _ => return None,
    };
    (epoch != 0 && token != 0 && (directory as usize) < MAX_MEDIA_DIRECTORIES
        && (index as usize) < MAX_MEDIA_DIRECTORIES).then_some((op, epoch, token, directory, index))
}

pub fn encode_fetch_open(epoch: u64, catalog: u32, index: u32, output: &mut [u8]) -> Option<usize> {
    encode_catalog_image_request(FETCH_OPEN, epoch, catalog, index, output)
}

pub fn encode_catalog_image_request(op: u8, epoch: u64, catalog: u32, index: u32, output: &mut [u8]) -> Option<usize> {
    if !matches!(op, FETCH_OPEN | CATALOG_IMAGE_TITLE | CATALOG_ENTITY_NAME) { return None; }
    if epoch == 0 || catalog == 0 || index as usize >= MAX_MEDIA_IMAGES { return None; }
    let out = output.get_mut(..18)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, op]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10..14].copy_from_slice(&catalog.to_le_bytes());
    out[14..18].copy_from_slice(&index.to_le_bytes());
    Some(18)
}

pub fn decode_fetch_open(frame: &[u8]) -> Option<(u64, u32, u32)> {
    let (op, epoch, catalog, index) = decode_catalog_image_request(frame)?;
    (op == FETCH_OPEN).then_some((epoch, catalog, index))
}

pub fn decode_catalog_image_request(frame: &[u8]) -> Option<(u8, u64, u32, u32)> {
    if frame.len() != 18 || frame[0] != crate::document_wire::VERSION
        || !matches!(frame[1], FETCH_OPEN | CATALOG_IMAGE_TITLE | CATALOG_ENTITY_NAME) { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let catalog = u32::from_le_bytes(frame[10..14].try_into().ok()?);
    let index = u32::from_le_bytes(frame[14..18].try_into().ok()?);
    (epoch != 0 && catalog != 0 && (index as usize) < MAX_MEDIA_IMAGES).then_some((frame[1], epoch, catalog, index))
}

pub fn encode_catalog_bytes(epoch: u64, token: u32, offset: u32, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || token == 0 || offset as usize > MAX_DISCOVERY_CACHE_BYTES { return None; }
    let out = output.get_mut(..18)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, CATALOG_BYTES]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10..14].copy_from_slice(&token.to_le_bytes());
    out[14..18].copy_from_slice(&offset.to_le_bytes());
    Some(18)
}

pub fn decode_catalog_bytes(frame: &[u8]) -> Option<(u64, u32, u32)> {
    if frame.len() != 18 || frame[0] != crate::document_wire::VERSION || frame[1] != CATALOG_BYTES { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let token = u32::from_le_bytes(frame[10..14].try_into().ok()?);
    let offset = u32::from_le_bytes(frame[14..18].try_into().ok()?);
    (epoch != 0 && token != 0 && offset as usize <= MAX_DISCOVERY_CACHE_BYTES).then_some((epoch, token, offset))
}

pub fn encode_live_read(epoch: u64, token: u32, offset: u32, output: &mut [u8]) -> Option<usize> {
    let length = encode_catalog_bytes(epoch, token, offset, output)?;
    output[1] = CATALOG_LIVE_READ;
    Some(length)
}

pub fn decode_live_read(frame: &[u8]) -> Option<(u64, u32, u32)> {
    if frame.len() != 18 || frame[1] != CATALOG_LIVE_READ { return None; }
    let mut copy = [0; 18];
    copy.copy_from_slice(frame);
    copy[1] = CATALOG_BYTES;
    decode_catalog_bytes(&copy)
}

pub fn encode_entity_fetch_open(epoch: u64, entity: &str, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || !valid_entity_id(entity) { return None; }
    let length = 11usize.checked_add(entity.len())?;
    let out = output.get_mut(..length)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, ENTITY_FETCH_OPEN]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10] = u8::try_from(entity.len()).ok()?;
    out[11..].copy_from_slice(entity.as_bytes());
    Some(length)
}

pub fn decode_entity_fetch_open(frame: &[u8]) -> Option<(u64, &str)> {
    if frame.len() < 11 || frame.len() > crate::document_wire::MAX_FRAME
        || frame[..2] != [crate::document_wire::VERSION, ENTITY_FETCH_OPEN] { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    if epoch == 0 || frame.len() != 11 + usize::from(frame[10]) { return None; }
    let entity = core::str::from_utf8(&frame[11..]).ok()?;
    valid_entity_id(entity).then_some((epoch, entity))
}

pub fn encode_fetch_request(op: u8, epoch: u64, token: u32, offset: u32, capacity: u16, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || token == 0 { return None; }
    let length = match op {
        FETCH_READ if (1..=crate::ha_events::MAX_CHUNK).contains(&usize::from(capacity)) => 20,
        FETCH_STOP if offset == 0 && capacity == 0 => 14,
        _ => return None,
    };
    let out = output.get_mut(..length)?;
    out[..2].copy_from_slice(&[crate::document_wire::VERSION, op]);
    out[2..10].copy_from_slice(&epoch.to_le_bytes());
    out[10..14].copy_from_slice(&token.to_le_bytes());
    if length == 20 {
        out[14..18].copy_from_slice(&offset.to_le_bytes());
        out[18..20].copy_from_slice(&capacity.to_le_bytes());
    }
    Some(length)
}

pub fn decode_fetch_request(frame: &[u8]) -> Option<(u8, u64, u32, u32, u16)> {
    if frame.len() < 14 || frame[0] != crate::document_wire::VERSION { return None; }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let token = u32::from_le_bytes(frame[10..14].try_into().ok()?);
    if epoch == 0 || token == 0 { return None; }
    match (frame[1], frame.len()) {
        (FETCH_READ, 20) => {
            let offset = u32::from_le_bytes(frame[14..18].try_into().ok()?);
            let capacity = u16::from_le_bytes(frame[18..20].try_into().ok()?);
            (1..=crate::ha_events::MAX_CHUNK).contains(&usize::from(capacity))
                .then_some((FETCH_READ, epoch, token, offset, capacity))
        }
        (FETCH_STOP, 14) => Some((FETCH_STOP, epoch, token, 0, 0)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source<'a> {
    SdFolder(&'a str),
    ImageEntity(&'a str),
    MediaFolder(&'a str),
}

pub enum OwnedSource {
    SdFolder(String),
    ImageEntity(String),
    MediaFolder(String),
}

impl OwnedSource {
    pub fn new(source: Source<'_>) -> Result<Self, Error> {
        let value = match source { Source::SdFolder(s) | Source::ImageEntity(s) | Source::MediaFolder(s) => s };
        let mut owned = String::new();
        owned.try_reserve_exact(value.len()).map_err(|_| Error::NoMemory)?;
        owned.push_str(value);
        Ok(match source {
            Source::SdFolder(_) => Self::SdFolder(owned),
            Source::ImageEntity(_) => Self::ImageEntity(owned),
            Source::MediaFolder(_) => Self::MediaFolder(owned),
        })
    }

    pub fn as_source(&self) -> Source<'_> {
        match self {
            Self::SdFolder(s) => Source::SdFolder(s),
            Self::ImageEntity(s) => Source::ImageEntity(s),
            Self::MediaFolder(s) => Source::MediaFolder(s),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Settings<'a> {
    pub source: Source<'a>,
    pub interval_seconds: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    NotGallery,
    InvalidSdPath,
    InvalidImageEntity,
    InvalidMediaFolder,
    InvalidRequest,
    UntrustedOrigin,
    NoMemory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaRequest {
    Browse,
    Resolve,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageFormat {
    Jpeg,
    Png,
    Gif,
}

pub fn image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else {
        None
    }
}

pub fn is_sd_image(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return false;
    }
    image_extension(name)
}

pub(crate) fn image_extension(name: &str) -> bool {
    let Some((_, extension)) = name.rsplit_once('.') else { return false };
    ["jpg", "jpeg", "png", "gif"].iter().any(|supported| extension.eq_ignore_ascii_case(supported))
}

pub fn image_limit(source: Source<'_>, format: ImageFormat) -> usize {
    match (source, format) {
        (Source::ImageEntity(_), _) => MAX_IMAGE_ENTITY_BYTES,
        (Source::MediaFolder(_), ImageFormat::Jpeg) => MAX_STREAMED_JPEG_BYTES,
        _ => MAX_IMAGE_BYTES,
    }
}

/// Resolve an HA media URL before attaching the HA bearer token.
/// External URLs require a separate unauthenticated transport.
pub fn authenticated_media_url(base: &str, media: &str) -> Result<String, Error> {
    let base = base.trim_end_matches('/');
    let rest = base.strip_prefix("https://").or_else(|| base.strip_prefix("http://"))
        .ok_or(Error::InvalidRequest)?;
    let authority = rest.split('/').next().ok_or(Error::InvalidRequest)?;
    if base.len() > 255 || authority.is_empty() || authority.contains('@')
        || base.contains(['?', '#', '\\']) || !base.bytes().all(|byte| byte.is_ascii_graphic())
        || media.is_empty() || media.contains(['#', '\\'])
        || !media.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(Error::InvalidRequest);
    }

    let absolute = media.starts_with("https://") || media.starts_with("http://");
    if media.starts_with("//") { return Err(Error::UntrustedOrigin); }
    if absolute {
        let (scheme, media_rest) = media.split_once("://").ok_or(Error::InvalidRequest)?;
        let base_scheme = base.split_once("://").ok_or(Error::InvalidRequest)?.0;
        let media_authority = media_rest.split(['/', '?']).next().ok_or(Error::InvalidRequest)?;
        if scheme != base_scheme || media_authority.contains('@') || !media_authority.eq_ignore_ascii_case(authority) {
            return Err(Error::UntrustedOrigin);
        }
    } else if media.contains("://") {
        return Err(Error::UntrustedOrigin);
    }

    let add_slash = !absolute && !media.starts_with('/');
    let length = if absolute { media.len() } else { base.len() + usize::from(add_slash) + media.len() };
    if length > MAX_REQUEST_URL_BYTES { return Err(Error::InvalidRequest); }
    let mut url = String::new();
    url.try_reserve_exact(length).map_err(|_| Error::NoMemory)?;
    if !absolute {
        url.push_str(base);
        if add_slash { url.push('/'); }
    }
    url.push_str(media);
    Ok(url)
}

#[derive(Eq, PartialEq)]
pub enum MediaUrl {
    HomeAssistant(String),
    External(String),
}

impl core::fmt::Debug for MediaUrl {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let variant = match self {
            Self::HomeAssistant(_) => "HomeAssistant",
            Self::External(_) => "External",
        };
        formatter.debug_tuple(variant).field(&"<redacted>").finish()
    }
}

/// Keep the result inside Services: signed media URLs can contain credentials.
pub fn classify_media_url(base: &str, media: &str) -> Result<MediaUrl, Error> {
    match authenticated_media_url(base, media) {
        Ok(url) => return Ok(MediaUrl::HomeAssistant(url)),
        Err(Error::UntrustedOrigin) => {}
        Err(error) => return Err(error),
    }
    let rest = media.strip_prefix("https://").or_else(|| media.strip_prefix("http://"))
        .ok_or(Error::UntrustedOrigin)?;
    let authority = rest.split(['/', '?']).next().ok_or(Error::InvalidRequest)?;
    if media.len() > MAX_REQUEST_URL_BYTES || authority.is_empty() || authority.len() > 255
        || authority.contains('@') || media.contains(['#', '\\'])
        || !media.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(Error::InvalidRequest);
    }
    let mut url = String::new();
    url.try_reserve_exact(media.len()).map_err(|_| Error::NoMemory)?;
    url.push_str(media);
    Ok(MediaUrl::External(url))
}

pub fn image_entity_url(base: &str, entity: &str, picture: Option<&str>) -> Result<String, Error> {
    if !valid_entity_id(entity) { return Err(Error::InvalidImageEntity); }
    if let Some(picture) = picture.filter(|picture| !picture.is_empty()) {
        return authenticated_media_url(base, picture);
    }
    let path = image_entity_path(entity)?;
    authenticated_media_url(base, &path)
}

pub fn image_entity_path(entity: &str) -> Result<String, Error> {
    if !valid_entity_id(entity) { return Err(Error::InvalidImageEntity); }
    let proxy = if entity.starts_with("camera.") { "/api/camera_proxy/" } else { "/api/image_proxy/" };
    let mut path = String::new();
    path.try_reserve_exact(proxy.len() + entity.len()).map_err(|_| Error::NoMemory)?;
    path.push_str(proxy);
    path.push_str(entity);
    Ok(path)
}

pub(crate) fn valid_media_id(id: &str) -> bool {
    id.len() <= MAX_MEDIA_ID_BYTES
        && id.starts_with("media-source://")
        && !id.chars().any(char::is_control)
}

fn valid_request(request: MediaRequest, content_id: &str) -> bool {
    valid_media_id(content_id) || request == MediaRequest::Browse && content_id.is_empty()
}

/// Build one request for the shared Home Assistant WebSocket.
pub fn media_request(id: u64, request: MediaRequest, content_id: &str) -> Result<String, Error> {
    if id == 0 || !valid_request(request, content_id) {
        return Err(Error::InvalidRequest);
    }
    let command = match request {
        MediaRequest::Browse => "media_source/browse_media",
        MediaRequest::Resolve => "media_source/resolve_media",
    };
    let mut output = String::new();
    output.try_reserve_exact(content_id.len() * 2 + 128).map_err(|_| Error::NoMemory)?;
    write!(output, r#"{{"id":{id},"type":"{command}","media_content_id":""#)
        .map_err(|_| Error::InvalidRequest)?;
    for character in content_id.chars() {
        if matches!(character, '"' | '\\') {
            output.push('\\');
        }
        output.push(character);
    }
    output.push_str(r#""}"#);
    Ok(output)
}

/// Services alone issues this request and filters the response before IPC.
pub fn camera_states_request(id: u64) -> Result<String, Error> {
    if id == 0 { return Err(Error::InvalidRequest); }
    let mut output = String::new();
    output.try_reserve_exact(48).map_err(|_| Error::NoMemory)?;
    write!(output, r#"{{"id":{id},"type":"get_states"}}"#).map_err(|_| Error::InvalidRequest)?;
    Ok(output)
}

/// Encode a media request for the current Desktop-owned HA inbox.
pub fn encode_media(epoch: u64, request: MediaRequest, content_id: &str, output: &mut [u8]) -> Option<usize> {
    if epoch == 0 || !valid_request(request, content_id) {
        return None;
    }
    let length = MEDIA_HEADER.checked_add(content_id.len())?;
    if length > crate::document_wire::MAX_FRAME { return None; }
    let frame = output.get_mut(..length)?;
    frame[0] = crate::document_wire::VERSION;
    frame[1] = MEDIA_SEND;
    frame[2..10].copy_from_slice(&epoch.to_le_bytes());
    frame[10] = match request { MediaRequest::Browse => 0, MediaRequest::Resolve => 1 };
    frame[11..13].copy_from_slice(&u16::try_from(content_id.len()).ok()?.to_le_bytes());
    frame[13..].copy_from_slice(content_id.as_bytes());
    Some(length)
}

pub fn decode_media(frame: &[u8]) -> Option<(u64, MediaRequest, &str)> {
    if frame.len() < MEDIA_HEADER || frame.len() > crate::document_wire::MAX_FRAME
        || frame[..2] != [crate::document_wire::VERSION, MEDIA_SEND]
    {
        return None;
    }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    let request = match frame[10] { 0 => MediaRequest::Browse, 1 => MediaRequest::Resolve, _ => return None };
    let length = u16::from_le_bytes(frame[11..13].try_into().ok()?) as usize;
    if epoch == 0 || frame.len() != MEDIA_HEADER + length { return None; }
    let content_id = core::str::from_utf8(&frame[MEDIA_HEADER..]).ok()?;
    valid_request(request, content_id).then_some((epoch, request, content_id))
}

#[derive(Debug)]
pub enum MediaClientError<E> {
    Transport(E),
    Remote(i32),
    Protocol,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogStatus {
    Scanning,
    Ready(usize),
}

pub struct MediaClient<T> {
    transport: T,
}

pub fn media_events<T: crate::document_client::Transport>(transport: T) -> crate::ha_events::Client<T> {
    crate::ha_events::Client::with_codes(transport, [MEDIA_STATUS, MEDIA_READ, MEDIA_ACK], MAX_MEDIA_BROWSE_MESSAGE_BYTES)
}

impl<T: crate::document_client::Transport> MediaClient<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    fn lease(&mut self, op: u8) -> Result<(), MediaClientError<T::Error>> {
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&[crate::document_wire::VERSION, op], &mut output)
            .map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, op).ok_or(MediaClientError::Protocol)?;
        match (status, body.is_empty()) {
            (0, true) => Ok(()),
            (status, true) if status < 0 => Err(MediaClientError::Remote(status)),
            _ => Err(MediaClientError::Protocol),
        }
    }

    pub fn acquire(&mut self) -> Result<(), MediaClientError<T::Error>> { self.lease(MEDIA_ACQUIRE) }
    pub fn release(&mut self) -> Result<(), MediaClientError<T::Error>> { self.lease(MEDIA_RELEASE) }

    pub fn open_fetch(&mut self, epoch: u64, catalog: u32, index: u32) -> Result<u32, MediaClientError<T::Error>> {
        let mut frame = [0; 18];
        let size = encode_fetch_open(epoch, catalog, index, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, FETCH_OPEN).ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 4 { return Err(MediaClientError::Protocol); }
        let token = u32::from_le_bytes(body.try_into().map_err(|_| MediaClientError::Protocol)?);
        if token == 0 { return Err(MediaClientError::Protocol); }
        Ok(token)
    }

    pub fn open_entity_fetch(&mut self, epoch: u64, entity: &str) -> Result<u32, MediaClientError<T::Error>> {
        let mut frame = [0; 266];
        let size = encode_entity_fetch_open(epoch, entity, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, ENTITY_FETCH_OPEN).ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 4 { return Err(MediaClientError::Protocol); }
        let token = u32::from_le_bytes(body.try_into().map_err(|_| MediaClientError::Protocol)?);
        if token == 0 { return Err(MediaClientError::Protocol); }
        Ok(token)
    }

    /// Returns zero only at successful EOF; staged output must be discarded on error.
    pub fn read_fetch(&mut self, epoch: u64, token: u32, offset: u32, bytes: &mut [u8]) -> Result<usize, MediaClientError<T::Error>> {
        let capacity = u16::try_from(bytes.len()).map_err(|_| MediaClientError::Protocol)?;
        let mut frame = [0; 20];
        let size = encode_fetch_request(FETCH_READ, epoch, token, offset, capacity, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, FETCH_READ).ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() > bytes.len() { return Err(MediaClientError::Protocol); }
        bytes[..body.len()].copy_from_slice(body);
        Ok(body.len())
    }

    pub fn stop_fetch(&mut self, epoch: u64, token: u32) -> Result<(), MediaClientError<T::Error>> {
        let mut frame = [0; 14];
        let size = encode_fetch_request(FETCH_STOP, epoch, token, 0, 0, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, FETCH_STOP).ok_or(MediaClientError::Protocol)?;
        match (status, body.is_empty()) {
            (0, true) => Ok(()),
            (status, true) if status < 0 => Err(MediaClientError::Remote(status)),
            _ => Err(MediaClientError::Protocol),
        }
    }

    pub fn start_catalog(&mut self, epoch: u64, root: &str) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_START, epoch, root)
    }

    pub fn start_browser(&mut self, epoch: u64, root: &str) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_BROWSE_START, epoch, root)
    }

    pub fn start_cameras(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_CAMERA_START, epoch, "")
    }

    pub fn start_switches(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_SWITCH_START, epoch, "")
    }

    pub fn start_climates(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_CLIMATE_START, epoch, "")
    }

    pub fn start_sensors(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_SENSOR_START, epoch, "")
    }

    pub fn start_media_players(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_MEDIA_PLAYER_START, epoch, "")
    }

    pub fn start_other_entities(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_OTHER_ENTITIES_START, epoch, "")
    }

    pub fn start_energy(&mut self, epoch: u64) -> Result<u32, MediaClientError<T::Error>> {
        self.start_catalog_mode(CATALOG_ENERGY_START, epoch, "")
    }

    pub fn open_cached(&mut self, category: u8) -> Result<(u32, u32, u32), MediaClientError<T::Error>> {
        let mut frame = [0; 3];
        let size = encode_cache_open(category, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, CATALOG_CACHE_OPEN)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 12 { return Err(MediaClientError::Protocol); }
        let token = u32::from_le_bytes(body[..4].try_into().map_err(|_| MediaClientError::Protocol)?);
        let count = u32::from_le_bytes(body[4..8].try_into().map_err(|_| MediaClientError::Protocol)?);
        let length = u32::from_le_bytes(body[8..12].try_into().map_err(|_| MediaClientError::Protocol)?);
        if token == 0 || count > length || !(2..=MAX_DISCOVERY_CACHE_BYTES as u32).contains(&length) {
            return Err(MediaClientError::Protocol);
        }

        Ok((token, count, length))
    }

    pub fn start_refresh(&mut self, epoch: u64, category: u8) -> Result<u32, MediaClientError<T::Error>> {
        let mut frame = [0; 11];
        let size = encode_refresh_start(epoch, category, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, CATALOG_REFRESH_START)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 4 { return Err(MediaClientError::Protocol); }
        let token = u32::from_le_bytes(body.try_into().map_err(|_| MediaClientError::Protocol)?);
        if token == 0 { return Err(MediaClientError::Protocol); }
        Ok(token)
    }

    pub fn read_cached(&mut self, token: u32, offset: u32, bytes: &mut [u8]) -> Result<(u32, usize), MediaClientError<T::Error>> {
        let mut frame = [0; 10];
        let size = encode_cache_read(token, offset, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, CATALOG_CACHE_READ)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() < 4 || body.len() - 4 > bytes.len() { return Err(MediaClientError::Protocol); }
        let length = u32::from_le_bytes(body[..4].try_into().map_err(|_| MediaClientError::Protocol)?);
        if length as usize > MAX_DISCOVERY_CACHE_BYTES || offset > length || body.len() - 4 > (length - offset) as usize {
            return Err(MediaClientError::Protocol);
        }
        bytes[..body.len() - 4].copy_from_slice(&body[4..]);
        Ok((length, body.len() - 4))
    }

    fn start_catalog_mode(&mut self, op: u8, epoch: u64, root: &str) -> Result<u32, MediaClientError<T::Error>> {
        let mut frame = [0; crate::document_wire::MAX_FRAME];
        let size = encode_catalog_start_op(op, epoch, root, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, op).ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 4 { return Err(MediaClientError::Protocol); }
        let token = u32::from_le_bytes(body.try_into().map_err(|_| MediaClientError::Protocol)?);
        if token == 0 { return Err(MediaClientError::Protocol); }
        Ok(token)
    }

    pub fn catalog_status(&mut self, epoch: u64, token: u32) -> Result<CatalogStatus, MediaClientError<T::Error>> {
        self.catalog_status_with_limit(epoch, token, MAX_MEDIA_IMAGES)
    }

    pub fn discovery_status(&mut self, epoch: u64, token: u32) -> Result<CatalogStatus, MediaClientError<T::Error>> {
        self.catalog_status_with_limit(epoch, token, MAX_DISCOVERY_CACHE_BYTES)
    }

    fn catalog_status_with_limit(&mut self, epoch: u64, token: u32, limit: usize) -> Result<CatalogStatus, MediaClientError<T::Error>> {
        let mut frame = [0; 14];
        let size = encode_catalog_token(CATALOG_STATUS, epoch, token, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, CATALOG_STATUS).ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 5 { return Err(MediaClientError::Protocol); }
        let count = u32::from_le_bytes(body[1..].try_into().map_err(|_| MediaClientError::Protocol)?) as usize;
        match (body[0], count) {
            (0, 0) => Ok(CatalogStatus::Scanning),
            (1, count) if count <= limit => Ok(CatalogStatus::Ready(count)),
            _ => Err(MediaClientError::Protocol),
        }
    }

    /// Return the selected browser directory ID, copied into the caller's buffer.
    pub fn catalog_location<'a>(&mut self, epoch: u64, token: u32, output: &'a mut [u8]) -> Result<&'a str, MediaClientError<T::Error>> {
        let mut frame = [0; 14];
        let size = encode_catalog_token(CATALOG_LOCATION, epoch, token, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut response = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut response).map_err(MediaClientError::Transport)?;
        let (status, body) = crate::document_wire::decode_response(response.get(..size).ok_or(MediaClientError::Protocol)?, CATALOG_LOCATION)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() > output.len() { return Err(MediaClientError::Protocol); }
        let id = core::str::from_utf8(body).map_err(|_| MediaClientError::Protocol)?;
        if !valid_media_id(id) { return Err(MediaClientError::Protocol); }
        output[..body.len()].copy_from_slice(body);
        core::str::from_utf8(&output[..body.len()]).map_err(|_| MediaClientError::Protocol)
    }

    pub fn stop_catalog(&mut self, epoch: u64, token: u32) -> Result<(), MediaClientError<T::Error>> {
        let mut frame = [0; 14];
        let size = encode_catalog_token(CATALOG_STOP, epoch, token, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, CATALOG_STOP).ok_or(MediaClientError::Protocol)?;
        match (status, body.is_empty()) {
            (0, true) => Ok(()),
            (status, true) if status < 0 => Err(MediaClientError::Remote(status)),
            _ => Err(MediaClientError::Protocol),
        }
    }

    pub fn catalog_image_title<'a>(&mut self, epoch: u64, token: u32, index: u32, name: &'a mut [u8]) -> Result<&'a str, MediaClientError<T::Error>> {
        self.catalog_text(CATALOG_IMAGE_TITLE, epoch, token, index, name)
    }

    pub fn catalog_entity_name<'a>(&mut self, epoch: u64, token: u32, index: u32, name: &'a mut [u8]) -> Result<&'a str, MediaClientError<T::Error>> {
        self.catalog_text(CATALOG_ENTITY_NAME, epoch, token, index, name)
    }

    pub fn catalog_bytes(&mut self, epoch: u64, token: u32, offset: u32, output: &mut [u8]) -> Result<(u32, usize), MediaClientError<T::Error>> {
        let mut frame = [0; 18];
        let size = encode_catalog_bytes(epoch, token, offset, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut response = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut response).map_err(MediaClientError::Transport)?;
        let (status, body) = crate::document_wire::decode_response(response.get(..size).ok_or(MediaClientError::Protocol)?, CATALOG_BYTES)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() < 4 || body.len() - 4 > output.len() { return Err(MediaClientError::Protocol); }
        let length = u32::from_le_bytes(body[..4].try_into().map_err(|_| MediaClientError::Protocol)?);
        let count = body.len() - 4;
        if length as usize > MAX_DISCOVERY_CACHE_BYTES || offset > length || count > (length - offset) as usize
            || (offset < length && count == 0) { return Err(MediaClientError::Protocol); }
        output[..count].copy_from_slice(&body[4..]);
        Ok((length, count))
    }

    pub fn live_read(&mut self, epoch: u64, token: u32, offset: u32, output: &mut [u8]) -> Result<(bool, usize), MediaClientError<T::Error>> {
        let mut frame = [0; 18];
        let size = encode_live_read(epoch, token, offset, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut response = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut response).map_err(MediaClientError::Transport)?;
        let (status, body) = crate::document_wire::decode_response(response.get(..size).ok_or(MediaClientError::Protocol)?, CATALOG_LIVE_READ)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.is_empty() || body[0] > 1 || body.len() - 1 > output.len()
            || (offset as usize).saturating_add(body.len() - 1) > MAX_DISCOVERY_CACHE_BYTES {
            return Err(MediaClientError::Protocol);
        }
        let count = body.len() - 1;
        output[..count].copy_from_slice(&body[1..]);
        Ok((body[0] == 1, count))
    }

    fn catalog_text<'a>(&mut self, op: u8, epoch: u64, token: u32, index: u32, name: &'a mut [u8]) -> Result<&'a str, MediaClientError<T::Error>> {
        let mut frame = [0; 18];
        let size = encode_catalog_image_request(op, epoch, token, index, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let (status, body) = crate::document_wire::decode_response(output.get(..size).ok_or(MediaClientError::Protocol)?, op)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.is_empty() || body.len() > 255 || body.len() > name.len() { return Err(MediaClientError::Protocol); }
        let title = core::str::from_utf8(body).map_err(|_| MediaClientError::Protocol)?;
        if title.chars().any(char::is_control) { return Err(MediaClientError::Protocol); }
        name[..body.len()].copy_from_slice(body);
        core::str::from_utf8(&name[..body.len()]).map_err(|_| MediaClientError::Protocol)
    }

    pub fn catalog_child<'a>(&mut self, epoch: u64, token: u32, directory: u32, index: u32, name: &'a mut [u8]) -> Result<Option<(u32, &'a str)>, MediaClientError<T::Error>> {
        let mut frame = [0; 22];
        let size = encode_catalog_directory(CATALOG_CHILD, epoch, token, directory, index, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let (status, body) = crate::document_wire::decode_response(output.get(..size).ok_or(MediaClientError::Protocol)?, CATALOG_CHILD)
            .ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 { return Err(MediaClientError::Protocol); }
        if body.is_empty() { return Ok(None); }
        if body.len() < 4 || body.len() - 4 > name.len() { return Err(MediaClientError::Protocol); }
        let id = u32::from_le_bytes(body[..4].try_into().map_err(|_| MediaClientError::Protocol)?);
        if id == 0 || id as usize >= MAX_MEDIA_DIRECTORIES { return Err(MediaClientError::Protocol); }
        let length = body.len() - 4;
        name[..length].copy_from_slice(&body[4..]);
        let name = core::str::from_utf8(&name[..length]).map_err(|_| MediaClientError::Protocol)?;
        Ok(Some((id, name)))
    }

    pub fn rebase_catalog(&mut self, epoch: u64, token: u32, directory: u32) -> Result<(), MediaClientError<T::Error>> {
        self.navigate_catalog(CATALOG_REBASE, epoch, token, directory)
    }

    pub fn enter_catalog(&mut self, epoch: u64, token: u32, directory: u32) -> Result<(), MediaClientError<T::Error>> {
        self.navigate_catalog(CATALOG_ENTER, epoch, token, directory)
    }

    pub fn up_catalog(&mut self, epoch: u64, token: u32) -> Result<(), MediaClientError<T::Error>> {
        self.navigate_catalog(CATALOG_UP, epoch, token, 0)
    }

    fn navigate_catalog(&mut self, op: u8, epoch: u64, token: u32, directory: u32) -> Result<(), MediaClientError<T::Error>> {
        let mut frame = [0; 18];
        let size = encode_catalog_directory(op, epoch, token, directory, 0, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..size], &mut output).map_err(MediaClientError::Transport)?;
        let (status, body) = crate::document_wire::decode_response(output.get(..size).ok_or(MediaClientError::Protocol)?, op)
            .ok_or(MediaClientError::Protocol)?;
        match (status, body.is_empty()) {
            (0, true) => Ok(()),
            (status, true) if status < 0 => Err(MediaClientError::Remote(status)),
            _ => Err(MediaClientError::Protocol),
        }
    }

    /// Queue a request; an acquired Gallery owner reads its separate inbox.
    pub fn send(&mut self, epoch: u64, request: MediaRequest, content_id: &str) -> Result<u64, MediaClientError<T::Error>> {
        let mut frame = [0; crate::document_wire::MAX_FRAME];
        let length = encode_media(epoch, request, content_id, &mut frame).ok_or(MediaClientError::Protocol)?;
        let mut output = [0; crate::document_wire::MAX_FRAME];
        let size = self.transport.exchange(&frame[..length], &mut output).map_err(MediaClientError::Transport)?;
        let response = output.get(..size).ok_or(MediaClientError::Protocol)?;
        let (status, body) = crate::document_wire::decode_response(response, MEDIA_SEND).ok_or(MediaClientError::Protocol)?;
        if status < 0 && body.is_empty() { return Err(MediaClientError::Remote(status)); }
        if status != 0 || body.len() != 8 { return Err(MediaClientError::Protocol); }
        let id = u64::from_le_bytes(body.try_into().map_err(|_| MediaClientError::Protocol)?);
        if id < 2 { return Err(MediaClientError::Protocol); }
        Ok(id)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub index: usize,
    pub generation: u64,
}

/// Slideshow timing is independent of GIF frame timing.
pub struct Slideshow {
    count: usize,
    current: Option<Selection>,
    generation: u64,
    interval_ms: u64,
    due_ms: u64,
}

impl Slideshow {
    pub fn new(interval_seconds: u32) -> Self {
        let interval_seconds = if interval_seconds == 0 {
            DEFAULT_INTERVAL_SECONDS
        } else {
            interval_seconds.min(MAX_INTERVAL_SECONDS)
        };
        Self { count: 0, current: None, generation: 0, interval_ms: u64::from(interval_seconds) * 1000, due_ms: 0 }
    }

    fn select(&mut self, index: usize, now_ms: u64) -> Selection {
        self.generation = self.generation.wrapping_add(1);
        let selection = Selection { index, generation: self.generation };
        self.current = Some(selection);
        self.due_ms = now_ms.saturating_add(self.interval_ms);
        selection
    }

    /// Replace the current file list and invalidate any in-flight image load.
    pub fn replace(&mut self, count: usize, now_ms: u64) -> Option<Selection> {
        self.count = count;
        if count == 0 {
            self.current = None;
            self.due_ms = 0;
            None
        } else {
            Some(self.select(0, now_ms))
        }
    }

    pub fn current(&self) -> Option<Selection> {
        self.current
    }

    pub fn accepts(&self, selection: Selection) -> bool {
        self.current == Some(selection)
    }

    pub fn next(&mut self, now_ms: u64) -> Option<Selection> {
        let current = self.current?;
        if self.count <= 1 {
            self.due_ms = now_ms.saturating_add(self.interval_ms);
            return None;
        }
        Some(self.select((current.index + 1) % self.count, now_ms))
    }

    pub fn previous(&mut self, now_ms: u64) -> Option<Selection> {
        let current = self.current?;
        if self.count <= 1 {
            self.due_ms = now_ms.saturating_add(self.interval_ms);
            return None;
        }
        let index = if current.index == 0 { self.count - 1 } else { current.index - 1 };
        Some(self.select(index, now_ms))
    }

    pub fn tick(&mut self, now_ms: u64) -> Option<Selection> {
        if self.current.is_none() || now_ms < self.due_ms {
            return None;
        }
        self.next(now_ms)
    }
}

/// Interpret an existing gallery tile without modifying its persisted JSON.
pub fn settings(tile: &Value) -> Result<Settings<'_>, Error> {
    if tile.get("type").and_then(Value::as_i64) != Some(TILE_GALLERY) {
        return Err(Error::NotGallery);
    }

    let interval = tile.get("gallery_interval").and_then(Value::as_i64).unwrap_or(10);
    let interval_seconds = if interval <= 0 {
        DEFAULT_INTERVAL_SECONDS
    } else {
        interval.min(i64::from(MAX_INTERVAL_SECONDS)) as u32
    };

    let source = match tile.get("gallery_source").and_then(Value::as_i64).unwrap_or(0) {
        1 => {
            let entity = tile.get("entity_id")
                .or_else(|| tile.get("gallery_entity"))
                .or_else(|| tile.get("sensor_entity"))
                .and_then(Value::as_str)
                .ok_or(Error::InvalidImageEntity)?;
            if !valid_entity_id(entity) {
                return Err(Error::InvalidImageEntity);
            }
            Source::ImageEntity(entity)
        }
        2 => {
            let folder = tile.get("gallery_media_folder").and_then(Value::as_str).unwrap_or("");
            if !valid_media_id(folder) {
                return Err(Error::InvalidMediaFolder);
            }
            Source::MediaFolder(folder)
        }
        _ => {
            let path = tile.get("gallery_path").and_then(Value::as_str).unwrap_or("")
                .trim_matches(['/', '\\']);
            if path.contains("..") || path.contains(':') || path.chars().any(char::is_control) {
                return Err(Error::InvalidSdPath);
            }
            Source::SdFolder(if path.is_empty() { "gallery" } else { path })
        }
    };

    Ok(Settings { source, interval_seconds })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::ToString};

    #[test]
    fn catalog_requests_are_versioned_and_reject_invalid_tokens() {
        let mut frame = [0; crate::document_wire::MAX_FRAME];
        let size = encode_catalog_start(3, "media-source://photos", &mut frame).unwrap();
        assert_eq!(decode_catalog_start(&frame[..size]), Some((3, "media-source://photos")));
        assert!(decode_catalog_start(&frame[..size - 1]).is_none());
        assert!(encode_catalog_start(0, "media-source://photos", &mut frame).is_none());
        assert!(encode_catalog_start(3, "https://example.test/secret", &mut frame).is_none());
        for op in [CATALOG_STATUS, CATALOG_STOP, CATALOG_LOCATION] {
            let size = encode_catalog_token(op, 3, 5, &mut frame).unwrap();
            assert_eq!(decode_catalog_token(&frame[..size]), Some((op, 3, 5)));
            assert!(decode_catalog_token(&frame[..size - 1]).is_none());
            assert!(decode_catalog_token(&frame[..size + 1]).is_none());
            assert!(encode_catalog_token(op, 3, 0, &mut frame).is_none());
            assert!(encode_catalog_token(op, 0, 5, &mut frame).is_none());
        }
    }

    #[test]
    fn catalog_directory_frames_reject_malformed_requests() {
        let mut frame = [0; 23];
        for op in [CATALOG_CHILD, CATALOG_REBASE] {
            let size = encode_catalog_directory(op, 3, 5, 7, 0, &mut frame).unwrap();
            assert_eq!(decode_catalog_directory(&frame[..size]), Some((op, 3, 5, 7, 0)));
            assert!(decode_catalog_directory(&frame[..size - 1]).is_none());
            assert!(decode_catalog_directory(&frame[..size + 1]).is_none());
            frame[0] ^= 1;
            assert!(decode_catalog_directory(&frame[..size]).is_none());
            frame[0] ^= 1;
            frame[2..10].fill(0);
            assert!(decode_catalog_directory(&frame[..size]).is_none());
            assert!(encode_catalog_directory(op, 3, 0, 7, 0, &mut frame).is_none());
            assert!(encode_catalog_directory(op, 3, 5, MAX_MEDIA_DIRECTORIES as u32, 0, &mut frame).is_none());
        }
        assert!(encode_catalog_directory(CATALOG_CHILD, 3, 5, 7, MAX_MEDIA_DIRECTORIES as u32, &mut frame).is_none());
        assert!(encode_catalog_directory(CATALOG_REBASE, 3, 5, 7, 1, &mut frame).is_none());
        for (op, directory) in [(CATALOG_ENTER, 1), (CATALOG_UP, 0)] {
            let size = encode_catalog_directory(op, 3, 5, directory, 0, &mut frame).unwrap();
            assert_eq!(decode_catalog_directory(&frame[..size]), Some((op, 3, 5, directory, 0)));
            assert!(decode_catalog_directory(&frame[..size - 1]).is_none());
        }
        assert!(encode_catalog_directory(CATALOG_ENTER, 3, 5, 0, 0, &mut frame).is_none());
        assert!(encode_catalog_directory(CATALOG_UP, 3, 5, 1, 0, &mut frame).is_none());
        let mut start = [0; 128];
        let size = encode_catalog_start_op(CATALOG_BROWSE_START, 3, "media-source://photos", &mut start).unwrap();
        assert_eq!(decode_catalog_start_op(&start[..size]), Some((CATALOG_BROWSE_START, 3, "media-source://photos")));
        assert!(decode_catalog_start(&start[..size]).is_none());
    }

    #[test]
    fn fetch_requests_bind_epoch_token_and_sequential_offset() {
            let mut frame = [0; 20];
            let size = encode_fetch_open(3, 5, 7, &mut frame).unwrap();
            assert_eq!(decode_fetch_open(&frame[..size]), Some((3, 5, 7)));
            assert!(encode_fetch_open(3, 5, MAX_MEDIA_IMAGES as u32, &mut frame).is_none());
            let size = encode_fetch_request(FETCH_READ, 3, 9, 15, 128, &mut frame).unwrap();
            assert_eq!(decode_fetch_request(&frame[..size]), Some((FETCH_READ, 3, 9, 15, 128)));
            assert!(decode_fetch_request(&frame[..size - 1]).is_none());
            assert!(encode_fetch_request(FETCH_READ, 3, 9, 15, 0, &mut frame).is_none());
            let size = encode_fetch_request(FETCH_STOP, 3, 9, 0, 0, &mut frame).unwrap();
            assert_eq!(decode_fetch_request(&frame[..size]), Some((FETCH_STOP, 3, 9, 0, 0)));
    }

    #[test]
    fn entity_fetch_open_validates_epoch_entity_and_frame() {
        let mut frame = [0; 266];
        let length = encode_entity_fetch_open(3, "image.front", &mut frame).unwrap();
        assert_eq!(decode_entity_fetch_open(&frame[..length]), Some((3, "image.front")));
        assert!(decode_entity_fetch_open(&frame[..length - 1]).is_none());
        assert!(encode_entity_fetch_open(0, "image.front", &mut frame).is_none());
        assert!(encode_entity_fetch_open(3, "../invalid", &mut frame).is_none());
        assert!(encode_entity_fetch_open(3, "image.front", &mut [0; 11]).is_none());
        frame[10] += 1;
        assert!(decode_entity_fetch_open(&frame[..length]).is_none());
    }
    use serde_json::json;

    #[test]
    fn sd_defaults_and_interval_match_existing_gallery() {
        assert_eq!(
            settings(&json!({"type": 22})),
            Ok(Settings { source: Source::SdFolder("gallery"), interval_seconds: 10 })
        );
        assert_eq!(
            settings(&json!({"type": 22, "gallery_path": "/photos/", "gallery_interval": 90000})),
            Ok(Settings { source: Source::SdFolder("photos"), interval_seconds: 86400 })
        );
        assert_eq!(settings(&json!({"type": 22, "gallery_interval": 0})).unwrap().interval_seconds, 10);
    }

    #[test]
    fn supports_existing_image_entity_and_media_fields() {
        for field in ["entity_id", "gallery_entity", "sensor_entity"] {
            let mut tile = json!({"type": 22, "gallery_source": 1});
            tile[field] = json!("image.front_door");
            assert_eq!(settings(&tile).unwrap().source, Source::ImageEntity("image.front_door"));
        }
        assert_eq!(
            settings(&json!({"type": 22, "gallery_source": 2, "gallery_media_folder": "media-source://media_source/local/photos"}))
                .unwrap().source,
            Source::MediaFolder("media-source://media_source/local/photos")
        );
    }

    #[test]
    fn rejects_invalid_sources_and_traversal() {
        assert_eq!(settings(&json!({"type": 21})), Err(Error::NotGallery));
        assert_eq!(settings(&json!({"type": 22, "gallery_path": "../secret"})), Err(Error::InvalidSdPath));
        assert_eq!(settings(&json!({"type": 22, "gallery_source": 1, "entity_id": "invalid"})), Err(Error::InvalidImageEntity));
        assert_eq!(settings(&json!({"type": 22, "gallery_source": 2, "gallery_media_folder": "https://example.test/"})), Err(Error::InvalidMediaFolder));
        assert_eq!(settings(&json!({"type": 22, "gallery_source": 2, "gallery_media_folder": format!("media-source://{}", "a".repeat(1024))})), Err(Error::InvalidMediaFolder));
    }

    #[test]
    fn slideshow_advances_wraps_and_invalidates_old_selections() {
        let mut show = Slideshow::new(10);
        assert_eq!(show.tick(10_000), None);
        let first = show.replace(3, 100).unwrap();
        assert_eq!(first.index, 0);
        assert_eq!(show.tick(10_099), None);
        let second = show.tick(10_100).unwrap();
        assert_eq!(second.index, 1);
        assert!(!show.accepts(first));
        assert!(show.accepts(second));
        assert_eq!(show.previous(11_000).unwrap().index, 0);
        assert_eq!(show.previous(12_000).unwrap().index, 2);
        assert_eq!(show.tick(21_999), None);
        assert_eq!(show.tick(22_000).unwrap().index, 0);
        assert_eq!(show.replace(0, 23_000), None);
        assert!(!show.accepts(first));
        assert_eq!(show.next(24_000), None);
    }

    #[test]
    fn single_image_does_not_restart_animated_gif_on_each_tick() {
        let mut show = Slideshow::new(1);
        let first = show.replace(1, 0).unwrap();
        assert_eq!(show.tick(1000), None);
        assert_eq!(show.next(1001), None);
        assert_eq!(show.tick(2000), None);
        assert!(show.accepts(first));
        let reloaded = show.replace(1, 2001).unwrap();
        assert!(!show.accepts(first));
        assert!(show.accepts(reloaded));
    }

    #[test]
    fn media_requests_escape_unicode_and_validate_ids() {
        let content_id = "media-source://media_source/local/ä\"\\photos";
        for (request, command) in [
            (MediaRequest::Browse, "media_source/browse_media"),
            (MediaRequest::Resolve, "media_source/resolve_media"),
        ] {
            let output = media_request(42, request, content_id).unwrap();
            let value: Value = serde_json::from_str(&output).unwrap();
            assert_eq!(value["id"], 42);
            assert_eq!(value["type"], command);
            assert_eq!(value["media_content_id"], content_id);
        }
        assert!(media_request(1, MediaRequest::Browse, "").is_ok());
        assert_eq!(media_request(1, MediaRequest::Resolve, ""), Err(Error::InvalidRequest));
        assert_eq!(media_request(0, MediaRequest::Browse, ""), Err(Error::InvalidRequest));
        assert_eq!(media_request(1, MediaRequest::Browse, "media-source://bad\nid"), Err(Error::InvalidRequest));
    }

    #[test]
    fn image_signatures_extensions_and_limits_follow_gallery_sources() {
        assert_eq!(image_format(b"\xff\xd8"), Some(ImageFormat::Jpeg));
        assert_eq!(image_format(b"\x89PNG\r\n\x1a\n"), Some(ImageFormat::Png));
        assert_eq!(image_format(b"GIF87a"), Some(ImageFormat::Gif));
        assert_eq!(image_format(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(image_format(b"\x89PNG"), None);
        assert!(is_sd_image("photo.JPEG"));
        assert!(is_sd_image("photo.gif"));
        assert!(!is_sd_image(".hidden.jpg"));
        assert!(!is_sd_image("../photo.jpg"));
        assert!(!is_sd_image("photo.webp"));
        assert_eq!(image_limit(Source::SdFolder("gallery"), ImageFormat::Jpeg), 10 * 1024 * 1024);
        assert_eq!(image_limit(Source::MediaFolder("media-source://local"), ImageFormat::Jpeg), 32 * 1024 * 1024);
        assert_eq!(image_limit(Source::MediaFolder("media-source://local"), ImageFormat::Png), 10 * 1024 * 1024);
        assert_eq!(image_limit(Source::ImageEntity("image.front"), ImageFormat::Jpeg), 512 * 1024);
    }

    #[test]
    fn authenticated_media_urls_do_not_leak_tokens_across_origins() {
        let base = "https://ha.example:8123/base";
        assert_eq!(
            authenticated_media_url(base, "/api/image_proxy/image.front?token=abc").unwrap(),
            "https://ha.example:8123/base/api/image_proxy/image.front?token=abc"
        );
        assert_eq!(
            authenticated_media_url(base, "api/media_source/item").unwrap(),
            "https://ha.example:8123/base/api/media_source/item"
        );
        assert!(authenticated_media_url(base, "https://HA.EXAMPLE:8123/api/picture").is_ok());
        for url in [
            "https://ha.example.evil:8123/api", "https://user@ha.example:8123/api",
            "http://ha.example:8123/api", "https://ha.example/api", "//evil.example/x",
            "file://evil", "https://ha.example:8123\\@evil.example/x",
            "/path#fragment", "/path\r\nAuthorization:bad",
        ] {
            assert!(authenticated_media_url(base, url).is_err(), "{url}");
        }
    }

    #[test]
    fn image_entity_prefers_picture_and_falls_back_to_image_proxy() {
        let base = "https://ha.example";
        assert_eq!(
            image_entity_url(base, "image.front", None).unwrap(),
            "https://ha.example/api/image_proxy/image.front"
        );
        assert_eq!(
            image_entity_url(base, "image.front", Some("/local/front.png")).unwrap(),
            "https://ha.example/local/front.png"
        );
        assert_eq!(image_entity_url(base, "not-valid", None), Err(Error::InvalidImageEntity));
        assert_eq!(
            image_entity_url(base, "image.front", Some("https://elsewhere.test/picture")),
            Err(Error::UntrustedOrigin)
        );
    }

    #[test]
    fn external_media_urls_are_never_classified_as_authenticated() {
        let base = "https://ha.example:8123";
        assert_eq!(
            classify_media_url(base, "/api/image").unwrap(),
            MediaUrl::HomeAssistant("https://ha.example:8123/api/image".to_string())
        );
        for url in [
            "https://other.example/image?sig=secret",
            "https://ha.example.evil:8123/image",
            "http://ha.example:8123/image",
        ] {
            assert_eq!(classify_media_url(base, url).unwrap(), MediaUrl::External(url.to_string()));
        }
        for url in ["//evil.example/image", "https://user@evil.example/a", "file://evil", "https://evil.example/a#fragment"] {
            assert!(classify_media_url(base, url).is_err());
        }
        for url in [
            MediaUrl::HomeAssistant("https://ha.example/image?token=secret".to_string()),
            MediaUrl::External("https://other.example/image?sig=secret".to_string()),
        ] {
            assert!(!alloc::format!("{url:?}").contains("secret"));
        }
    }

    #[test]
    fn media_wire_checks_version_epoch_length_and_request() {
        let mut frame = [0; crate::document_wire::MAX_FRAME];
        let id = "media-source://media_source/local/ä";
        let length = encode_media(17, MediaRequest::Resolve, id, &mut frame).unwrap();
        assert_eq!(decode_media(&frame[..length]), Some((17, MediaRequest::Resolve, id)));
        assert!(encode_media(0, MediaRequest::Browse, "", &mut frame).is_none());
        assert!(encode_media(1, MediaRequest::Resolve, "", &mut frame).is_none());
        assert!(encode_media(1, MediaRequest::Browse, id, &mut frame[..MEDIA_HEADER]).is_none());
        assert!(decode_media(&frame[..length - 1]).is_none());
        frame[10] = 2;
        assert!(decode_media(&frame[..length]).is_none());
    }

    #[test]
    fn fetch_client_rejects_bad_frames_and_preserves_backpressure() {
        struct Mock { status: i32, body: alloc::vec::Vec<u8> }
        impl crate::document_client::Transport for Mock {
            type Error = ();
            fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, ()> {
                match request[1] {
                    FETCH_OPEN => assert_eq!(decode_fetch_open(request), Some((1, 2, 3))),
                    ENTITY_FETCH_OPEN => assert_eq!(decode_entity_fetch_open(request), Some((1, "image.front"))),
                    FETCH_READ => assert_eq!(decode_fetch_request(request), Some((FETCH_READ, 1, 4, 5, 3))),
                    FETCH_STOP => assert_eq!(decode_fetch_request(request), Some((FETCH_STOP, 1, 4, 0, 0))),
                    _ => panic!("unexpected operation"),
                }
                Ok(crate::document_wire::encode_response(output, request[1], self.status, &self.body).unwrap())
            }
        }
        let mut client = MediaClient::new(Mock { status: 0, body: 4u32.to_le_bytes().to_vec() });
        assert_eq!(client.open_fetch(1, 2, 3).unwrap(), 4);
        assert_eq!(client.open_entity_fetch(1, "image.front").unwrap(), 4);
        let mut client = MediaClient::new(Mock { status: 0, body: 0u32.to_le_bytes().to_vec() });
        assert!(matches!(client.open_entity_fetch(1, "image.front"), Err(MediaClientError::Protocol)));
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![1, 2, 3] });
        let mut bytes = [0; 3];
        assert_eq!(client.read_fetch(1, 4, 5, &mut bytes).unwrap(), 3);
        assert_eq!(bytes, [1, 2, 3]);
        let mut client = MediaClient::new(Mock { status: -35, body: alloc::vec![] });
        assert!(matches!(client.read_fetch(1, 4, 5, &mut bytes), Err(MediaClientError::Remote(-35))));
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![1, 2, 3, 4] });
        assert!(matches!(client.read_fetch(1, 4, 5, &mut bytes), Err(MediaClientError::Protocol)));
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![] });
        assert!(client.stop_fetch(1, 4).is_ok());
    }

    #[test]
    fn media_client_checks_reply_and_preserves_remote_errors() {
        struct Mock { status: i32, id: u64 }
        impl crate::document_client::Transport for Mock {
            type Error = ();
            fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, ()> {
                assert_eq!(decode_media(request), Some((1, MediaRequest::Browse, "")));
                let id = self.id.to_le_bytes();
                let body = if self.status == 0 { &id[..] } else { &[][..] };
                Ok(crate::document_wire::encode_response(output, MEDIA_SEND, self.status, body).unwrap())
            }
        }
        let mut client = MediaClient::new(Mock { status: 0, id: 2 });
        assert_eq!(client.send(1, MediaRequest::Browse, "").unwrap(), 2);
        let mut client = MediaClient::new(Mock { status: -34, id: 0 });
        assert!(matches!(client.send(1, MediaRequest::Browse, ""), Err(MediaClientError::Remote(-34))));
        let mut client = MediaClient::new(Mock { status: 0, id: 1 });
        assert!(matches!(client.send(1, MediaRequest::Browse, ""), Err(MediaClientError::Protocol)));
    }

    #[test]
    fn catalog_client_validates_results_and_preserves_remote_errors() {
        struct Mock { status: i32, body: alloc::vec::Vec<u8> }
        impl crate::document_client::Transport for Mock {
            type Error = ();
            fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, ()> {
                match request[1] {
                    CATALOG_START => assert_eq!(decode_catalog_start(request), Some((1, "media-source://photos"))),
                    op => assert_eq!(decode_catalog_token(request), Some((op, 1, 7))),
                }
                Ok(crate::document_wire::encode_response(output, request[1], self.status, &self.body).unwrap())
            }
        }
        let mut client = MediaClient::new(Mock { status: 0, body: 7u32.to_le_bytes().to_vec() });
        assert_eq!(client.start_catalog(1, "media-source://photos").unwrap(), 7);
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![0, 0, 0, 0, 0] });
        assert_eq!(client.catalog_status(1, 7).unwrap(), CatalogStatus::Scanning);
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![1, 3, 0, 0, 0] });
        assert_eq!(client.catalog_status(1, 7).unwrap(), CatalogStatus::Ready(3));
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![0, 1, 0, 0, 0] });
        assert!(matches!(client.catalog_status(1, 7), Err(MediaClientError::Protocol)));
        let mut client = MediaClient::new(Mock { status: -34, body: alloc::vec![] });
        assert!(matches!(client.catalog_status(1, 7), Err(MediaClientError::Remote(-34))));
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![] });
        assert!(client.stop_catalog(1, 7).is_ok());
    }

    #[test]
    fn catalog_location_client_checks_frame_id_and_buffer() {
        struct Mock { status: i32, body: alloc::vec::Vec<u8> }
        impl crate::document_client::Transport for Mock {
            type Error = ();
            fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, ()> {
                assert_eq!(decode_catalog_token(request), Some((CATALOG_LOCATION, 3, 5)));
                Ok(crate::document_wire::encode_response(output, CATALOG_LOCATION, self.status, &self.body).unwrap())
            }
        }
        let mut output = [0; MAX_MEDIA_ID_BYTES];
        let mut client = MediaClient::new(Mock { status: 0, body: "media-source://folder/ä".as_bytes().to_vec() });
        assert_eq!(client.catalog_location(3, 5, &mut output).unwrap(), "media-source://folder/ä");
        assert!(matches!(client.catalog_location(0, 5, &mut output), Err(MediaClientError::Protocol)));
        assert!(matches!(client.catalog_location(3, 0, &mut output), Err(MediaClientError::Protocol)));
        assert!(matches!(client.catalog_location(3, 5, &mut output[..4]), Err(MediaClientError::Protocol)));
        for body in [b"https://example.test/signed?token=secret".as_slice(), b"media-source://bad\nid", b"media-source://\xff", b""] {
            let mut client = MediaClient::new(Mock { status: 0, body: body.to_vec() });
            assert!(matches!(client.catalog_location(3, 5, &mut output), Err(MediaClientError::Protocol)));
        }
        let mut oversized = b"media-source://".to_vec();
        oversized.resize(MAX_MEDIA_ID_BYTES + 1, b'a');
        let mut client = MediaClient::new(Mock { status: 0, body: oversized });
        let mut large_output = [0; MAX_MEDIA_ID_BYTES + 1];
        assert!(matches!(client.catalog_location(3, 5, &mut large_output), Err(MediaClientError::Protocol)));
        let mut client = MediaClient::new(Mock { status: -34, body: alloc::vec![] });
        assert!(matches!(client.catalog_location(3, 5, &mut output), Err(MediaClientError::Remote(-34))));
        let mut client = MediaClient::new(Mock { status: -34, body: b"media-source://folder".to_vec() });
        assert!(matches!(client.catalog_location(3, 5, &mut output), Err(MediaClientError::Protocol)));
    }

    #[test]
    fn catalog_image_title_checks_bounds_and_response() {
        struct Mock { status: i32, body: alloc::vec::Vec<u8> }
        impl crate::document_client::Transport for Mock {
            type Error = ();
            fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, ()> {
                assert_eq!(decode_catalog_image_request(request), Some((CATALOG_IMAGE_TITLE, 3, 5, 2)));
                Ok(crate::document_wire::encode_response(output, CATALOG_IMAGE_TITLE, self.status, &self.body).unwrap())
            }
        }
        let mut output = [0; 128];
        let mut client = MediaClient::new(Mock { status: 0, body: "Photo ä.jpg".as_bytes().to_vec() });
        assert_eq!(client.catalog_image_title(3, 5, 2, &mut output).unwrap(), "Photo ä.jpg");
        assert!(matches!(client.catalog_image_title(3, 5, MAX_MEDIA_IMAGES as u32, &mut output), Err(MediaClientError::Protocol)));
        assert!(matches!(client.catalog_image_title(3, 5, 2, &mut output[..2]), Err(MediaClientError::Protocol)));
        for body in [b"".as_slice(), b"bad\nname", b"\xff"] {
            let mut client = MediaClient::new(Mock { status: 0, body: body.to_vec() });
            assert!(matches!(client.catalog_image_title(3, 5, 2, &mut output), Err(MediaClientError::Protocol)));
        }
        let mut long_output = [0; 256];
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![b'a'; 255] });
        assert_eq!(client.catalog_image_title(3, 5, 2, &mut long_output).unwrap().len(), 255);
        let mut client = MediaClient::new(Mock { status: 0, body: alloc::vec![b'a'; 256] });
        assert!(matches!(client.catalog_image_title(3, 5, 2, &mut long_output), Err(MediaClientError::Protocol)));
        let mut client = MediaClient::new(Mock { status: -36, body: alloc::vec![] });
        assert!(matches!(client.catalog_image_title(3, 5, 2, &mut output), Err(MediaClientError::Remote(-36))));
    }
}
