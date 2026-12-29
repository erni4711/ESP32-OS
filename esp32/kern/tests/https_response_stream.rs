use kern::native_https::{Broker, InputAction, CANCELLED, MAX_CHUNK, MAX_STREAM_RESPONSE_BYTES, STREAM_LENGTH_UNKNOWN};
use esp32os_app::Error;

#[test]
fn large_response_is_bounded_and_cancelled_with_the_client() {
    let broker = Broker::new();
    let listener = broker.open(1).unwrap();
    let mut head = [0; 128];
    let head_len = esp32os_http_wire::encode_request_head("GET", "/admin/test", &[], 0, &mut head).unwrap();
    let pending = broker.enqueue_request_head(listener, &head[..head_len], head_len, 3_000).unwrap();
    let id = broker.claim(1, listener).unwrap().id;
    let mut headers = [0; 16];
    let headers_len = esp32os_http_wire::encode_response_headers(&[], &mut headers).unwrap();
    let length = MAX_CHUNK * 10 + 3;
    assert_eq!(broker.begin_stream(2, listener, id, 200, &headers[..headers_len], length), Err(Error::NO_PEER.0));
    broker.begin_stream(1, listener, id, 200, &headers[..headers_len], length).unwrap();
    assert_eq!(pending.wait_input(&mut || Ok(true)), Ok(InputAction::Stream));
    assert_eq!(pending.stream_head().unwrap().2, length);
    let block = vec![42; MAX_CHUNK];
    let mut output = vec![0; MAX_CHUNK];
    for index in 0..10 {
        broker.write_stream(1, listener, id, index * MAX_CHUNK, &block).unwrap();
        assert_eq!(broker.write_stream(1, listener, id, (index + 1) * MAX_CHUNK, b"x"), Err(Error::BUSY.0));
        assert_eq!(pending.read_stream(&mut output, &mut || Ok(true)), Ok(MAX_CHUNK));
        assert_eq!(output, block);
    }

    assert_eq!(broker.finish_stream(1, listener, id), Err(Error::INVALID.0));
    broker.write_stream(1, listener, id, MAX_CHUNK * 10, b"end").unwrap();
    broker.finish_stream(1, listener, id).unwrap();
    assert_eq!(pending.read_stream(&mut output, &mut || Ok(true)), Ok(3));
    assert_eq!(&output[..3], b"end");
    assert_eq!(pending.read_stream(&mut output, &mut || Ok(true)), Ok(0));
    drop(pending);
    assert_eq!(broker.write_stream(1, listener, id, length, b"x"), Err(Error::NO_PEER.0));
}

#[test]
fn aborted_stream_wakes_the_reader_and_disconnect_invalidates_the_writer() {
    let broker = Broker::new();
    let listener = broker.open(1).unwrap();
    let mut head = [0; 128];
    let head_len = esp32os_http_wire::encode_request_head("GET", "/admin/test", &[], 0, &mut head).unwrap();
    let mut headers = [0; 16];
    let headers_len = esp32os_http_wire::encode_response_headers(&[], &mut headers).unwrap();
    let pending = broker.enqueue_request_head(listener, &head[..head_len], head_len, 3_000).unwrap();
    let id = broker.claim(1, listener).unwrap().id;
    broker.begin_stream(1, listener, id, 200, &headers[..headers_len], 100).unwrap();
    pending.stream_head().unwrap();
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| pending.read_stream(&mut [0; 16], &mut || Ok(true)));
        broker.abort_stream(1, listener, id).unwrap();
        assert_eq!(reader.join().unwrap(), Err(CANCELLED));
    });
    drop(pending);
    let pending = broker.enqueue_request_head(listener, &head[..head_len], head_len, 3_000).unwrap();
    let id = broker.claim(1, listener).unwrap().id;
    broker.begin_stream(1, listener, id, 200, &headers[..headers_len], 100).unwrap();
    pending.stream_head().unwrap();
    assert_eq!(pending.read_stream(&mut [0; 16], &mut || Ok(false)), Err(CANCELLED));
    drop(pending);
    assert_eq!(broker.write_stream(1, listener, id, 0, b"x"), Err(Error::NO_PEER.0));
}

#[test]
fn unknown_length_stream_finishes_without_a_predeclared_size() {
    let broker = Broker::new();
    let listener = broker.open(1).unwrap();
    let mut head = [0; 128];
    let size = esp32os_http_wire::encode_request_head("GET", "/admin/test", &[], 0, &mut head).unwrap();
    let pending = broker.enqueue_request_head(listener, &head[..size], size, 3_000).unwrap();
    let id = broker.claim(1, listener).unwrap().id;
    let mut headers = [0; 16];
    let size = esp32os_http_wire::encode_response_headers(&[], &mut headers).unwrap();
    broker.begin_stream(1, listener, id, 200, &headers[..size], STREAM_LENGTH_UNKNOWN).unwrap();
    assert_eq!(pending.stream_head().unwrap().2, STREAM_LENGTH_UNKNOWN);
    broker.write_stream(1, listener, id, 0, b"data").unwrap();
    broker.finish_stream(1, listener, id).unwrap();
    let mut bytes = [0; 8];
    assert_eq!(pending.read_stream(&mut bytes, &mut || Ok(true)), Ok(4));
    assert_eq!(&bytes[..4], b"data");
    assert_eq!(pending.read_stream(&mut bytes, &mut || Ok(true)), Ok(0));
}

#[test]
fn unknown_length_stream_still_enforces_the_response_limit() {
    let broker = Broker::new();
    let listener = broker.open(1).unwrap();
    let mut head = [0; 128];
    let size = esp32os_http_wire::encode_request_head("GET", "/admin/test", &[], 0, &mut head).unwrap();
    let pending = broker.enqueue_request_head(listener, &head[..size], size, 3_000).unwrap();
    let id = broker.claim(1, listener).unwrap().id;
    let mut headers = [0; 16];
    let size = esp32os_http_wire::encode_response_headers(&[], &mut headers).unwrap();
    broker.begin_stream(1, listener, id, 200, &headers[..size], STREAM_LENGTH_UNKNOWN).unwrap();
    pending.stream_head().unwrap();
    let mut bytes = vec![0; MAX_CHUNK];
    for offset in (0..MAX_STREAM_RESPONSE_BYTES).step_by(MAX_CHUNK) {
        broker.write_stream(1, listener, id, offset, &bytes).unwrap();
        assert_eq!(pending.read_stream(&mut bytes, &mut || Ok(true)), Ok(MAX_CHUNK));
    }
    assert_eq!(broker.write_stream(1, listener, id, MAX_STREAM_RESPONSE_BYTES, b"x"), Err(Error::INVALID.0));
    broker.finish_stream(1, listener, id).unwrap();
    assert_eq!(pending.read_stream(&mut bytes, &mut || Ok(true)), Ok(0));
}
