use super::Error;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Fragments(BTreeMap<u32, (String, String, String)>);
impl Fragments {
    pub fn delta(&mut self, index: u32, id: &str, name: &str, args: &str) -> Result<(), Error> {
        if index >= 16 {
            return Err(Error::Malformed);
        }
        let v = self.0.entry(index).or_default();
        if v.0.len() + id.len() > 256
            || v.1.len() + name.len() > 96
            || v.2.len() + args.len() > 65536
        {
            return Err(Error::Malformed);
        }
        v.0.push_str(id);
        v.1.push_str(name);
        v.2.push_str(args);
        Ok(())
    }
    pub fn finish(self, reason: &str) -> Result<Vec<(String, String, Value)>, Error> {
        if !matches!(reason, "tool_use" | "tool_calls" | "response.completed") || self.0.is_empty()
        {
            return Err(Error::Malformed);
        }
        let mut ids = std::collections::HashSet::new();
        self.0
            .into_values()
            .map(|(id, name, args)| {
                let parsed: Value = serde_json::from_str(&args).map_err(|_| Error::Malformed)?;
                if id.is_empty()
                    || name.is_empty()
                    || !ids.insert(id.clone())
                    || !parsed.is_object()
                {
                    return Err(Error::Malformed);
                }
                Ok((id, name, parsed))
            })
            .collect()
    }
}
