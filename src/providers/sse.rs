use super::{stream::Fragments, Error};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;
fn tool(id: &str, name: &str, arguments: &Value) -> Value {
    json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}})
}
fn complete(reason: &str, text: String, calls: Vec<Value>, usage: Value) -> Result<Value, Error> {
    if (reason == "tool_calls") == calls.is_empty()
        || !matches!(reason, "stop" | "tool_calls")
        || (text.is_empty() && calls.is_empty())
    {
        return Err(Error::Malformed);
    }
    let mut msg = json!({"role":"assistant","content":text});
    if !calls.is_empty() {
        msg["tool_calls"] = json!(calls)
    }
    Ok(json!({"choices":[{"finish_reason":reason,"message":msg}],"usage":usage}))
}
pub fn anthropic(body: &Value) -> Result<Value, Error> {
    let mut text = String::new();
    let mut calls = vec![];
    for item in body["content"].as_array().ok_or(Error::Malformed)? {
        match item["type"].as_str() {
            Some("text") => text.push_str(item["text"].as_str().ok_or(Error::Malformed)?),
            Some("tool_use") => calls.push(tool(
                item["id"].as_str().ok_or(Error::Malformed)?,
                item["name"].as_str().ok_or(Error::Malformed)?,
                &item["input"],
            )),
            _ => (),
        }
    }
    let reason = match body["stop_reason"].as_str() {
        Some("tool_use") => "tool_calls",
        Some("end_turn" | "stop_sequence") => "stop",
        _ => return Err(Error::Malformed),
    };
    let usage = match (
        body["usage"]["input_tokens"].as_u64(),
        body["usage"]["output_tokens"].as_u64(),
    ) {
        (Some(a), Some(b)) => json!({"total_tokens":a.saturating_add(b)}),
        _ => Value::Null,
    };
    complete(reason, text, calls, usage)
}
#[derive(Default)]
struct Stream {
    text: String,
    call: Fragments,
    reason: String,
    usage: Value,
    has_calls: bool,
}
impl Stream {
    fn line(&mut self, src: &[u8], tx: Option<&UnboundedSender<Value>>) -> Result<bool, Error> {
        let s = std::str::from_utf8(src)
            .map_err(|_| Error::Malformed)?
            .trim();
        let Some(data) = s.strip_prefix("data:").map(str::trim) else {
            return Ok(false);
        };
        if data == "[DONE]" {
            return Ok(true);
        }
        if data.is_empty() {
            return Ok(false);
        }
        let obj: Value = serde_json::from_str(data).map_err(|_| Error::Malformed)?;
        if !obj["error"].is_null() {
            return Err(Error::Malformed);
        }
        if !obj["usage"].is_null() {
            self.usage = obj["usage"].clone()
        }
        if !obj["x_groq"]["usage"].is_null() {
            self.usage = obj["x_groq"]["usage"].clone()
        }
        let choice = &obj["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.reason = reason.into()
        }
        let delta = &choice["delta"];
        if let Some(t) = delta["content"].as_str().filter(|s| !s.is_empty()) {
            self.text.push_str(t);
            if let Some(tx) = tx {
                let _ = tx.send(json!({"event":"token","text":t}));
            }
        }
        if let Some(items) = delta["tool_calls"].as_array() {
            for c in items {
                let index = c["index"]
                    .as_u64()
                    .and_then(|i| i.try_into().ok())
                    .ok_or(Error::Malformed)?;
                let f = &c["function"];
                self.call.delta(
                    index,
                    c["id"].as_str().unwrap_or(""),
                    f["name"].as_str().unwrap_or(""),
                    f["arguments"].as_str().unwrap_or(""),
                )?;
                self.has_calls = true;
            }
        }
        Ok(false)
    }
    fn finish(self) -> Result<Value, Error> {
        let calls = if self.has_calls {
            self.call
                .finish(&self.reason)?
                .into_iter()
                .map(|(i, n, a)| tool(&i, &n, &a))
                .collect()
        } else {
            vec![]
        };
        complete(&self.reason, self.text, calls, self.usage)
    }
}
pub async fn collect(
    mut body: Incoming,
    tx: Option<&UnboundedSender<Value>>,
) -> Result<Value, Error> {
    let mut buf = vec![];
    let mut total = 0;
    let mut stream = Stream::default();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Error::Malformed)?;
        let Some(data) = frame.data_ref() else {
            continue;
        };
        total += data.len();
        if total > 2 * 1024 * 1024 {
            return Err(Error::Malformed);
        }
        for &b in data {
            if b == b'\n' {
                if stream.line(&buf, tx)? {
                    return stream.finish();
                }
                buf.clear()
            } else {
                buf.push(b)
            }
        }
    }
    if !buf.is_empty() {
        stream.line(&buf, tx)?;
    }
    stream.finish()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_chunks() {
        let mut stream = Stream::default();
        stream.line(br#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","index":0,"function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#,None).unwrap();
        stream.line(br#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"README.md\"}"}}]},"finish_reason":"tool_calls"}]}"#,None).unwrap();
        assert_eq!(
            stream.finish().unwrap()["choices"][0]["message"]["tool_calls"][0]["function"]
                ["arguments"],
            r#"{"path":"README.md"}"#
        )
    }
    #[test]
    fn text_without_finish_is_incomplete() {
        let mut stream = Stream::default();
        stream
            .line(br#"data: {"choices":[{"delta":{"content":"hi"}}]}"#, None)
            .unwrap();
        assert!(stream.finish().is_err())
    }
    #[test]
    fn anthropic_tool() {
        let out=anthropic(&json!({"content":[{"type":"tool_use","id":"a","name":"read_file","input":{"path":"README.md"}}],"stop_reason":"tool_use","usage":{"input_tokens":10,"output_tokens":5}})).unwrap();
        assert_eq!(out["usage"]["total_tokens"], 15)
    }
}
