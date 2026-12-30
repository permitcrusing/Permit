use relay_core::{
    providers::codec::{encode, Protocol::*},
    tools::ToolRegistry,
};
use serde_json::{json, Value};
fn sample() -> Vec<Value> {
    vec![
        json!({"role":"system","content":"safe"}),
        json!({"role":"user","content":"read"}),
        json!({"role":"assistant","tool_calls":[{"id":"a","function":{"name":"read_file","arguments":r#"{"path":"README.md"}"#}}]}),
        json!({"role":"tool","tool_call_id":"a","content":"ok"}),
    ]
}
#[test]
fn responses_has_own_shape() {
    let v = encode(
        ResponsesApi,
        "m",
        &sample(),
        &ToolRegistry::new(1, false).schema(),
    )
    .unwrap();
    assert_eq!(v["instructions"], "safe");
    assert_eq!(v["input"][2]["call_id"], "a");
    assert_eq!(v["input"][1]["arguments"], r#"{"path":"README.md"}"#);
    assert_eq!(v["tools"][0]["type"], "namespace");
    assert_eq!(v["store"], false);
    assert_eq!(v["stream"], true);
    assert!(v.get("max_tokens").is_none())
}
#[test]
fn messages_structured_tool_input() {
    let v = encode(
        AnthropicMessages,
        "m",
        &sample(),
        &ToolRegistry::new(1, false).schema(),
    )
    .unwrap();
    assert_eq!(v["messages"][1]["content"][0]["input"]["path"], "README.md");
    assert_eq!(v["messages"][2]["content"][0]["tool_use_id"], "a");
    assert_eq!(v["tools"][0]["input_schema"]["type"], "object")
}
#[test]
fn chat_completions_uses_tool_ids() {
    let v = encode(
        ChatCompletions,
        "m",
        &sample(),
        &ToolRegistry::new(1, false).schema(),
    )
    .unwrap();
    assert_eq!(v["messages"][3]["tool_call_id"], "a");
    assert_eq!(v["tools"][0]["function"]["name"], "read_file")
}
