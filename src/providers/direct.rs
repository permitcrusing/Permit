use super::*;
use bytes::Bytes;
use http::{HeaderValue, Request};
use http_body_util::{BodyExt, Full, Limited};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{connect::HttpConnector, Client},
    rt::TokioExecutor,
};
use zeroize::Zeroizing;
pub struct Direct {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    keys: HashMap<Scope, Zeroizing<String>>,
    pub events: Option<tokio::sync::mpsc::UnboundedSender<Value>>,
    #[cfg(feature = "loopback-tests")]
    pub test_port: Option<u16>,
}
impl Direct {
    pub fn is_test_transport(&self) -> bool {
        #[cfg(feature = "loopback-tests")]
        {
            self.test_port.is_some()
        }
        #[cfg(not(feature = "loopback-tests"))]
        {
            false
        }
    }
    pub fn new(keys: HashMap<Scope, Zeroizing<String>>) -> Self {
        let builder = HttpsConnectorBuilder::new().with_webpki_roots();
        #[cfg(feature = "loopback-tests")]
        let builder = builder.https_or_http();
        #[cfg(not(feature = "loopback-tests"))]
        let builder = builder.https_only();
        let connector = builder.enable_http1().build();
        Self {
            client: Client::builder(TokioExecutor::new())
                .retry_canceled_requests(false)
                .build(connector),
            keys,
            events: None,
            #[cfg(feature = "loopback-tests")]
            test_port: None,
        }
    }
}
impl Transport for Direct {
    async fn send(&mut self, scope: Scope, input: &Value) -> Result<Reply, Error> {
        let url = match scope.provider {
            Provider::Deepseek => "https://api.deepseek.com/chat/completions",
            Provider::Groq => "https://api.groq.com/openai/v1/chat/completions",
            Provider::Gemini => {
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
            }
            Provider::Qwen => {
                "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions"
            }
            Provider::Zai => "https://api.z.ai/api/paas/v4/chat/completions",
            Provider::Anthropic => "https://api.anthropic.com/v1/messages",
            _ => return Err(Error::NoRoute),
        };
        #[cfg(feature = "loopback-tests")]
        let test_url = self
            .test_port
            .map(|port| format!("http://127.0.0.1:{port}/mock"));
        #[cfg(feature = "loopback-tests")]
        let url = test_url.as_deref().unwrap_or(url);
        let mut payload = input.clone();
        if scope.provider == Provider::Deepseek {
            payload["thinking"] = json!({"type":"disabled"});
        }
        let is_claude = scope.provider == Provider::Anthropic;
        if is_claude {
            payload = codec::encode(
                codec::Protocol::AnthropicMessages,
                input["model"].as_str().ok_or(Error::BadInput)?,
                input["messages"].as_array().ok_or(Error::BadInput)?,
                input["tools"].as_array().map_or(&[][..], Vec::as_slice),
            )?;
            payload["stream"] = json!(false);
            payload["max_tokens"] = input["max_tokens"].clone();
        } else if self.events.is_some() {
            payload["stream"] = json!(true);
        }
        let key = self.keys.get(&scope).ok_or(Error::Denied)?;
        let value = Zeroizing::new(if is_claude {
            key.to_string()
        } else {
            format!("Bearer {}", key.as_str())
        });
        let mut auth = HeaderValue::from_str(&value).map_err(|_| Error::Denied)?;
        auth.set_sensitive(true);
        let builder = if is_claude {
            Request::post(url)
                .header("x-api-key", auth)
                .header("anthropic-version", "2023-06-01")
        } else {
            Request::post(url).header("Authorization", auth)
        };
        let req = builder
            .header("Content-Type", "application/json")
            .body(Full::new(Bytes::from(payload.to_string())))
            .map_err(|_| Error::BadInput)?;
        let res = self.client.request(req).await.map_err(|_| Error::Network)?;
        let status = res.status().as_u16();
        let headers = res
            .headers()
            .iter()
            .filter(|(k, _)| {
                k.as_str().starts_with("x-ratelimit-")
                    || k.as_str().starts_with("anthropic-ratelimit-")
                    || k.as_str() == "retry-after"
                    || k.as_str() == "x-dashscope-wait-timeout"
            })
            .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
            .collect();
        if status == 200
            && res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("text/event-stream"))
        {
            let body = tokio::time::timeout(
                std::time::Duration::from_secs(110),
                super::sse::collect(res.into_body(), self.events.as_ref()),
            )
            .await
            .map_err(|_| Error::Malformed)??;
            return Ok(Reply {
                status,
                headers,
                body,
            });
        }
        let bytes = Limited::new(res.into_body(), 2 * 1024 * 1024)
            .collect()
            .await
            .map_err(|_| Error::Malformed)?
            .to_bytes();
        let mut body = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) if status >= 400 => Value::Null,
            Err(_) => return Err(Error::Malformed),
        };
        if status == 200 && is_claude {
            body = super::sse::anthropic(&body)?
        }
        Ok(Reply {
            status,
            headers,
            body,
        })
    }
}
