use crate::{providers::Error, UserId};
use serde_json::{json, Value};
use std::collections::BTreeMap;
// Holds an explicit project snapshot or a demo fixture. No direct filesystem access.
pub struct ToolRegistry {
    owner: UserId,
    files: BTreeMap<String, String>,
    allow_write: bool,
    project: bool,
}
impl ToolRegistry {
    pub fn new(owner: UserId, allow_write: bool) -> Self {
        Self {
            owner,
            allow_write,
            project: false,
            files: BTreeMap::from([(
                "README.md".into(),
                "Relay: локальный контур агента на Rust.".into(),
            )]),
        }
    }
    pub fn project(owner: UserId, files: BTreeMap<String, String>, allow_write: bool) -> Self {
        Self {
            owner,
            files,
            allow_write,
            project: true,
        }
    }
    pub fn snapshot(&self) -> &BTreeMap<String, String> {
        &self.files
    }
    pub fn schema(&self) -> Vec<Value> {
        if self.project && self.files.is_empty() {
            return vec![];
        }
        let mut v = vec![
            json!({"type":"function","function":{"name":"read_file","description":"Read a virtual project file","parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false}}}),
        ];
        if self.allow_write {
            v.push(json!({"type":"function","function":{"name":"write_file","description":"Write to this session's virtual project","parameters":{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"],"additionalProperties":false}}}))
        }
        if self.project {
            v[0]["function"]["description"] =
                json!("Read a text file in the approved Relay project. Use list_files for paths.");
            if self.allow_write {
                v[1]["function"]["description"]=json!("Stage a full replacement for an existing small file. A user must review before writing to disk.");
                v.push(json!({"type":"function","function":{"name":"patch","description":"Stage one exact unique replacement in a file","parameters":{"type":"object","properties":{"path":{"type":"string"},"before":{"type":"string"},"after":{"type":"string"}},"required":["path","before","after"],"additionalProperties":false}}}));
            }
            v.push(json!({"type":"function","function":{"name":"list_files","description":"List approved project paths","parameters":{"type":"object","properties":{},"additionalProperties":false}}}));
        }
        v
    }
    pub fn execute(&mut self, user: UserId, name: &str, args: &Value) -> Result<Value, Error> {
        if user == 0 || user != self.owner {
            return Err(Error::Denied);
        }
        if self.project && name == "list_files" && args == &json!({}) {
            return Ok(
                json!({"provenance":"tool_output","files":self.files.keys().collect::<Vec<_>>()}),
            );
        }
        let path = args["path"].as_str().ok_or(Error::BadInput)?;
        if self.project && !self.files.contains_key(path) {
            return Err(Error::Denied);
        }
        if path.len() > 256
            || path.split('/').any(|p| {
                p.is_empty()
                    || p.starts_with('.')
                    || !p
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
        {
            return Err(Error::Denied);
        }
        let content = match name {
            "read_file" if args.as_object().is_some_and(|v| v.len() == 1) => {
                self.files.get(path).cloned().ok_or(Error::BadInput)?
            }
            "write_file" if self.allow_write && args.as_object().is_some_and(|v| v.len() == 2) => {
                if self.project && self.files[path].len() > 16384 {
                    return Err(Error::Denied);
                }
                let data = args["content"]
                    .as_str()
                    .filter(|v| v.len() <= 16384)
                    .ok_or(Error::BadInput)?;
                self.files.insert(path.into(), data.into());
                "ok".into()
            }
            "patch"
                if self.project
                    && self.allow_write
                    && args.as_object().is_some_and(|v| v.len() == 3) =>
            {
                let from = args["before"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or(Error::BadInput)?;
                let to = args["after"].as_str().ok_or(Error::BadInput)?;
                let data = &self.files[path];
                if data.matches(from).count() != 1 {
                    return Err(Error::BadInput);
                }
                let new = data.replacen(from, to, 1);
                if new.len() > 65536 {
                    return Err(Error::BadInput);
                }
                self.files.insert(path.into(), new);
                "staged".to_string()
            }
            _ => return Err(Error::Denied),
        };
        Ok(json!({"provenance":"tool_output","content":content}))
    }
}
