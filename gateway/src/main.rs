use axum::{http::StatusCode, Router};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
#[derive(Serialize, ToSchema)]
struct Connect {
    provider: String,
    label: String,
    #[schema(write_only)]
    api_key: String,
}
#[derive(Serialize, ToSchema)]
struct Settings {
    enabled: bool,
    priority: i32,
}
#[derive(Serialize, ToSchema)]
struct ProviderView {
    id: i64,
    provider: String,
    mode: String,
    mask: String,
    status: String,
    health: String,
    quota_state: String,
    error_message: Option<String>,
    reset_at: Option<String>,
    enabled: bool,
    priority: i32,
}
#[derive(Serialize, ToSchema)]
struct WindowView {
    provider: String,
    group_id: i64,
    bucket: String,
    window: String,
    metric: String,
    percent_used: Option<f64>,
    reset_at: Option<String>,
    source: String,
}
#[derive(Serialize, ToSchema)]
struct Access {
    access_token: String,
    expires_in: i64,
}
#[derive(Serialize, ToSchema)]
struct Chat {
    message: String,
    provider: Option<String>,
    model: Option<String>,
    auto_fallback: Option<bool>,
}
#[derive(Serialize, ToSchema)]
struct LinkStart {
    provider: String,
}
#[derive(Serialize, ToSchema)]
struct Job {
    repo_id: i64,
    issue_id: i64,
    team_id: Option<String>,
    dedupe_key: String,
}
#[derive(Serialize, ToSchema)]
struct JobView {
    id: i64,
    state: String,
    step: String,
    pr_number: Option<i64>,
}
#[derive(Serialize, ToSchema)]
struct Offer {
    id: String,
    kind: String,
    status: String,
    repo_id: i64,
}
#[derive(Serialize, ToSchema)]
struct Decision {
    accept: bool,
}
#[derive(Serialize, ToSchema)]
struct Member {
    role: String,
    credential_id: i64,
    model: String,
}
#[derive(Serialize, ToSchema)]
struct Team {
    name: String,
    members: Vec<Member>,
}
#[derive(Serialize, ToSchema)]
struct TeamView {
    id: String,
    name: String,
    members: Vec<Member>,
}
#[derive(Serialize, ToSchema)]
struct Failure {
    code: String,
    reset_at: Option<String>,
    alternate: Option<String>,
}
#[derive(Serialize, ToSchema)]
struct LinkView {
    redirect: String,
}
/// Выдать state, PKCE и перенаправить в GitHub
#[utoipa::path(get,path="/auth/github",
 responses((status=302,description="Выдать state, PKCE и перенаправить в GitHub"),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn login() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Проверить state и создать сессию
#[utoipa::path(get,path="/auth/github/callback",params(("code"=String,Query),("state"=String,Query)),
 responses((status=303,description="Проверить state и создать сессию"),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn callback() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Повернуть refresh и вернуть access JWT
#[utoipa::path(post,path="/auth/refresh",security(("refresh"=[],"csrf"=[])),
 responses((status=200,description="Повернуть refresh и вернуть access JWT",body=Access),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn refresh() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Отозвать сессию и очистить cookie
#[utoipa::path(post,path="/auth/logout",security(("refresh"=[],"csrf"=[])),
 responses((status=204,description="Отозвать сессию и очистить cookie"),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn logout() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Подключения текущего пользователя
#[utoipa::path(get,path="/api/providers",security(("bearer"=[])),
 responses((status=200,description="Подключения текущего пользователя",body=Vec<ProviderView>),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn providers() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Проверить и сохранить ключ
#[utoipa::path(post,path="/api/providers",request_body=Connect,security(("bearer"=[])),
 responses((status=201,description="Проверить и сохранить ключ",body=ProviderView),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn connect() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Изменить приоритет и активность
#[utoipa::path(patch,path="/api/providers/{id}",params(("id"=i64,Path)),request_body=Settings,security(("bearer"=[])),
 responses((status=200,description="Изменить приоритет и активность",body=ProviderView),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn edit() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Отключить и отозвать подключение
#[utoipa::path(delete,path="/api/providers/{id}",params(("id"=i64,Path)),security(("bearer"=[])),
 responses((status=204,description="Отключить и отозвать подключение"),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn disconnect() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Начать разрешённый поток подписки
#[utoipa::path(post,path="/api/providers/oauth/start",request_body=LinkStart,security(("bearer"=[])),
 responses((status=200,description="Начать разрешённый поток подписки",body=LinkView),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn subscription() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Окна с указанием источника
#[utoipa::path(get,path="/api/quota",security(("bearer"=[])),
 responses((status=200,description="Окна с указанием источника",body=Vec<WindowView>),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn quota() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Диалог с отменой через закрытие SSE
#[utoipa::path(post,path="/api/chat/stream",request_body=Chat,security(("bearer"=[])),
 responses((status=200,description="Диалог с отменой через закрытие SSE",body=String,content_type="text/event-stream"),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn chat() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Поставить issue в очередь
#[utoipa::path(post,path="/api/dev/tasks",request_body=Job,security(("bearer"=[])),
 responses((status=202,description="Поставить issue в очередь",body=JobView),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn submit() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Показать шаг и результат CI
#[utoipa::path(get,path="/api/dev/tasks/{id}",params(("id"=i64,Path)),security(("bearer"=[])),
 responses((status=200,description="Показать шаг и результат CI",body=JobView),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn progress() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Список предложений
#[utoipa::path(get,path="/api/offers",security(("bearer"=[])),
 responses((status=200,description="Список предложений",body=Vec<Offer>),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn offers() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Принять или отклонить предложение
#[utoipa::path(post,path="/api/offers/{id}",params(("id"=String,Path)),request_body=Decision,security(("bearer"=[])),
 responses((status=200,description="Принять или отклонить предложение",body=Offer),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn decide() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Команды пользователя
#[utoipa::path(get,path="/api/teams",security(("bearer"=[])),
 responses((status=200,description="Команды пользователя",body=Vec<TeamView>),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn teams() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Создать команду
#[utoipa::path(post,path="/api/teams",request_body=Team,security(("bearer"=[])),
 responses((status=201,description="Создать команду",body=TeamView),
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn team() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}
/// Зарезервированный маршрут
#[utoipa::path(get,path="/api/legal/{document}",params(("document"=String,Path)),
 responses(
 (status=501,description="Не реализовано в демонстрационной сборке"),(status="default",body=Failure,description="Ошибка")))]
async fn legal() -> StatusCode {
    StatusCode::NOT_IMPLEMENTED
}

#[tokio::main]
async fn main() {
    let (_router, api): (Router, _) = OpenApiRouter::new()
        .routes(routes!(login))
        .routes(routes!(callback))
        .routes(routes!(refresh))
        .routes(routes!(logout))
        .routes(routes!(providers))
        .routes(routes!(connect))
        .routes(routes!(edit))
        .routes(routes!(disconnect))
        .routes(routes!(subscription))
        .routes(routes!(quota))
        .routes(routes!(chat))
        .routes(routes!(submit))
        .routes(routes!(progress))
        .routes(routes!(offers))
        .routes(routes!(decide))
        .routes(routes!(teams))
        .routes(routes!(team))
        .routes(routes!(legal))
        .split_for_parts();
    let mut doc = serde_json::to_value(api).expect("serializable document");
    doc["info"] = serde_json::json!({"title":"Relay • целевой контракт","version":"0.1.0","description":"Контракт проектируемого API. Рабочее API находится в desktop-openapi.json."});
    doc["components"]["securitySchemes"] = serde_json::json!({"bearer":{"type":"http","scheme":"bearer","bearerFormat":"JWT"},"refresh":{"type":"apiKey","in":"cookie","name":"__Host-relay_refresh"},"csrf":{"type":"apiKey","in":"header","name":"X-CSRF-Token"}});
    if std::env::args().nth(1).as_deref() == Some("export") {
        println!("{}", serde_json::to_string_pretty(&doc).unwrap());
        return;
    }
    eprintln!("This target only exports the design. Run cargo run --locked -- serve in the Relay root for the web app.");
}
