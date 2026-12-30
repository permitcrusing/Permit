use relay_core::{
    agent::AIAgent,
    allowance::headers::Provider,
    providers::{
        answer, direct::Direct, Error, FakeProvider, ProviderRouter, Reply, Route, Transport,
    },
    tools::ToolRegistry,
};
use serde_json::json;
use std::env;
use zeroize::Zeroizing;
mod desktop;
async fn run<T: Transport>(
    router: ProviderRouter<T>,
    message: &str,
    demo: bool,
) -> Result<(), Error> {
    let mut agent = AIAgent {
        router,
        tools: if demo {
            ToolRegistry::new(1, false)
        } else {
            ToolRegistry::project(1, Default::default(), false)
        },
        max_steps: 6,
    };
    let r = agent.run_conversation(1, message, None).await?;
    println!(
        "{}",
        json!({"answer":r.text,"provider":r.provider,"tools":r.calls,"switches":agent.router.switches,"windows":agent.router.observations.into_iter().map(|(_,o)|o.windows).collect::<Vec<_>>()})
    );
    Ok(())
}
#[tokio::main]
async fn main() {
    let mode = env::args().nth(1);
    if mode.is_none() || matches!(mode.as_deref(), Some("serve" | "--no-open")) {
        if let Err(err) = desktop::start(mode.is_none()).await {
            eprintln!("Relay: {}", err.msg);
            if mode.is_none() {
                eprintln!("Нажми Enter для выхода.");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
            std::process::exit(1)
        }
        return;
    }
    if matches!(mode.as_deref(), Some("-h" | "--help" | "help")) {
        println!("Relay.exe   |   relay-core serve   |   relay-core demo   |   relay-core deepseek|groq MODEL MESSAGE");
        return;
    }
    if let Err(err) = cli().await {
        eprintln!("Relay: {:?}. Проверь название модели и переменную DEEPSEEK_API_KEY или GROQ_API_KEY. Для интерфейса запусти без аргументов.",err);
        std::process::exit(1)
    }
}
async fn cli() -> Result<(), Error> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str).unwrap_or("demo") {
        "demo" => {
            let mut denied = Reply::new(429, json!({}));
            denied.headers.insert("Retry-After".into(), "60".into());
            let call = Reply::new(
                200,
                json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[{"id":"read-1","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"README.md\"}"}}]}}]}),
            );
            let fake = FakeProvider {
                replies: [
                    denied,
                    call,
                    answer("В README описан локальный контур агента на Rust."),
                ]
                .into(),
                calls: vec![],
            };
            let mut router = ProviderRouter::new(
                fake,
                vec![
                    Route::new(1, Provider::Deepseek, "fake-primary"),
                    Route::new(1, Provider::Groq, "fake-secondary"),
                ],
            );
            router.policy.auto = true;
            run(router, "Прочитай README.md", true).await
        }
        "deepseek" | "groq" => {
            let (provider, var) = if args[0] == "deepseek" {
                (Provider::Deepseek, "DEEPSEEK_API_KEY")
            } else {
                (Provider::Groq, "GROQ_API_KEY")
            };
            let route = Route::new(1, provider, args.get(1).ok_or(Error::BadInput)?);
            let key = Zeroizing::new(env::var(var).map_err(|_| Error::Denied)?);
            if key.trim().is_empty() {
                return Err(Error::Denied);
            }
            let direct = Direct::new([(route.scope, key)].into());
            run(
                ProviderRouter::new(direct, vec![route]),
                args.get(2).ok_or(Error::BadInput)?,
                false,
            )
            .await
        }
        _ => Err(Error::BadInput),
    }
}
