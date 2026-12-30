//! Standalone local protocol fixture, never linked into the app.
use std::io::{self, BufRead, Write};
fn main() {
    assert_eq!(std::env::args().nth(1).as_deref(), Some("app-server"));
    assert!(std::env::var_os("RELAY_TEST_PORT").is_none());
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let reply = if line.contains("\"method\":\"initialize\"") {
            r#"{"id":1,"result":{}}"#
        } else if line.contains("\"method\":\"initialized\"") {
            continue;
        } else if line.contains("\"method\":\"account/read\"") {
            r#"{"id":2,"result":{"account":{"type":"chatgpt"}}}"#
        } else if line.contains("\"method\":\"account/rateLimits/read\"") {
            r#"{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":35,"resetsAt":2900000000,"windowDurationMins":300}}}}"#
        } else if line.contains("\"method\":\"thread/start\"") {
            assert!(
                line.contains("\"sandbox\":\"read-only\"") && line.contains("\"ephemeral\":true")
            );
            r#"{"id":3,"result":{"thread":{"id":"fixture"}}}"#
        } else if line.contains("\"method\":\"turn/start\"") {
            assert!(line.contains("stdio-test") && line.contains("\"threadId\":\"fixture\""));
            r#"{"id":4,"result":{}}
{"method":"item/agentMessage/delta","params":{"delta":"Fixture reply"}}
{"method":"item/completed","params":{"item":{"type":"agentMessage","text":"Fixture reply confirmed"}}}
{"method":"turn/completed","params":{"turn":{"status":"completed"}}}"#
        } else {
            panic!("unknown RPC")
        };
        println!("{reply}");
        io::stdout().flush().unwrap();
    }
}
