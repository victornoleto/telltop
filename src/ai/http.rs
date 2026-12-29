//! Models reached with an API key.

use super::{Request, SYSTEM, one_line, parse_json};
use crate::text::fill;
use anthropic::types::messages::{
    EffortLevel, JsonOutputFormat, MessageCreateParams, MessageParam, OutputConfig, StopReason,
};
use anthropic::{CallError, ClientBuilder};
use serde_json::{Value, json};
use std::time::Duration;

const MAX_TOKENS: i64 = 16000;

pub fn block_on<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?.block_on(work)
}

/// Without a key, the SDK looks for `ANTHROPIC_API_KEY` or an `ant auth login` profile.
pub fn anthropic(
    key: Option<&str>,
    base_url: Option<&str>,
    model: &str,
    request: &Request,
    timeout: Duration,
) -> Result<Value, String> {
    let mut builder = match key {
        Some(key) => ClientBuilder::new().api_key(key),
        None => ClientBuilder::from_env(),
    };
    if let Some(url) = base_url {
        builder = builder.base_url(url);
    }
    let text = request.text();
    block_on(async {
        let client = builder.timeout(timeout).max_retries(1).build().map_err(|e| one_line(&e.to_string()))?;
        let output = OutputConfig::new().effort(EffortLevel::Low).format(JsonOutputFormat::new(request.schema.clone()));
        let params = MessageCreateParams::new(model, [MessageParam::user(request.prompt)], MAX_TOKENS)
            .system(SYSTEM)
            .output_config(output);
        let message = client.messages().create(params).await.map_err(|error| match error {
            CallError::Timeout(_) => fill(text.too_slow, &["Claude API"]),
            CallError::Connection(_) => fill(text.no_connection, &["Claude API"]),
            other => one_line(&hide(&other.to_string(), key)),
        })?;
        match message.stop_reason {
            Some(StopReason::EndTurn) => parse_json(&message.text()).ok_or_else(|| text.unreadable.into()),
            Some(StopReason::Refusal) => Err(text.declined.into()),
            Some(StopReason::MaxTokens) => Err(text.cut_off.into()),
            _ => Err(text.unreadable.into()),
        }
    })
}

/// OpenRouter, OpenAI, Ollama and anything else that speaks the chat completions format.
pub fn openai_compatible(
    key: Option<&str>,
    base_url: &str,
    model: &str,
    request: &Request,
    timeout: Duration,
) -> Result<Value, String> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let body = |prompt: &str| json!({"model": model, "messages": [{"role": "system", "content": SYSTEM}, {"role": "user", "content": prompt}]});
    let Request { prompt, schema, .. } = request;
    let text = request.text();
    block_on(async {
        let client = reqwest::Client::builder().timeout(timeout).build().map_err(|e| one_line(&e.to_string()))?;
        let post = async |body: Value| {
            let mut post = client.post(&url).json(&body);
            if let Some(key) = key {
                post = post.bearer_auth(key);
            }
            let response = post.send().await.map_err(|error| match error {
                e if e.is_timeout() => fill(text.too_slow, &[base_url]),
                e if e.is_connect() => fill(text.no_connection, &[base_url]),
                e => one_line(&hide(&e.without_url().to_string(), key)),
            })?;
            let status = response.status().as_u16();
            Ok::<_, String>((status, response.json::<Value>().await.unwrap_or_default()))
        };

        let mut with_schema = body(prompt);
        with_schema["response_format"] =
            json!({"type": "json_schema", "json_schema": {"name": "answer", "strict": true, "schema": schema}});
        let (mut status, mut answer) = post(with_schema).await?;
        if matches!(status, 400 | 404 | 422) {
            // Many models behind these servers have no schema support, so ask for the same thing in words.
            (status, answer) =
                post(body(&format!("{prompt}\n\nAnswer only with JSON that follows this schema:\n{schema}"))).await?;
        }
        if status != 200 {
            let why = answer["error"]["message"].as_str().or(answer["error"].as_str()).unwrap_or("…");
            return Err(one_line(&fill(text.error_status, &[&status.to_string(), &hide(why, key)])));
        }
        parse_json(answer["choices"][0]["message"]["content"].as_str().unwrap_or_default())
            .ok_or_else(|| text.unreadable.into())
    })
}

/// Some servers repeat the key in the error message.
fn hide(text: &str, key: Option<&str>) -> String {
    key.filter(|k| !k.is_empty()).map_or_else(|| text.to_string(), |key| text.replace(key, "…"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    /// Answers one connection per item and returns the requests it saw.
    fn server(answers: Vec<(u16, Value)>) -> (String, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            answers
                .into_iter()
                .map(|(status, body)| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let (mut seen, mut buffer) = (Vec::new(), [0; 4096]);
                    loop {
                        let n = stream.read(&mut buffer).unwrap();
                        seen.extend_from_slice(&buffer[..n]);
                        let text = String::from_utf8_lossy(&seen).into_owned();
                        let Some((head, sent)) = text.split_once("\r\n\r\n") else { continue };
                        let length = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(String::from));
                        if sent.len() >= length.unwrap().parse().unwrap() {
                            let body = body.to_string();
                            let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n", body.len());
                            stream.write_all((head + &body).as_bytes()).unwrap();
                            break text;
                        }
                    }
                })
                .collect()
        });
        (url, handle)
    }
    fn schema() -> Value {
        json!({"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"], "additionalProperties": false})
    }
    fn asking<'a>(prompt: &'a str, schema: &'a Value) -> Request<'a> {
        Request { prompt, schema, language: "en" }
    }
    const LIMIT: Duration = Duration::from_secs(5);

    #[test]
    fn openai_compatible_sends_key_model_and_schema() {
        let (url, seen) = server(vec![(200, json!({"choices": [{"message": {"content": "{\"ok\":true}"}}]}))]);
        assert_eq!(
            openai_compatible(Some("sk-1"), &format!("{url}/v1/"), "some/model", &asking("hello", &schema()), LIMIT),
            Ok(json!({"ok": true}))
        );
        let request = &seen.join().unwrap()[0];
        assert!(request.starts_with("POST /v1/chat/completions "), "{request}");
        assert!(request.to_lowercase().contains("authorization: bearer sk-1"));
        let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!((&body["model"], &body["messages"][1]["content"]), (&json!("some/model"), &json!("hello")));
        assert_eq!(body["response_format"]["json_schema"]["schema"], schema());
    }

    #[test]
    fn a_server_without_schemas_is_asked_again_in_words() {
        let fenced = "Here it is:\n```json\n{\"ok\": true}\n```";
        let (url, seen) = server(vec![
            (400, json!({"error": {"message": "response_format is not supported"}})),
            (200, json!({"choices": [{"message": {"content": fenced}}]})),
        ]);
        assert_eq!(openai_compatible(None, &url, "m", &asking("p", &schema()), LIMIT), Ok(json!({"ok": true})));
        let requests = seen.join().unwrap();
        assert!(!requests[1].contains("response_format"));
        assert!(requests[1].contains("additionalProperties"), "the schema moves into the text");
        assert!(!requests[1].to_lowercase().contains("authorization"), "no key, no header");
    }

    #[test]
    fn openai_compatible_errors_are_readable_and_hide_the_key() {
        let (url, _seen) =
            server(vec![(401, json!({"error": {"message": "Incorrect API key provided: sk-1234567890"}}))]);
        let error = openai_compatible(Some("sk-1234567890"), &url, "m", &asking("p", &schema()), LIMIT).unwrap_err();
        assert!(
            error.contains("401") && error.contains("Incorrect API key") && !error.contains("sk-1234567890"),
            "{error}"
        );
        let error = openai_compatible(None, "http://127.0.0.1:1", "m", &asking("p", &schema()), LIMIT).unwrap_err();
        assert!(error.contains("could not connect"), "{error}");
    }

    fn message(stop: &str, text: &str) -> Value {
        json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "m", "stop_reason": stop, "stop_sequence": null,
            "content": [{"type": "text", "text": text}], "usage": {"input_tokens": 1, "output_tokens": 1}})
    }

    #[test]
    fn anthropic_sends_schema_and_reads_the_answer() {
        let (url, seen) = server(vec![(200, message("end_turn", "{\"ok\":true}"))]);
        assert_eq!(
            anthropic(Some("sk-1"), Some(&url), "claude-haiku-5-5", &asking("hello", &schema()), LIMIT),
            Ok(json!({"ok": true}))
        );
        let request = &seen.join().unwrap()[0];
        assert!(request.starts_with("POST /v1/messages "), "{request}");
        let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["output_config"]["format"]["schema"], schema());
        assert_eq!((&body["output_config"]["effort"], &body["model"]), (&json!("low"), &json!("claude-haiku-5-5")));
    }

    #[test]
    fn anthropic_refusals_and_errors_are_not_answers() {
        let (url, _seen) = server(vec![(200, message("refusal", ""))]);
        assert!(
            anthropic(Some("k"), Some(&url), "m", &asking("p", &schema()), LIMIT).unwrap_err().contains("declined")
        );
        let body = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}});
        let (url, _seen) = server(vec![(401, body)]);
        assert!(anthropic(Some("k"), Some(&url), "m", &asking("p", &schema()), LIMIT).unwrap_err().contains("401"));
    }
}
