//! Bounded, allocation-free HTTP metadata shared by the OS and native apps.
#![no_std]

pub const MAX_METHOD: usize = 16;
pub const MAX_URI: usize = 2048;
pub const MAX_HEADERS: usize = 16;
pub const MAX_HEADER_NAME: usize = 64;
pub const MAX_HEADER_VALUE: usize = 1024;
pub const MAX_HEADER_BLOCK: usize = 4096;
pub const MAX_BODY: usize = 64 * 1024;
pub const MAX_REQUEST: usize = 72 * 1024;
pub const MAX_REQUEST_HEAD: usize = 12 + MAX_METHOD + MAX_URI + MAX_HEADER_BLOCK;
pub const REQUEST_PREFIX: usize = 12;

/// Internal HTTPS transport request from an authorized app, never sent to the client.
pub const SCREENSHOT_HEADER: &str = "X-ESP32OS-Screenshot";
pub const SCREENSHOT_VALUE: &str = "capture";
pub const REMOTE_HEADER: &str = "X-ESP32OS-Remote";
pub const REMOTE_VALUE: &str = "authorized";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    TooLarge,
    BufferTooSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramingError {
    Unsupported,
    LengthRequired,
    Invalid,
    TooLarge,
}

/// Check the visible framing against the HTTP server's parsed body length.
/// The transport must reject duplicate framing headers before calling this.
pub fn request_body_length(
    method: &str, content_length: Option<&str>, has_transfer_encoding: bool, parsed_length: usize,
) -> Result<usize, FramingError> {
    if has_transfer_encoding { return Err(FramingError::Unsupported); }
    let length = match content_length {
        Some(value) => {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(FramingError::Invalid);
            }
            value.parse::<usize>().map_err(|_| FramingError::Invalid)?
        }
        None if matches!(method, "POST" | "PUT" | "PATCH") => return Err(FramingError::LengthRequired),
        None => 0,
    };
    if length > MAX_BODY { return Err(FramingError::TooLarge); }
    if length != parsed_length { return Err(FramingError::Invalid); }
    Ok(length)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header<'a> {
    pub name: &'a str,
    pub value: &'a str,
}

pub fn is_screenshot_response(
    method: &str, uri: &str, request_length: usize, status: u16, body_length: usize, headers: Headers<'_>,
) -> bool {
    let path = uri.split_once('?').map_or(uri, |(path, _)| path);
    method == "GET" && path == "/admin/screenshot" && request_length == 0 && status == 204 && body_length == 0
        && headers.filter(|header| header.name.eq_ignore_ascii_case(SCREENSHOT_HEADER)
            && header.value == SCREENSHOT_VALUE).count() == 1
}

pub fn is_remote_response(
    method: &str, uri: &str, request_length: usize, status: u16, body_length: usize, headers: Headers<'_>,
) -> bool {
    method == "PUT" && matches!(uri, "/admin/remote/start" | "/admin/remote/step" | "/admin/remote/close")
        && request_length <= 4096 && body_length == request_length && status == 200
        && headers.filter(|header| header.name.eq_ignore_ascii_case(REMOTE_HEADER)
            && header.value == REMOTE_VALUE).count() == 1
}

#[derive(Clone, Copy)]
pub struct Headers<'a> {
    bytes: &'a [u8],
    remaining: u16,
}

impl<'a> Iterator for Headers<'a> {
    type Item = Header<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 { return None; }
        let name_len = self.bytes[0] as usize;
        let value_len = u16::from_le_bytes([self.bytes[1], self.bytes[2]]) as usize;
        let name_end = 3 + name_len;
        let end = name_end + value_len;
        // The constructor validates all lengths and ASCII before creating this iterator.
        let name = core::str::from_utf8(&self.bytes[3..name_end]).ok()?;
        let value = core::str::from_utf8(&self.bytes[name_end..end]).ok()?;
        self.bytes = &self.bytes[end..];
        self.remaining -= 1;
        Some(Header { name, value })
    }
}

pub struct Request<'a> {
    pub method: &'a str,
    pub uri: &'a str,
    pub headers: Headers<'a>,
    pub body: &'a [u8],
}

pub struct RequestHead<'a> {
    pub method: &'a str,
    pub uri: &'a str,
    pub headers: Headers<'a>,
    pub body_offset: usize,
    pub body_length: usize,
}

fn token(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(|&b|
        b.is_ascii_alphanumeric() || matches!(b, b'!' | b'#' | b'$' | b'%' | b'&' |
            b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'))
}

fn valid_header(header: Header<'_>, response: bool) -> bool {
    token(header.name.as_bytes())
        && header.name.len() <= MAX_HEADER_NAME
        && header.value.len() <= MAX_HEADER_VALUE
        && header.value.bytes().all(|b| b == b'\t' || (b' '..=b'~').contains(&b))
        && (!response || ![
            "connection", "content-length", "transfer-encoding", "upgrade", "trailer",
            "keep-alive", "proxy-connection",
        ].iter().any(|name| header.name.eq_ignore_ascii_case(name)))
}

fn valid_request(method: &str, uri: &str, body_len: usize) -> Result<(), Error> {
    if method.len() > MAX_METHOD || uri.len() > MAX_URI || body_len > MAX_BODY {
        return Err(Error::TooLarge);
    }
    if !token(method.as_bytes()) || !uri.starts_with('/')
        || !uri.bytes().all(|b| (b'!'..=b'~').contains(&b) && b != b'#')
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn header_block_len(headers: &[Header<'_>], response: bool) -> Result<usize, Error> {
    if headers.len() > MAX_HEADERS { return Err(Error::TooLarge); }
    let mut length = 2;
    for (index, &header) in headers.iter().enumerate() {
        if header.name.len() > MAX_HEADER_NAME || header.value.len() > MAX_HEADER_VALUE {
            return Err(Error::TooLarge);
        }
        if !valid_header(header, response)
            || (!(response && header.name.eq_ignore_ascii_case("set-cookie"))
                && headers[..index].iter().any(|other| other.name.eq_ignore_ascii_case(header.name)))
        {
            return Err(Error::Invalid);
        }
        length += 3 + header.name.len() + header.value.len();
    }
    if length > MAX_HEADER_BLOCK { return Err(Error::TooLarge); }
    Ok(length)
}

fn write_headers(headers: &[Header<'_>], output: &mut [u8]) {
    output[..2].copy_from_slice(&(headers.len() as u16).to_le_bytes());
    let mut at = 2;
    for header in headers {
        output[at] = header.name.len() as u8;
        output[at + 1..at + 3].copy_from_slice(&(header.value.len() as u16).to_le_bytes());
        at += 3;
        output[at..at + header.name.len()].copy_from_slice(header.name.as_bytes());
        at += header.name.len();
        output[at..at + header.value.len()].copy_from_slice(header.value.as_bytes());
        at += header.value.len();
    }
}

fn parse_headers(bytes: &[u8], response: bool) -> Result<(Headers<'_>, usize), Error> {
    if bytes.len() < 2 { return Err(Error::Invalid); }
    let count = u16::from_le_bytes([bytes[0], bytes[1]]);
    if count as usize > MAX_HEADERS { return Err(Error::TooLarge); }
    let mut at = 2usize;
    let mut names = [""; MAX_HEADERS];
    for index in 0..count as usize {
        if bytes.len().saturating_sub(at) < 3 { return Err(Error::Invalid); }
        let name_len = bytes[at] as usize;
        let value_len = u16::from_le_bytes([bytes[at + 1], bytes[at + 2]]) as usize;
        if name_len > MAX_HEADER_NAME || value_len > MAX_HEADER_VALUE { return Err(Error::TooLarge); }
        at += 3;
        let end = at + name_len + value_len;
        if end > bytes.len() { return Err(Error::Invalid); }
        let name = core::str::from_utf8(&bytes[at..at + name_len]).map_err(|_| Error::Invalid)?;
        let value = core::str::from_utf8(&bytes[at + name_len..end]).map_err(|_| Error::Invalid)?;
        if !valid_header(Header { name, value }, response)
            || (!(response && name.eq_ignore_ascii_case("set-cookie"))
                && names[..index].iter().any(|old| old.eq_ignore_ascii_case(name)))
        {
            return Err(Error::Invalid);
        }
        names[index] = name;
        at = end;
        if at > MAX_HEADER_BLOCK { return Err(Error::TooLarge); }
    }
    Ok((Headers { bytes: &bytes[2..at], remaining: count }, at))
}

/// Validate request metadata and return the exact encoded size.
pub fn encoded_request_len(
    method: &str, uri: &str, headers: &[Header<'_>], body_len: usize,
) -> Result<usize, Error> {
    valid_request(method, uri, body_len)?;
    let header_len = header_block_len(headers, false)?;
    let length = REQUEST_PREFIX + method.len() + uri.len() + header_len + body_len;
    if length > MAX_REQUEST { return Err(Error::TooLarge); }
    Ok(length)
}

pub fn encode_request(
    method: &str, uri: &str, headers: &[Header<'_>], body: &[u8], output: &mut [u8],
) -> Result<usize, Error> {
    let length = encoded_request_len(method, uri, headers, body.len())?;
    if output.len() < length { return Err(Error::BufferTooSmall); }
    let head_len = encode_request_head(method, uri, headers, body.len(), output)?;
    output[head_len..length].copy_from_slice(body);
    Ok(length)
}

/// Encode metadata and the declared body length without allocating or reading
/// the body. The caller must append exactly `body_len` bytes to complete it.
pub fn encode_request_head(
    method: &str, uri: &str, headers: &[Header<'_>], body_len: usize, output: &mut [u8],
) -> Result<usize, Error> {
    let length = encoded_request_len(method, uri, headers, body_len)?;
    let head_len = length - body_len;
    let header_len = head_len - REQUEST_PREFIX - method.len() - uri.len();
    if output.len() < head_len { return Err(Error::BufferTooSmall); }
    output[..4].copy_from_slice(&[b'E', b'H', 1, method.len() as u8]);
    output[4..6].copy_from_slice(&(uri.len() as u16).to_le_bytes());
    output[6..8].copy_from_slice(&[0, 0]);
    output[8..12].copy_from_slice(&(body_len as u32).to_le_bytes());
    let mut at = REQUEST_PREFIX;
    output[at..at + method.len()].copy_from_slice(method.as_bytes());
    at += method.len();
    output[at..at + uri.len()].copy_from_slice(uri.as_bytes());
    at += uri.len();
    write_headers(headers, &mut output[at..at + header_len]);
    Ok(head_len)
}

/// Determine how many bytes comprise the request head without reading its body.
pub fn request_head_len(bytes: &[u8], total_length: usize) -> Result<usize, Error> {
    if bytes.len() > MAX_REQUEST || total_length > MAX_REQUEST { return Err(Error::TooLarge); }
    if bytes.len() > total_length { return Err(Error::Invalid); }
    if bytes.len() < REQUEST_PREFIX || bytes[..3] != [b'E', b'H', 1] || bytes[6..8] != [0, 0] {
        return Err(Error::Invalid);
    }
    let method_len = bytes[3] as usize;
    let uri_len = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let body_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if method_len > MAX_METHOD || uri_len > MAX_URI || body_len > MAX_BODY {
        return Err(Error::TooLarge);
    }
    let head_len = total_length.checked_sub(body_len).ok_or(Error::Invalid)?;
    if head_len > MAX_REQUEST_HEAD { return Err(Error::TooLarge); }
    if head_len < REQUEST_PREFIX + method_len + uri_len + 2 { return Err(Error::Invalid); }
    Ok(head_len)
}

/// Parse a prefix containing the whole header. `total_length` is the claimed
/// length of the complete frame; body bytes need not be present in `bytes`.
pub fn decode_request_head(bytes: &[u8], total_length: usize) -> Result<RequestHead<'_>, Error> {
    let head_len = request_head_len(bytes, total_length)?;
    let method_len = bytes[3] as usize;
    let uri_len = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let body_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let headers_start = REQUEST_PREFIX + method_len + uri_len;
    if headers_start > bytes.len() { return Err(Error::Invalid); }
    let method = core::str::from_utf8(&bytes[REQUEST_PREFIX..REQUEST_PREFIX + method_len]).map_err(|_| Error::Invalid)?;
    let uri = core::str::from_utf8(&bytes[REQUEST_PREFIX + method_len..headers_start]).map_err(|_| Error::Invalid)?;
    valid_request(method, uri, body_len)?;
    let (headers, header_len) = parse_headers(&bytes[headers_start..], false)?;
    let body_start = headers_start + header_len;
    if head_len != body_start { return Err(Error::Invalid); }
    Ok(RequestHead { method, uri, headers, body_offset: body_start, body_length: body_len })
}

pub fn decode_request(bytes: &[u8]) -> Result<Request<'_>, Error> {
    let head = decode_request_head(bytes, bytes.len())?;
    Ok(Request {
        method: head.method, uri: head.uri, headers: head.headers, body: &bytes[head.body_offset..],
    })
}

pub fn encode_response_headers(headers: &[Header<'_>], output: &mut [u8]) -> Result<usize, Error> {
    let length = header_block_len(headers, true)?;
    if output.len() < length { return Err(Error::BufferTooSmall); }
    write_headers(headers, &mut output[..length]);
    Ok(length)
}

pub fn decode_response_headers(bytes: &[u8]) -> Result<Headers<'_>, Error> {
    let (headers, length) = parse_headers(bytes, true)?;
    if length != bytes.len() { return Err(Error::Invalid); }
    Ok(headers)
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;
    use std::vec;

    #[test]
    fn screenshot_transport_command_requires_exact_authorized_response_shape() {
        let mut bytes = [0; 256];
        let marker = [Header { name: SCREENSHOT_HEADER, value: SCREENSHOT_VALUE }];
        let size = encode_response_headers(&marker, &mut bytes).unwrap();
        let headers = decode_response_headers(&bytes[..size]).unwrap();
        assert!(is_screenshot_response("GET", "/admin/screenshot", 0, 204, 0, headers));
        assert!(is_screenshot_response("GET", "/admin/screenshot?x=1", 0, 204, 0, headers));
        for (method, path, request_len, status, response_len) in [
            ("POST", "/admin/screenshot", 0, 204, 0),
            ("GET", "/admin/screenshot/other", 0, 204, 0),
            ("GET", "/screenshot", 0, 204, 0),
            ("GET", "/admin/screenshot", 1, 204, 0),
            ("GET", "/admin/screenshot", 0, 401, 0),
            ("GET", "/admin/screenshot", 0, 204, 1),
        ] {
            assert!(!is_screenshot_response(method, path, request_len, status, response_len, headers));
        }
        let size = encode_response_headers(&[], &mut bytes).unwrap();
        assert!(!is_screenshot_response("GET", "/admin/screenshot", 0, 204, 0,
            decode_response_headers(&bytes[..size]).unwrap()));
    }

    #[test]
    fn remote_transport_command_requires_exact_authorized_response_shape() {
        let mut bytes = [0; 256];
        let size = encode_response_headers(&[Header { name: REMOTE_HEADER, value: REMOTE_VALUE }], &mut bytes).unwrap();
        let headers = decode_response_headers(&bytes[..size]).unwrap();
        for path in ["/admin/remote/start", "/admin/remote/step", "/admin/remote/close"] {
            assert!(is_remote_response("PUT", path, 12, 200, 12, headers));
        }
        for (method, path, request_len, status, response_len) in [
            ("GET", "/admin/remote/step", 12, 200, 12),
            ("PUT", "/admin/remote/step?x=1", 12, 200, 12),
            ("PUT", "/admin/settings", 12, 200, 12),
            ("PUT", "/admin/remote/step", 4097, 200, 4097),
            ("PUT", "/admin/remote/step", 12, 401, 12),
            ("PUT", "/admin/remote/step", 12, 200, 11),
        ] {
            assert!(!is_remote_response(method, path, request_len, status, response_len, headers));
        }
        let size = encode_response_headers(&[], &mut bytes).unwrap();
        assert!(!is_remote_response("PUT", "/admin/remote/start", 0, 200, 0,
            decode_response_headers(&bytes[..size]).unwrap()));
    }

    #[test]
    fn body_framing_must_match_the_transport_parser() {
        assert_eq!(request_body_length("GET", None, false, 0), Ok(0));
        assert_eq!(request_body_length("POST", None, false, 0), Err(FramingError::LengthRequired));
        assert_eq!(request_body_length("POST", Some("0"), false, 0), Ok(0));
        assert_eq!(request_body_length("POST", Some("65536"), false, MAX_BODY), Ok(MAX_BODY));
        assert_eq!(request_body_length("POST", Some("65537"), false, MAX_BODY + 1), Err(FramingError::TooLarge));
        assert_eq!(request_body_length("GET", None, false, 1), Err(FramingError::Invalid));
        assert_eq!(request_body_length("POST", Some("3"), false, 2), Err(FramingError::Invalid));
        assert_eq!(request_body_length("POST", Some("3"), true, 3), Err(FramingError::Unsupported));
        for value in ["", "+1", "-1", " 1", "1 ", "1, 1", "99999999999999999999999999999999"] {
            assert_eq!(request_body_length("POST", Some(value), false, 1), Err(FramingError::Invalid));
        }
    }

    #[test]
    fn requests_round_trip_and_are_exactly_framed() {
        let headers = [
            Header { name: "Authorization", value: "Bearer example" },
            Header { name: "X-HATi-Admin", value: "1" },
        ];
        let mut buffer = vec![0; MAX_REQUEST];
        let body = vec![b'x'; MAX_BODY];
        let length = encode_request("PUT", "/admin/tiles?folder=0", &headers, &body, &mut buffer).unwrap();
        let head_len = length - body.len();
        let mut head_only = vec![0; head_len];
        assert_eq!(encode_request_head("PUT", "/admin/tiles?folder=0", &headers, body.len(), &mut head_only), Ok(head_len));
        assert_eq!(&head_only, &buffer[..head_len]);
        assert_eq!(encode_request_head("PUT", "/admin/tiles?folder=0", &headers, body.len(), &mut head_only[..head_len - 1]),
            Err(Error::BufferTooSmall));
        assert_eq!(decode_request_head(&head_only, length).unwrap().body_length, body.len());
        assert_eq!(request_head_len(&buffer[..REQUEST_PREFIX], length), Ok(head_len));
        assert_eq!(request_head_len(&buffer[..REQUEST_PREFIX - 1], length), Err(Error::Invalid));
        assert_eq!(request_head_len(&buffer[..REQUEST_PREFIX], REQUEST_PREFIX), Err(Error::Invalid));
        assert_eq!(encoded_request_len("PUT", "/admin/tiles?folder=0", &headers, body.len()), Ok(length));
        assert_eq!(encoded_request_len("GET", "/", &[], 0), Ok(18));
        assert_eq!(encoded_request_len("GET", "/", &[], MAX_BODY + 1), Err(Error::TooLarge));
        let request = decode_request(&buffer[..length]).unwrap();
        assert_eq!(request.method, "PUT");
        assert_eq!(request.uri, "/admin/tiles?folder=0");
        assert_eq!(request.headers.collect::<std::vec::Vec<_>>(), headers);
        assert_eq!(request.body, body);
        assert!(matches!(decode_request(&buffer[..length - 1]), Err(Error::Invalid)));
        assert!(matches!(decode_request(&buffer[..length + 1]), Err(Error::Invalid)));
        assert_eq!(encode_request("GET", "/", &[], &[], &mut [0; 1]), Err(Error::BufferTooSmall));
    }

    #[test]
    fn rejects_injection_ambiguous_headers_and_invalid_framing() {
        let mut buffer = [0; MAX_HEADER_BLOCK];
        for headers in [
            &[Header { name: "Bad Header", value: "x" }][..],
            &[Header { name: "X-Test", value: "bad\r\nInjected: yes" }],
            &[Header { name: "X-Test", value: "a" }, Header { name: "x-test", value: "b" }],
            &[Header { name: "Content-Length", value: "1" }],
            &[Header { name: "Transfer-Encoding", value: "chunked" }],
        ] {
            assert_eq!(encode_response_headers(headers, &mut buffer), Err(Error::Invalid));
        }
        let valid = [Header { name: "Content-Type", value: "application/json" }];
        let length = encode_response_headers(&valid, &mut buffer).unwrap();
        assert_eq!(decode_response_headers(&buffer[..length]).unwrap().next(), Some(valid[0]));
        buffer[length - 1] = b'\n';
        assert!(matches!(decode_response_headers(&buffer[..length]), Err(Error::Invalid)));
        assert!(matches!(decode_response_headers(&[1, 0, 4, 0, 0, b'x']), Err(Error::Invalid)));
        assert_eq!(encode_request("GET", "http://example.test/", &[], &[], &mut buffer), Err(Error::Invalid));
        assert_eq!(encode_request("GET", "/x#fragment", &[], &[], &mut buffer), Err(Error::Invalid));
        assert_eq!(encode_request("GET\n", "/", &[], &[], &mut buffer), Err(Error::Invalid));
    }

    #[test]
    fn exact_metadata_limits_and_repeated_set_cookie() {
        let full = "x".repeat(MAX_HEADER_VALUE);
        let last = "x".repeat(1002);
        let headers = [
            Header { name: "n0", value: &full },
            Header { name: "n1", value: &full },
            Header { name: "n2", value: &full },
            Header { name: "n3", value: &last },
        ];
        let method = "M".repeat(MAX_METHOD);
        let mut uri = String::from("/");
        uri.push_str(&"x".repeat(MAX_URI - 1));
        let body = vec![0; MAX_BODY];
        let mut frame = vec![0; MAX_REQUEST];
        let length = encode_request(&method, &uri, &headers, &body, &mut frame).unwrap();
        assert_eq!(encoded_request_len(&method, &uri, &headers, body.len()), Ok(length));
        let request = decode_request(&frame[..length]).unwrap();
        assert_eq!(request.headers.count(), headers.len());
        assert_eq!(request.body.len(), MAX_BODY);
        let head = decode_request_head(&frame[..MAX_REQUEST_HEAD], length).unwrap();
        assert_eq!(request_head_len(&frame[..REQUEST_PREFIX], length), Ok(MAX_REQUEST_HEAD));
        assert_eq!(head.body_length, MAX_BODY);
        assert_eq!(head.body_offset, MAX_REQUEST_HEAD);
        assert!(matches!(decode_request_head(&frame[..MAX_REQUEST_HEAD - 1], length), Err(Error::Invalid)));
        assert!(matches!(decode_request_head(&frame[..MAX_REQUEST_HEAD], length - 1), Err(Error::Invalid)));
        let mut block = [0; MAX_HEADER_BLOCK];
        assert_eq!(encode_response_headers(&headers, &mut block), Ok(MAX_HEADER_BLOCK));
        assert_eq!(decode_response_headers(&block).unwrap().count(), headers.len());

        let oversized = "x".repeat(1003);
        let too_large = [headers[0], headers[1], headers[2], Header { name: "n3", value: &oversized }];
        assert_eq!(encode_response_headers(&too_large, &mut block), Err(Error::TooLarge));
        let cookies = [Header { name: "Set-Cookie", value: "a=1" }, Header { name: "set-cookie", value: "b=2" }];
        let cookie_len = encode_response_headers(&cookies, &mut block).unwrap();
        assert_eq!(decode_response_headers(&block[..cookie_len]).unwrap().count(), 2);
        assert_eq!(encode_request("GET", "/", &cookies, &[], &mut frame), Err(Error::Invalid));
        assert_eq!(encoded_request_len("GET", "/", &cookies, 0), Err(Error::Invalid));
    }
}
