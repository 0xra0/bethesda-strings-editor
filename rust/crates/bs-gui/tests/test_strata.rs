//! Tests for the Strata backend: request shaping, response parsing, the
//! health/models probes, and one end-to-end call against a local mock server.
//!
//! Strata speaks the OpenAI specification, so the payload shape and the
//! `choices[0].message.content` path are the load-bearing contracts.

use bs_gui::strata::{
    chat_once, chat_request_body, health_ok, is_up, list_models, parse_chat_response, parse_models,
    with_glossary_snippet, DEFAULT_MODEL, DEFAULT_URL,
};

#[test]
fn defaults_point_at_the_local_qwen4_server() {
    assert_eq!(DEFAULT_URL, "http://127.0.0.1:8087");
    assert_eq!(DEFAULT_MODEL, "qwen4-35b");
}

#[test]
fn request_body_is_openai_shaped() {
    let body = chat_request_body("qwen4-35b", "translate this", "Hello", 512, 0.3, false);
    assert_eq!(body["model"], "qwen4-35b");
    assert_eq!(body["stream"], false);
    assert_eq!(body["max_tokens"], 512);
    assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "system + user turn");
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "translate this");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], "Hello");
    // Thinking is left to the server unless asked otherwise.
    assert!(body.get("chat_template_kwargs").is_none());
}

#[test]
fn disabling_thinking_sets_the_template_flag() {
    let body = chat_request_body("qwen4-35b", "s", "u", 256, 0.0, true);
    assert_eq!(
        body["chat_template_kwargs"]["enable_thinking"],
        serde_json::json!(false),
        "the reasoning pass must not be able to land in a translation"
    );
}

#[test]
fn response_content_is_extracted() {
    let response = serde_json::json!({
        "id": "chatcmpl-1",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": "  Перезарядити зброю  "},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 12, "completion_tokens": 4}
    });
    assert_eq!(
        parse_chat_response(&response).unwrap(),
        "Перезарядити зброю"
    );
}

#[test]
fn error_payload_surfaces() {
    let response =
        serde_json::json!({"error": {"message": "context overflow", "type": "invalid_request"}});
    let err = parse_chat_response(&response).unwrap_err();
    assert!(err.contains("context overflow"), "{err}");
}

#[test]
fn reasoning_only_reply_is_an_error_not_a_translation() {
    // A budget cut before the answer starts must never be reported as text.
    let response = serde_json::json!({
        "choices": [{"message": {"role": "assistant", "content": "", "reasoning_content": "Let me think…"}}]
    });
    let err = parse_chat_response(&response).unwrap_err();
    assert!(err.contains("only reasoning"), "{err}");
}

#[test]
fn empty_answer_is_an_error() {
    let response = serde_json::json!({"choices": [{"message": {"content": "   "}}]});
    assert!(parse_chat_response(&response).is_err());
}

#[test]
fn missing_choices_is_an_error() {
    let response = serde_json::json!({"id": "x"});
    assert!(parse_chat_response(&response).is_err());
}

#[test]
fn models_are_parsed() {
    let response = serde_json::json!({
        "object": "list",
        "data": [
            {"id": "qwen4-35b", "object": "model"},
            {"id": "qwen3.8-flash-next", "object": "model"}
        ]
    });
    assert_eq!(
        parse_models(&response),
        vec!["qwen4-35b".to_string(), "qwen3.8-flash-next".to_string()]
    );
    assert!(parse_models(&serde_json::json!({})).is_empty());
}

#[test]
fn health_requires_an_up_status() {
    assert!(health_ok(&serde_json::json!({"status": "up"})));
    assert!(health_ok(&serde_json::json!({"status": "UP"})));
    assert!(health_ok(&serde_json::json!({"status": "ok"})));
    assert!(!health_ok(&serde_json::json!({"status": "down"})));
    assert!(!health_ok(&serde_json::json!({})));
}

#[test]
fn glossary_snippet_is_appended_in_the_prompt_builder_format() {
    assert_eq!(with_glossary_snippet("base", ""), "base");
    assert_eq!(
        with_glossary_snippet("base", "  Starborn → Зоряний"),
        "base\nGlossary (use these exact translations):\n  Starborn → Зоряний"
    );
}

#[test]
fn unreachable_server_reports_cleanly() {
    // Port 1 is never a Strata server; the call must fail, not hang or panic.
    let err = chat_once(
        "http://127.0.0.1:1",
        "qwen4-35b",
        "sys",
        "user",
        64,
        0.0,
        true,
        2,
    )
    .unwrap_err();
    assert!(
        err.contains("Strata") || err.contains("cannot reach"),
        "{err}"
    );
    assert!(!is_up("http://127.0.0.1:1"));
    assert!(list_models("http://127.0.0.1:1").is_empty());
}

/// One end-to-end round trip against a mock OpenAI-compatible server.
#[test]
fn chat_round_trip_against_a_mock_server() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().unwrap().port();

    let _server = std::thread::spawn(move || {
        // /health plus the chat call; allow spare accepts so a platform that
        // probes twice (or ureq retrying a connection) cannot exhaust the mock
        // server before the chat request arrives. Do not join: the listener
        // stays open for the spare slots and the test process owns its lifetime.
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buffer = [0u8; 8192];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let body = if request.starts_with("GET /health") {
                r#"{"status":"up"}"#.to_string()
            } else {
                r#"{"choices":[{"message":{"role":"assistant","content":"Привіт"}}]}"#.to_string()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    let url = format!("http://127.0.0.1:{port}");
    assert!(is_up(&url), "the mock server must answer /health");

    let text =
        chat_once(&url, "qwen4-35b", "sys", "Hello", 64, 0.0, true, 10).expect("chat completion");
    assert_eq!(text, "Привіт");

}

/// The whole per-string pipeline against a mock server: protect → call →
/// restore → strip. A token the protector replaced must come back verbatim.
#[test]
fn batch_pipeline_restores_protected_tokens() {
    use bs_gui::strata::{start_batch, StrataConfig, TranslationRequest};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().unwrap().port();

    // The mock answers every completion by echoing the user turn it received,
    // so whatever the protector substituted is what comes back.
    let seen_requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = seen_requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            // Headers and body can arrive in separate reads: keep reading until
            // the Content-Length is satisfied, or the body parses as empty.
            let mut raw = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let read = stream.read(&mut chunk).unwrap_or(0);
                if read == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..read]);
                if let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..split]).to_string();
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if raw.len() >= split + 4 + length {
                        break;
                    }
                }
            }
            let raw = String::from_utf8_lossy(&raw).to_string();
            let body_json: serde_json::Value = raw
                .split_once("\r\n\r\n")
                .and_then(|(_, b)| serde_json::from_str(b).ok())
                .unwrap_or(serde_json::Value::Null);
            let user = body_json["messages"][1]["content"]
                .as_str()
                .unwrap_or("")
                .to_string();
            if let Ok(mut guard) = seen_clone.lock() {
                guard.push(user.clone());
            }
            let answer = serde_json::json!({
                "choices": [{"message": {"role": "assistant", "content": user}}]
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                answer.len(),
                answer
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    let config = StrataConfig {
        cache: None,
        url: format!("http://127.0.0.1:{port}"),
        model: DEFAULT_MODEL.into(),
        system_prompt: "Translate.".into(),
        workers: 1,
        max_tokens: 128,
        temperature: 0.0,
        disable_thinking: true,
        source_lang: "en".into(),
        target_lang: "uk".into(),
        glossary: None,
        lore: None,
    };

    let protector = Arc::new(Mutex::new(bs_gui::term_protector::TermProtector::default()));
    let requests = vec![TranslationRequest {
        index: 7,
        string_id: "00000007".into(),
        character_addendum: String::new(),
        retry_hint: String::new(),
        flawed_translation: String::new(),
        // "<Alias=Player>" is a structural token the protector locks.
        source: "Welcome aboard, <Alias=Player>.".into(),
    }];
    let batch = start_batch(requests, config, Some(protector), 10);

    // Wait for the worker: the thread has to start the pool and do a round trip.
    let mut results = Vec::new();
    for _ in 0..100 {
        if let Some(result) = batch.try_recv() {
            results.push(result);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(results.len(), 1, "one result expected");
    let result = &results[0];
    assert_eq!(result.index, 7);
    assert!(result.error.is_none(), "pipeline error: {:?}", result.error);
    // The lock token was substituted on the way out and restored on the way back,
    // so the original tag is present and no placeholder leaked.
    assert!(
        result.text.contains("<Alias=Player>"),
        "the protected tag must be restored: {:?}",
        result.text
    );
    assert!(
        !result.text.contains("[[TK_"),
        "no placeholder may leak into the translation: {:?}",
        result.text
    );
}

#[test]
fn model_names_route_to_the_right_backend() {
    use bs_gui::strata::{backend_for_model, BackendKind};
    // Strata is the default for everything that is not a Claude id.
    assert_eq!(backend_for_model("qwen4-35b"), BackendKind::Strata);
    assert_eq!(backend_for_model("qwen3.8-flash-next"), BackendKind::Strata);
    assert_eq!(backend_for_model(""), BackendKind::Strata);
    assert_eq!(backend_for_model("translategemma3-st"), BackendKind::Strata);
    // Only the Claude ids divert.
    assert_eq!(
        backend_for_model("claude-haiku-4-5"),
        BackendKind::ClaudeApi
    );
    assert_eq!(backend_for_model("claude-code"), BackendKind::ClaudeCodeCli);
    assert_eq!(
        backend_for_model("claude-code:opus"),
        BackendKind::ClaudeCodeCli
    );
}

#[test]
fn transient_503_is_retried_before_failing() {
    use bs_gui::strata::{backoff_secs, MAX_ATTEMPTS};
    assert_eq!(MAX_ATTEMPTS, 4, "a transient 503 gets up to 4 attempts");
    assert_eq!(backoff_secs(1), 1);
    assert_eq!(backoff_secs(2), 2);
    assert_eq!(backoff_secs(3), 4);
    // and it must not grow without bound
    assert!(backoff_secs(30) <= 32);
}

#[test]
fn a_503_server_reports_busy_after_the_last_attempt() {
    // A server that answers 503 forever: the client gives up with a message that
    // says the server is busy, instead of a bare status code.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            // drain the request headers so the client is not reset mid-send
            use std::io::{BufRead, BufReader, Read, Write};
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let mut content_length = 0usize;
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                if line.to_ascii_lowercase().starts_with("content-length:") {
                    content_length = line
                        .split(':')
                        .nth(1)
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                }
                if line == "\r\n" {
                    break;
                }
                line.clear();
            }
            let mut body = vec![0u8; content_length];
            let _ = reader.read_exact(&mut body);
            let payload =
                "{\"error\":{\"message\":\"GPU busy: model unloading\",\"type\":\"memory\"}}";
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nRetry-After: 1\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                )
                .as_bytes(),
            );
        }
    });

    let started = std::time::Instant::now();
    let err = bs_gui::strata::chat_once(
        &format!("http://127.0.0.1:{port}"),
        "qwen4-35b",
        "system",
        "user",
        32,
        0.0,
        true,
        30,
    )
    .expect_err("a permanently busy server is an error");
    assert!(err.contains("503"), "{err}");
    assert!(err.contains("attempt"), "{err}");
    assert!(err.contains("GPU busy") || err.contains("busy"), "{err}");
    // Retry-After: 1 honoured, so at least two backoffs happened
    assert!(
        started.elapsed() >= std::time::Duration::from_secs(2),
        "Retry-After was not honoured: {:?}",
        started.elapsed()
    );
}

#[test]
fn batch_consults_the_cache_before_the_server() {
    use std::sync::{Arc, Mutex};

    // a server that counts every request it receives
    struct Counter {
        hits: Arc<Mutex<usize>>,
    }
    let hits = Arc::new(Mutex::new(0));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let counter = Counter { hits: hits.clone() };
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = &counter;
            use std::io::{BufRead, BufReader, Read, Write};
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let mut content_length = 0usize;
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line
                    .to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|v| v.trim().parse().ok())
                {
                    content_length = v;
                }
            }
            let mut body = vec![0u8; content_length];
            let _ = reader.read_exact(&mut body);
            *counter.hits.lock().unwrap() += 1;
            let payload =
                "{\"choices\":[{\"message\":{\"role\":\"assistant\",\"content\":\"КЕШ\"}}]}";
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                )
                .as_bytes(),
            );
        }
    });

    let cache = Arc::new(bs_gui::translation_cache::TranslationCache::new(
        None, 100, 0,
    ));
    let requests = |source: &'static str| {
        vec![bs_gui::strata::TranslationRequest {
            index: 0,
            string_id: String::new(),
            source: source.into(),
            character_addendum: String::new(),
            retry_hint: String::new(),
            flawed_translation: String::new(),
        }]
    };
    let config = |cache: Option<Arc<bs_gui::translation_cache::TranslationCache>>| {
        bs_gui::strata::StrataConfig {
            cache,
            url: format!("http://127.0.0.1:{port}"),
            model: DEFAULT_MODEL.into(),
            system_prompt: "s".into(),
            workers: 1,
            max_tokens: 32,
            temperature: 0.0,
            disable_thinking: true,
            source_lang: "ru".into(),
            target_lang: "uk".into(),
            glossary: None,
            lore: None,
        }
    };
    let protector = Arc::new(Mutex::new(bs_gui::term_protector::TermProtector::default()));

    let run = |cfg: bs_gui::strata::StrataConfig| {
        let batch = bs_gui::strata::start_batch(
            requests("Щити відключені."),
            cfg,
            Some(protector.clone()),
            30,
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            if let Some(result) = batch.try_recv() {
                return result;
            }
            assert!(std::time::Instant::now() < deadline, "batch never finished");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };

    let first = run(config(Some(cache.clone())));
    assert_eq!(first.text, "КЕШ");
    assert_eq!(*hits.lock().unwrap(), 1, "first run must reach the server");

    let second = run(config(Some(cache.clone())));
    assert_eq!(second.text, "КЕШ");
    assert_eq!(
        *hits.lock().unwrap(),
        1,
        "second run must be served from the cache"
    );

    // a different language pair is a different key and does hit the server
    let mut cfg = config(Some(cache));
    cfg.target_lang = "de".into();
    let third = run(cfg);
    assert_eq!(third.text, "КЕШ");
    assert_eq!(*hits.lock().unwrap(), 2, "a changed pair is a cache miss");
}
