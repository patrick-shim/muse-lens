//! Collects wire types and renders them as one schema file and one TypeScript file.
use std::collections::BTreeMap;

use schemars::{JsonSchema, SchemaGenerator, generate::SchemaSettings};
use serde_json::{Map, Value, json};

use crate::typescript;

/// The types of one group of routes. A request is described as the server reads it, so
/// a field with a default may be left out. A response is described as the server writes
/// it, so a field is left out only where serde skips it.
pub struct Registry {
    requests: SchemaGenerator,
    responses: SchemaGenerator,
    /// Without the types that these contain.
    listed: [Vec<String>; 2],
    refused: Vec<String>,
}

fn add<T: JsonSchema>(generator: &mut SchemaGenerator, refused: &mut Vec<String>) {
    let schema = generator.subschema_for::<T>();
    let expected = format!("#/$defs/{}", T::schema_name());
    // The generator numbers a second type of one name, which no page should see.
    if schema.get("$ref").and_then(Value::as_str) != Some(expected.as_str()) {
        refused.push(format!("{} is not a unique named type.", T::schema_name()));
    }
}

/// The names of the bodies that the apps send, and of those that they receive.
pub(crate) type Sides = [Vec<String>; 2];

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry {
    pub fn new() -> Self {
        Self {
            requests: SchemaSettings::draft2020_12()
                .for_deserialize()
                .into_generator(),
            responses: SchemaSettings::draft2020_12()
                .for_serialize()
                .into_generator(),
            listed: Default::default(),
            refused: Vec::new(),
        }
    }
    /// A body that a page or app sends.
    pub fn request<T: JsonSchema>(&mut self) {
        self.listed[0].push(T::schema_name().into_owned());
        add::<T>(&mut self.requests, &mut self.refused);
    }
    /// A body that the server sends.
    pub fn response<T: JsonSchema>(&mut self) {
        self.listed[1].push(T::schema_name().into_owned());
        add::<T>(&mut self.responses, &mut self.refused);
    }
    /// The names of the requests and of the answers, and every type of both.
    pub(crate) fn sides(mut self) -> Result<(Sides, Map<String, Value>), String> {
        let listed = std::mem::take(&mut self.listed);
        Ok((listed, self.definitions()?))
    }
    fn definitions(mut self) -> Result<Map<String, Value>, String> {
        if let Some(reason) = self.refused.first() {
            return Err(reason.clone());
        }
        let mut all = self.requests.take_definitions(true);
        for (name, schema) in self.responses.take_definitions(true) {
            if all.get(&name).is_some_and(|present| *present != schema) {
                return Err(format!(
                    "{name} differs between request and response. Give its optional fields `serde(default, skip_serializing_if = \"Option::is_none\")`, or use two types."
                ));
            }
            all.insert(name, schema);
        }
        for name in all.keys() {
            if let Some(first) = numbered_from(name, &all) {
                return Err(format!("Two different types are named {first}."));
            }
        }
        Ok(all)
    }
    /// `{stem}.schema.json` and `{stem}.ts` with their content.
    pub fn files(self, stem: &str) -> Result<BTreeMap<String, String>, String> {
        let definitions = self.definitions()?;
        let types = typescript::render(&definitions)?;
        let document = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "$defs": sorted(&Value::Object(definitions)),
        });
        let mut schema = serde_json::to_string_pretty(&sorted(&document))
            .map_err(|_| "The schema could not be written.".to_owned())?;
        schema.push('\n');
        Ok(BTreeMap::from([
            (format!("{stem}.schema.json"), schema),
            (format!("{stem}.ts"), types),
        ]))
    }
}

/// A nested second type of one name arrives as `Name2`, a third as `Name3`.
fn numbered_from<'a>(name: &'a str, all: &Map<String, Value>) -> Option<&'a str> {
    let digits = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    (digits.max(1)..name.len()).find_map(|split| {
        let (first, number) = name.split_at(split);
        let counted =
            !number.starts_with('0') && number.parse::<u32>().is_ok_and(|n| (2..=99).contains(&n));
        (counted && all.contains_key(first)).then_some(first)
    })
}

/// The same value with object keys in order, whatever order the map type keeps.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let ordered: BTreeMap<_, _> = object.iter().collect();
            Value::Object(
                ordered
                    .into_iter()
                    .map(|(key, value)| (key.clone(), sorted(value)))
                    .collect(),
            )
        }
        Value::Array(values) => Value::Array(values.iter().map(sorted).collect()),
        other => other.clone(),
    }
}
