use super::Error;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    ChatCompletions,
    ResponsesApi,
    AnthropicMessages,
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str, Error> {
    v[k].as_str().ok_or(Error::Malformed)
}
/// Encode the text + function subset. No upstream authentication data is accepted.
pub fn encode(
    wire: Protocol,
    model: &str,
    history: &[Value],
    tools: &[Value],
) -> Result<Value, Error> {
    if model.is_empty() || history.is_empty() {
        return Err(Error::BadInput);
    }
    if wire == Protocol::ChatCompletions {
        let mut v = json!({"model":model,"messages":history,"max_tokens":1024,"stream":false});
        if !tools.is_empty() {
            v["tools"] = json!(tools)
        }
        return Ok(v);
    }
    let claude = wire == Protocol::AnthropicMessages;
    let mut system = vec![];
    let mut items = vec![];
    let mut functions = vec![];
    let mut results = Vec::new();
    for t in tools {
        let f = &t["function"];
        let name = text(f, "name")?;
        if !f["parameters"].is_object() {
            return Err(Error::Malformed);
        }
        let desc = f["description"].as_str().unwrap_or_default();
        functions.push(if claude{json!({"name":name,"description":desc,"input_schema":f["parameters"]})}else{json!({"type":"function","name":name,"description":desc,"parameters":f["parameters"],"strict":false})});
    }
    for m in history {
        let role = text(m, "role")?;
        if !results.is_empty() && role != "tool" {
            items.push(json!({"role":"user","content":results}));
            results.clear()
        }
        match role {
            "system" if items.is_empty() => system.push(text(m, "content")?),
            "tool" => {
                let id = text(m, "tool_call_id")?;
                let value = text(m, "content")?;
                if claude {
                    results.push(json!({"type":"tool_result","tool_use_id":id,"content":value}))
                } else {
                    items.push(json!({"type":"function_call_output","call_id":id,"output":value}))
                }
            }
            "user" => items.push(json!({"role":"user","content":text(m,"content")?})),
            "assistant" => {
                let mut blocks = vec![];
                if let Some(s) = m["content"].as_str().filter(|s| !s.is_empty()) {
                    if claude {
                        blocks.push(json!({"type":"text","text":s}))
                    } else {
                        items.push(json!({"role":"assistant","content":s}))
                    }
                }
                if let Some(calls) = m["tool_calls"].as_array() {
                    for c in calls {
                        let id = text(c, "id")?;
                        let name = text(&c["function"], "name")?;
                        let args = text(&c["function"], "arguments")?;
                        let parsed: Value =
                            serde_json::from_str(args).map_err(|_| Error::Malformed)?;
                        if !parsed.is_object() {
                            return Err(Error::Malformed);
                        }
                        if claude {
                            blocks
                                .push(json!({"type":"tool_use","id":id,"name":name,"input":parsed}))
                        } else {
                            items.push(json!({"type":"function_call","namespace":"relay","call_id":id,"name":name,"arguments":args}))
                        }
                    }
                }
                if claude {
                    items.push(json!({"role":"assistant","content":blocks}))
                }
            }
            _ => return Err(Error::Malformed),
        }
    }
    if !results.is_empty() {
        items.push(json!({"role":"user","content":results}))
    }
    let mut v = if claude {
        json!({"model":model,"system":system.join("\n"),"messages":items,"max_tokens":1024,"stream":true})
    } else {
        json!({"model":model,"instructions":system.join("\n"),"input":items,"store":false,"stream":true})
    };
    if !functions.is_empty() {
        v["tools"] = if claude {
            json!(functions)
        } else {
            json!([{"type":"namespace","name":"relay","description":"Tools for this scoped workspace","tools":functions}])
        };
    }
    Ok(v)
}
