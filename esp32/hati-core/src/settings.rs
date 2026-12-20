//! Portable Home Assistant settings validation and admin update semantics.

use alloc::{borrow::ToOwned, string::String, vec::Vec};
use serde_json::Value;

pub const MAX_ADMIN_SETTINGS_BYTES: usize = 1024;

pub enum AdminHomeAssistantChange {
    Clear,
    Set { url: String, token: Option<String> },
}

pub fn normalize_ha_base_url(input: &str) -> Option<String> {
    let url = input.trim().trim_end_matches('/');
    let authority_and_path = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = authority_and_path.split('/').next()?;
    if url.len() > 255
        || authority.is_empty()
        || authority.contains('@')
        || url.contains(['?', '#', '\\'])
        || !url.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return None;
    }
    Some(url.to_owned())
}

pub fn valid_ha_token(token: &str) -> bool {
    token.len() <= 255 && token.bytes().all(|byte| byte.is_ascii_graphic())
}

pub fn home_assistant_settings_json(settings: Option<&(String, String)>) -> Result<Vec<u8>, serde_json::Error> {
    let (url, token_configured) = settings.map(|(url, _)| (url.as_str(), true)).unwrap_or(("", false));
    serde_json::to_vec(&serde_json::json!({
        "home_assistant_url": url,
        "home_assistant_token_configured": token_configured
    }))
}

pub fn parse_admin_home_assistant_settings(body: &[u8]) -> Result<AdminHomeAssistantChange, &'static str> {
    if body.len() > MAX_ADMIN_SETTINGS_BYTES {
        return Err("Home Assistant settings are too large");
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| "invalid settings JSON")?;
    let object = value.as_object().ok_or("invalid settings JSON")?;
    if object.len() == 1 && object.get("clear") == Some(&Value::Bool(true)) {
        return Ok(AdminHomeAssistantChange::Clear);
    }
    if object.contains_key("clear") {
        return Err("invalid settings JSON");
    }

    let url = value
        .get("home_assistant_url")
        .and_then(Value::as_str)
        .and_then(normalize_ha_base_url)
        .ok_or("invalid Home Assistant HTTP or HTTPS URL")?;

    let token = match value.get("home_assistant_token") {
        Some(Value::String(token)) if !token.is_empty() => {
            if !valid_ha_token(token) {
                return Err("invalid Home Assistant token");
            }
            Some(token.clone())
        }
        Some(Value::String(_)) | None => None,
        Some(_) => return Err("invalid Home Assistant token"),
    };
    Ok(AdminHomeAssistantChange::Set { url, token })
}

pub fn resolve_admin_home_assistant_settings(
    change: AdminHomeAssistantChange,
    current: Option<(String, String)>,
) -> Result<Option<(String, String)>, &'static str> {
    match change {
        AdminHomeAssistantChange::Clear => Ok(None),
        AdminHomeAssistantChange::Set { url, token: Some(token) } => Ok(Some((url, token))),
        AdminHomeAssistantChange::Set { url, token: None } => {
            let token = current.map(|(_, token)| token).filter(|token| !token.is_empty());
            token.map(|token| Some((url, token))).ok_or("Home Assistant token is required")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn admin_settings_parser_rejects_oversized_input() {
        assert!(matches!(
            parse_admin_home_assistant_settings(&vec![b' '; MAX_ADMIN_SETTINGS_BYTES + 1]),
            Err("Home Assistant settings are too large")
        ));
    }
}
