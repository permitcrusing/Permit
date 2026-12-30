use super::*;
use http::{header, HeaderValue, Request};
use http_body_util::BodyExt;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use ring::digest::{digest, SHA256};
use std::collections::HashMap;
use zeroize::Zeroizing;

pub struct Auth {
    github: Option<(String, Zeroizing<String>)>,
    codes: Mutex<HashMap<String, (String, String, u64)>>,
    sessions: Mutex<HashMap<String, (u64, u64)>>,
}
fn redirect(loc: &str) -> Web {
    let mut r = response(303, "text/plain; charset=utf-8", "Redirect");
    if let Ok(value) = HeaderValue::from_str(loc) {
        r.headers_mut().insert(header::LOCATION, value);
    }
    r
}
fn denied() -> Fault {
    fault(
        401,
        "Сессия истекла. Открой ссылку из окна Relay или войди заново.",
    )
}
impl Auth {
    pub fn init() -> Api<Self> {
        let github=match(std::env::var("GITHUB_CLIENT_ID").ok(),std::env::var("GITHUB_CLIENT_SECRET").ok()){
 (None,None)=>None,
 (Some(id),Some(s)) if !id.is_empty()&&!s.is_empty()=>Some((id,Zeroizing::new(s))),
 _=>return Err(fault(500,"Для входа через GitHub нужны обе переменные GITHUB_CLIENT_ID и GITHUB_CLIENT_SECRET."))
 };
        Ok(Self {
            github,
            codes: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
        })
    }
    pub fn github(&self) -> bool {
        self.github.is_some()
    }
    pub fn session(&self, id: u64) -> String {
        let token = random();
        let mut sessions = self.sessions.lock().unwrap();
        sessions.retain(|_, (_, end)| *end > now());
        sessions.insert(
            token.clone(),
            (id, now() + if self.github() { 3600 } else { 86400 }),
        );
        token
    }
    pub fn require(&self, headers: &http::HeaderMap, logout: bool) -> Api<u64> {
        let token = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .ok_or_else(denied)?;
        let mut sessions = self.sessions.lock().unwrap();
        let (uid, end) = sessions.get(token).copied().ok_or_else(denied)?;
        if logout || now() >= end {
            sessions.remove(token);
        }
        if now() >= end {
            return Err(denied());
        }
        Ok(uid)
    }
    pub async fn login(
        &self,
        origin: &str,
        path: &str,
        query: &str,
        headers: &http::HeaderMap,
    ) -> Api<Web> {
        let (client, secret) = self
            .github
            .as_ref()
            .ok_or_else(|| fault(409, "Вход через GitHub не настроен для этого экземпляра."))?;
        let callback = format!("{origin}/auth/github/callback");
        if path == "/auth/github" {
            let verifier = random();
            let state = random();
            let browser = random();
            let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
            let q = serde_urlencoded::to_string([
                ("client_id", client.as_str()),
                ("state", &state),
                ("scope", "read:user user:email"),
                ("redirect_uri", &callback),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ])
            .map_err(|_| denied())?;
            let mut codes = self.codes.lock().unwrap();
            codes.retain(|_, (_, _, end)| *end > now());
            if codes.len() >= 64 {
                return Err(fault(429, "Слишком много попыток входа."));
            }
            codes.insert(state, (browser.clone(), verifier, now() + 300));
            let mut r = redirect(&format!("https://github.com/login/oauth/authorize?{q}"));
            r.headers_mut().insert(
                "set-cookie",
                HeaderValue::from_str(&format!(
                    "relay_init={browser}; Path=/auth/github; HttpOnly; SameSite=Lax; Max-Age=300"
                ))
                .map_err(|_| denied())?,
            );
            return Ok(r);
        }
        #[derive(Deserialize)]
        struct Callback {
            state: String,
            code: String,
        }
        let args: Callback = serde_urlencoded::from_str(query).map_err(|_| denied())?;
        let current = headers
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| {
                s.split(';')
                    .find_map(|k| k.trim().strip_prefix("relay_init="))
            })
            .ok_or_else(denied)?;
        let (cookie, verifier, until) = self
            .codes
            .lock()
            .unwrap()
            .remove(&args.state)
            .ok_or_else(denied)?;
        if current != cookie || until <= now() {
            return Err(denied());
        }
        let body = serde_urlencoded::to_string([
            ("client_id", client.as_str()),
            ("client_secret", secret.as_str()),
            ("code", &args.code),
            ("redirect_uri", &callback),
            ("code_verifier", &verifier),
        ])
        .map_err(|_| denied())?;
        let token = fetch(
            Request::post("https://github.com/login/oauth/access_token")
                .header("Content-Type", "application/x-www-form-urlencoded"),
            body,
        )
        .await?;
        let mut access = HeaderValue::from_str(&format!(
            "Bearer {}",
            token["access_token"].as_str().ok_or_else(denied)?
        ))
        .map_err(|_| denied())?;
        access.set_sensitive(true);
        let profile = fetch(
            Request::get("https://api.github.com/user").header("Authorization", access),
            String::new(),
        )
        .await?;
        let uid = profile["id"]
            .as_u64()
            .filter(|v| *v > 0 && *v <= i64::MAX as u64)
            .ok_or_else(denied)?;
        let mut r = redirect(&format!("{origin}/#{}", self.session(uid)));
        r.headers_mut().insert(
            "set-cookie",
            HeaderValue::from_static(
                "relay_init=; Path=/auth/github; HttpOnly; SameSite=Lax; Max-Age=0",
            ),
        );
        Ok(r)
    }
}
async fn fetch(builder: http::request::Builder, body: String) -> Api<Value> {
    let agent = Client::builder(TokioExecutor::new()).build(
        HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_only()
            .enable_http1()
            .build(),
    );
    let req = builder
        .header("Accept", "application/json")
        .header("User-Agent", "Relay/0.2")
        .body(Full::new(Bytes::from(body)))
        .map_err(|_| denied())?;
    timeout(Duration::from_secs(20), async {
        let r = agent
            .request(req)
            .await
            .map_err(|_| fault(502, "Нет соединения с GitHub."))?;
        if !r.status().is_success() {
            return Err(denied());
        }
        let b = Limited::new(r.into_body(), 262144)
            .collect()
            .await
            .map_err(|_| denied())?
            .to_bytes();
        serde_json::from_slice(&b).map_err(|_| denied())
    })
    .await
    .map_err(|_| fault(504, "Истекло время ожидания GitHub."))?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn private_auth() -> Auth {
        Auth {
            github: Some(("fixture_id".into(), Zeroizing::new("fixture_secret".into()))),
            sessions: Default::default(),
            codes: Default::default(),
        }
    }
    #[tokio::test]
    async fn oauth_rejects_mismatched_browser_and_consumes_nonce() {
        let auth = private_auth();
        let origin = "http://127.0.0.1:8787";
        let mut headers = http::HeaderMap::new();
        let first = auth
            .login(origin, "/auth/github", "", &headers)
            .await
            .unwrap();
        assert_eq!(first.status(), 303);
        let url = first.headers()["location"].to_str().unwrap();
        assert!(url.starts_with("https://github.com/login/oauth/authorize?"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(!url.contains("fixture_secret"));
        let state = auth.codes.lock().unwrap().keys().next().unwrap().clone();
        let query = format!("code=dummy&state={state}");
        headers.insert("cookie", HeaderValue::from_static("relay_init=wrong"));
        let result = auth
            .login(origin, "/auth/github/callback", &query, &headers)
            .await;
        assert_eq!(result.err().unwrap().status, 401);
        assert!(auth.codes.lock().unwrap().is_empty());
        assert!(auth.sessions.lock().unwrap().is_empty());
    }
    #[test]
    fn logout_revokes_just_one_session() {
        let auth = private_auth();
        let mut h = http::HeaderMap::new();
        let first = auth.session(88);
        let other = auth.session(21);
        h.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {first}")).unwrap(),
        );
        assert_eq!(auth.require(&h, true).unwrap(), 88);
        assert_eq!(auth.require(&h, false).unwrap_err().status, 401);
        h.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {other}")).unwrap(),
        );
        assert_eq!(auth.require(&h, false).unwrap(), 21);
    }
}
